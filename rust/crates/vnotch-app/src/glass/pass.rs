//! The Liquid Glass render pass.
//!
//! Each frame: the duplicated backdrop is pre-blurred (separable Gaussian, only when the desktop changed),
//! then `glass.hlsl` refracts it into a premultiplied layer texture. The Direct2D target draws that layer
//! as its first pass, so notch text and icons stay crisp on top of the glass.

use std::ffi::c_void;
use std::mem::{ManuallyDrop, size_of};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, D2D1_INTERPOLATION_MODE_LINEAR,
    ID2D1Bitmap1, ID2D1DeviceContext,
};
use windows::Win32::Graphics::Direct3D::Fxc::{
    D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile,
};
use windows::Win32::Graphics::Direct3D::{
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob, ID3DInclude,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE, D3D11_FILL_SOLID,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RASTERIZER_DESC, D3D11_SAMPLER_DESC, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, ID3D11BlendState, ID3D11Buffer,
    ID3D11ClassLinkage, ID3D11DepthStencilView, ID3D11Device, ID3D11DeviceContext,
    ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
    ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::core::{Interface, PCSTR, Result, s};

use super::capture::{Duplicator, Region, window_bounds};
use super::look::{GlassCb, GlassLook, KawaseCb, NotchGeom, kawase_blend};
use crate::log;

const SHADER_SOURCE: &[u8] = include_bytes!("glass.hlsl");
const SHADER_NAME: PCSTR = s!("glass.hlsl");
const COMPILE_FLAGS: u32 = D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3;
/// How long to wait for the first desktop frame when the pass is created.
const FIRST_FRAME_WAIT_MS: u32 = 250;
/// Minimum delay before retrying a duplication that failed.
const RETRY_DELAY: Duration = Duration::from_millis(1000);

/// Where the backdrop comes from.
#[derive(Debug, Clone, Copy)]
pub enum Source {
    /// The window's own rectangle on the desktop (the notch window).
    Window(*mut c_void),
    /// The top centre of the primary output (offscreen snapshots with no window).
    Primary,
}

/// A render target texture with its shader and render-target views.
struct Target {
    size: (u32, u32),
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    rtv: ID3D11RenderTargetView,
}

const MAX_KAWASE_LEVELS: usize = 5;
/// Pyramid precision: the blur runs in linear light on half floats, as the C# `GpuGlass` pyramid does.
const PYRAMID_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;

struct Shaders {
    vs: ID3D11VertexShader,
    ps_glass: ID3D11PixelShader,
    ps_down: ID3D11PixelShader,
    ps_up: ID3D11PixelShader,
    ps_crop: ID3D11PixelShader,
    ps_up_resolve: ID3D11PixelShader,
}

/// Duplicated backdrop, Dual-Kawase pyramid, and the lens layer for one window.
pub struct GlassPass {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    size: (u32, u32),
    source: Source,
    dupl: Option<Duplicator>,
    retry_at: Option<Instant>,
    capture: ID3D11Texture2D,
    capture_srv: ID3D11ShaderResourceView,
    base: Target,
    down_targets: Vec<Target>,
    up_targets: Vec<Target>,
    blur_y: Target,
    lens: Target,
    layer: ID2D1Bitmap1,
    shaders: Shaders,
    cb_glass: ID3D11Buffer,
    cb_blur: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    raster: ID3D11RasterizerState,
    /// Whether the backdrop changed since the blur last ran.
    stale: bool,
    /// Whether the blurred copy holds the current backdrop (blur radius `0` reads `capture` directly).
    blurred: bool,
    last_blur: f32,
}

fn fail(message: &str) -> windows::core::Error {
    windows::core::Error::new(E_FAIL, message)
}

fn desc_2d(size: (u32, u32), bind: u32) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    }
}

fn create_target(device: &ID3D11Device, size: (u32, u32), format: DXGI_FORMAT) -> Result<Target> {
    let mut desc = desc_2d(
        size,
        D3D11_BIND_RENDER_TARGET.0 as u32 | D3D11_BIND_SHADER_RESOURCE.0 as u32,
    );
    desc.Format = format;
    let mut texture: Option<ID3D11Texture2D> = None;
    let mut srv: Option<ID3D11ShaderResourceView> = None;
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    // SAFETY: descriptors are fully initialized and the out-pointers are valid for the calls.
    unsafe {
        device.CreateTexture2D(&raw const desc, None, Some(&raw mut texture))?;
        let tex = texture.clone().ok_or_else(|| fail("texture"))?;
        device.CreateShaderResourceView(&tex, None, Some(&raw mut srv))?;
        device.CreateRenderTargetView(&tex, None, Some(&raw mut rtv))?;
        Ok(Target {
            size,
            texture: tex,
            srv: srv.ok_or_else(|| fail("srv"))?,
            rtv: rtv.ok_or_else(|| fail("rtv"))?,
        })
    }
}

fn create_constant_buffer(device: &ID3D11Device, bytes: u32) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buffer: Option<ID3D11Buffer> = None;
    // SAFETY: the descriptor is valid and the out-pointer is valid for the call.
    unsafe { device.CreateBuffer(&raw const desc, None, Some(&raw mut buffer))? };
    buffer.ok_or_else(|| fail("constant buffer"))
}

/// Compiles one entry point of `glass.hlsl` to shader bytecode.
fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source slice outlives the call; out-pointers are valid; entry and target are static C strings.
    let result = unsafe {
        D3DCompile(
            SHADER_SOURCE.as_ptr().cast(),
            SHADER_SOURCE.len(),
            SHADER_NAME,
            None,
            None::<&ID3DInclude>,
            entry,
            target,
            COMPILE_FLAGS,
            0,
            &raw mut code,
            Some(&raw mut errors),
        )
    };
    if let Err(e) = result {
        let message = errors.map_or_else(String::new, |blob| blob_text(&blob));
        return Err(fail(&format!("{e}: {message}")));
    }
    let code = code.ok_or_else(|| fail("no bytecode"))?;
    // SAFETY: the blob owns `GetBufferSize()` bytes at `GetBufferPointer()` until it is dropped below.
    Ok(unsafe {
        std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize())
            .to_vec()
    })
}

fn blob_text(blob: &ID3DBlob) -> String {
    // SAFETY: the blob owns `GetBufferSize()` bytes at `GetBufferPointer()` for the lifetime of the reference.
    let bytes = unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
    };
    String::from_utf8_lossy(bytes)
        .trim_end_matches('\0')
        .to_owned()
}

/// Writes `value` into a dynamic constant buffer with a discard map.
fn write_constants<T: Copy>(
    ctx: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    value: &T,
) -> Result<()> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the buffer is dynamic and mapped for discard; `value` is plain-old-data of exactly `size_of::<T>()`
    // bytes, which the buffer was created to hold; the buffer is unmapped before returning.
    unsafe {
        ctx.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&raw mut mapped))?;
        std::ptr::copy_nonoverlapping(
            std::ptr::from_ref(value).cast::<u8>(),
            mapped.pData.cast::<u8>(),
            size_of::<T>(),
        );
        ctx.Unmap(buffer, 0);
    }
    Ok(())
}

impl GlassPass {
    /// Builds the shaders, textures and desktop duplication for a window of `size` pixels.
    ///
    /// `device` must be on the adapter that owns the output under `source`.
    ///
    /// # Errors
    /// Returns the first failing shader compile, COM call, or duplication setup.
    pub fn new(
        device: &ID3D11Device,
        dc: &ID2D1DeviceContext,
        size: (u32, u32),
        source: Source,
    ) -> Result<Self> {
        // SAFETY: plain COM call on a live device.
        let ctx = unsafe { device.GetImmediateContext()? };
        let (capture, capture_srv) = create_capture(device, size)?;
        let (sampler, raster) = create_states(device)?;
        let (down_targets, up_targets) = create_pyramid(device, size)?;
        let lens = create_target(device, size, DXGI_FORMAT_B8G8R8A8_UNORM)?;
        let mut pass = Self {
            device: device.clone(),
            ctx,
            size,
            source,
            dupl: Duplicator::new(device, source_point(source, size)).ok(),
            retry_at: None,
            capture,
            capture_srv,
            base: create_target(device, size, PYRAMID_FORMAT)?,
            down_targets,
            up_targets,
            blur_y: create_target(device, size, DXGI_FORMAT_B8G8R8A8_UNORM)?,
            layer: create_layer(dc, &lens.texture)?,
            lens,
            shaders: create_shaders(device)?,
            cb_glass: create_constant_buffer(device, size_of::<GlassCb>() as u32)?,
            cb_blur: create_constant_buffer(device, size_of::<KawaseCb>() as u32)?,
            sampler,
            raster,
            stale: true,
            blurred: false,
            last_blur: -1.0,
        };
        // The first frame must be in place before the first draw, so wait briefly for it.
        if pass.copy_backdrop(FIRST_FRAME_WAIT_MS) {
            log::info("GLASS", "backdrop captured");
        } else {
            log::info("GLASS", "no desktop frame yet; backdrop fills in on change");
        }
        Ok(pass)
    }

    /// The lens layer for the Direct2D target to draw.
    #[must_use]
    pub const fn layer(&self) -> &ID2D1Bitmap1 {
        &self.layer
    }

    /// Polls the desktop without waiting; returns `true` when the backdrop changed.
    pub fn refresh(&mut self) -> bool {
        self.copy_backdrop(0)
    }

    /// Copies the newest desktop frame into the capture texture, recreating the duplication on failure.
    fn copy_backdrop(&mut self, timeout_ms: u32) -> bool {
        if self.dupl.is_none() && self.retry_at.is_none_or(|t| Instant::now() >= t) {
            self.recreate_duplicator();
        }
        let Some(dupl) = self.dupl.as_ref() else {
            return false;
        };
        let at = match self.source {
            Source::Window(hwnd) => window_bounds(hwnd).map(|(l, t, _, _)| (l, t)),
            Source::Primary => {
                let ((ox, oy), (w, _)) = dupl.output();
                Some((ox + (w - self.size.0 as i32) / 2, oy))
            }
        };
        let Some(at) = at else {
            return false;
        };
        let region = Region {
            at,
            size: self.size,
        };
        match dupl.copy_region(&self.capture, region, timeout_ms) {
            Ok(true) => {
                self.stale = true;
                true
            }
            Ok(false) => false,
            Err(e) => {
                log::error("GLASS", &format!("desktop duplication lost: {e}"));
                self.dupl = None;
                self.retry_at = Some(Instant::now() + RETRY_DELAY);
                false
            }
        }
    }

    fn recreate_duplicator(&mut self) {
        match Duplicator::new(&self.device, source_point(self.source, self.size)) {
            Ok(dupl) => {
                log::info("GLASS", "desktop duplication started");
                self.dupl = Some(dupl);
            }
            Err(_) => self.retry_at = Some(Instant::now() + RETRY_DELAY),
        }
    }

    /// Renders the glass for the notch at `geom` into the lens layer, crossfaded by `skin_mix`.
    ///
    /// # Errors
    /// Returns the failing Direct3D call.
    pub fn draw(&mut self, look: &GlassLook, geom: NotchGeom, skin_mix: f32) -> Result<()> {
        if self.stale || (look.blur_sigma() - self.last_blur).abs() > 1e-3 {
            self.blur(look)?;
        }
        let constants = look.constants(geom, self.size, skin_mix);
        write_constants(&self.ctx, &self.cb_glass, &constants)?;
        let backdrop = if self.blurred {
            &self.blur_y.srv
        } else {
            &self.capture_srv
        };
        self.draw_lens(backdrop);
        Ok(())
    }

    /// Binds the lens pipeline and draws the full-target triangle into the lens texture.
    fn draw_lens(&self, backdrop: &ID3D11ShaderResourceView) {
        // SAFETY: all resources are live and owned by `self`; the views are unbound after the draw so no
        // resource is bound as both input and output.
        unsafe {
            self.ctx.OMSetRenderTargets(
                Some(&[Some(self.lens.rtv.clone())]),
                None::<&ID3D11DepthStencilView>,
            );
            self.ctx.ClearRenderTargetView(&self.lens.rtv, &[0.0; 4]);
            self.set_viewport(self.size);
            self.ctx.RSSetState(&self.raster);
            self.ctx
                .OMSetBlendState(None::<&ID3D11BlendState>, None, u32::MAX);
            self.ctx
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.ctx.IASetInputLayout(None::<&ID3D11InputLayout>);
            self.ctx.VSSetShader(&self.shaders.vs, None);
            self.ctx.PSSetShader(&self.shaders.ps_glass, None);
            self.ctx
                .PSSetConstantBuffers(0, Some(&[Some(self.cb_glass.clone())]));
            self.ctx
                .PSSetShaderResources(0, Some(&[Some(backdrop.clone())]));
            self.ctx
                .PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            self.ctx.Draw(3, 0);
            self.ctx.PSSetShaderResources(0, Some(&[None]));
            self.ctx
                .OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
        }
    }

    /// Dual-Kawase pyramid into `blur_y`: the capture is linearized into `base`, blurred in linear light,
    /// and the last upsample resolves back to dithered sRGB. Skipped when blur is off.
    fn blur(&mut self, look: &GlassLook) -> Result<()> {
        self.stale = false;
        self.last_blur = look.blur_sigma();
        let (eff, levels) = look.kawase_plan();
        self.blurred = levels > 0;
        if levels == 0 {
            return Ok(());
        }
        let offset = (eff / 16.0).max(1.0);
        write_constants(
            &self.ctx,
            &self.cb_blur,
            &kawase_cb(self.size, self.size, offset, 1.0),
        )?;
        self.kawase_pass((&self.capture_srv, None), &self.base, &self.shaders.ps_crop);
        self.downsample(levels, offset)?;
        self.upsample(levels, offset, kawase_blend(eff, levels))
    }

    /// Level `level` of the pyramid: `0` is the full-size linear backdrop.
    fn pyramid_level(&self, level: usize) -> &Target {
        if level == 0 {
            &self.base
        } else {
            &self.down_targets[level - 1]
        }
    }

    fn downsample(&self, levels: usize, offset: f32) -> Result<()> {
        for level in 0..levels {
            let src = self.pyramid_level(level);
            let dst = &self.down_targets[level];
            write_constants(
                &self.ctx,
                &self.cb_blur,
                &kawase_cb(src.size, dst.size, offset, 1.0),
            )?;
            self.kawase_pass((&src.srv, None), dst, &self.shaders.ps_down);
        }
        Ok(())
    }

    fn upsample(&self, levels: usize, offset: f32, blend: f32) -> Result<()> {
        for level in (0..levels).rev() {
            let src = if level + 1 == levels {
                &self.down_targets[level]
            } else {
                &self.up_targets[level]
            };
            let detail = &self.pyramid_level(level).srv;
            let (dst, shader) = if level == 0 {
                (&self.blur_y, &self.shaders.ps_up_resolve)
            } else {
                (&self.up_targets[level - 1], &self.shaders.ps_up)
            };
            let level_blend = if level + 1 == levels { blend } else { 1.0 };
            write_constants(
                &self.ctx,
                &self.cb_blur,
                &kawase_cb(src.size, dst.size, offset, level_blend),
            )?;
            self.kawase_pass((&src.srv, Some(detail)), dst, shader);
        }
        Ok(())
    }

    fn kawase_pass(
        &self,
        (src, detail): (&ID3D11ShaderResourceView, Option<&ID3D11ShaderResourceView>),
        target: &Target,
        shader: &ID3D11PixelShader,
    ) {
        // SAFETY: resources are live; SRVs are unbound before the next pass writes their textures.
        unsafe {
            self.ctx.OMSetRenderTargets(
                Some(&[Some(target.rtv.clone())]),
                None::<&ID3D11DepthStencilView>,
            );
            self.set_viewport(target.size);
            self.ctx.RSSetState(&self.raster);
            self.ctx
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.ctx.VSSetShader(&self.shaders.vs, None);
            self.ctx.PSSetShader(shader, None);
            self.ctx
                .PSSetConstantBuffers(1, Some(&[Some(self.cb_blur.clone())]));
            self.ctx
                .PSSetShaderResources(0, Some(&[Some(src.clone()), detail.cloned()]));
            self.ctx
                .PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            self.ctx.Draw(3, 0);
            self.ctx.PSSetShaderResources(0, Some(&[None, None]));
            self.ctx
                .OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
        }
    }

    fn set_viewport(&self, size: (u32, u32)) {
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: size.0 as f32,
            Height: size.1 as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        // SAFETY: a single valid viewport on a live context.
        unsafe { self.ctx.RSSetViewports(Some(&[viewport])) };
    }
}

fn kawase_cb(src: (u32, u32), dst: (u32, u32), offset: f32, blend: f32) -> KawaseCb {
    KawaseCb {
        src_texel: [1.0 / src.0.max(1) as f32, 1.0 / src.1.max(1) as f32],
        dst_inv: [1.0 / dst.0.max(1) as f32, 1.0 / dst.1.max(1) as f32],
        offset,
        blend,
        _pad: [0.0; 2],
    }
}

fn create_pyramid(device: &ID3D11Device, size: (u32, u32)) -> Result<(Vec<Target>, Vec<Target>)> {
    let mut down = Vec::with_capacity(MAX_KAWASE_LEVELS);
    let mut up = Vec::with_capacity(MAX_KAWASE_LEVELS - 1);
    let (mut w, mut h) = size;
    for level in 0..MAX_KAWASE_LEVELS {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        down.push(create_target(device, (w, h), PYRAMID_FORMAT)?);
        if level + 1 < MAX_KAWASE_LEVELS {
            up.push(create_target(device, (w, h), PYRAMID_FORMAT)?);
        }
    }
    Ok((down, up))
}

/// A desktop point inside the output the backdrop comes from.
fn source_point(source: Source, size: (u32, u32)) -> (i32, i32) {
    match source {
        Source::Window(hwnd) => window_bounds(hwnd).map_or((0, 0), |(left, top, _, _)| {
            (left + size.0 as i32 / 2, top + size.1 as i32 / 2)
        }),
        Source::Primary => (0, 0),
    }
}

/// The backdrop texture that desktop frames are copied into, with its shader view.
fn create_capture(
    device: &ID3D11Device,
    size: (u32, u32),
) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
    let desc = desc_2d(size, D3D11_BIND_SHADER_RESOURCE.0 as u32);
    let mut texture: Option<ID3D11Texture2D> = None;
    let mut srv: Option<ID3D11ShaderResourceView> = None;
    // SAFETY: descriptors are valid; out-pointers are valid for the calls.
    unsafe {
        device.CreateTexture2D(&raw const desc, None, Some(&raw mut texture))?;
        let texture = texture.ok_or_else(|| fail("capture"))?;
        device.CreateShaderResourceView(&texture, None, Some(&raw mut srv))?;
        Ok((texture, srv.ok_or_else(|| fail("capture srv"))?))
    }
}

/// Compiles `glass.hlsl` and creates its vertex and pixel shaders.
fn create_shaders(device: &ID3D11Device) -> Result<Shaders> {
    let vs_bytes = compile(s!("VSMain"), s!("vs_4_0"))?;
    let mut vs = None;
    // SAFETY: the bytecode slice outlives the call; the out-pointer is valid.
    unsafe {
        device.CreateVertexShader(&vs_bytes, None::<&ID3D11ClassLinkage>, Some(&raw mut vs))?;
    }
    Ok(Shaders {
        vs: vs.ok_or_else(|| fail("vs"))?,
        ps_glass: create_pixel_shader(device, s!("PSGlass"))?,
        ps_down: create_pixel_shader(device, s!("PSDown"))?,
        ps_up: create_pixel_shader(device, s!("PSUp"))?,
        ps_crop: create_pixel_shader(device, s!("PSCrop"))?,
        ps_up_resolve: create_pixel_shader(device, s!("PSUpResolve"))?,
    })
}

fn create_pixel_shader(device: &ID3D11Device, entry: PCSTR) -> Result<ID3D11PixelShader> {
    let bytes = compile(entry, s!("ps_4_0"))?;
    let mut shader = None;
    // SAFETY: the bytecode slice outlives the call; the out-pointer is valid.
    unsafe {
        device.CreatePixelShader(&bytes, None::<&ID3D11ClassLinkage>, Some(&raw mut shader))?;
    }
    shader.ok_or_else(|| fail("pixel shader"))
}

fn create_states(device: &ID3D11Device) -> Result<(ID3D11SamplerState, ID3D11RasterizerState)> {
    let sampler_desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        MaxLOD: f32::MAX,
        ..D3D11_SAMPLER_DESC::default()
    };
    // The full-target triangle is wound clockwise, so culling must be off.
    let raster_desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        DepthClipEnable: true.into(),
        ..D3D11_RASTERIZER_DESC::default()
    };
    let mut sampler: Option<ID3D11SamplerState> = None;
    let mut raster: Option<ID3D11RasterizerState> = None;
    // SAFETY: descriptors are valid; out-pointers are valid for the calls.
    unsafe {
        device.CreateSamplerState(&raw const sampler_desc, Some(&raw mut sampler))?;
        device.CreateRasterizerState(&raw const raster_desc, Some(&raw mut raster))?;
    }
    Ok((
        sampler.ok_or_else(|| fail("sampler"))?,
        raster.ok_or_else(|| fail("raster"))?,
    ))
}

fn create_layer(dc: &ID2D1DeviceContext, texture: &ID3D11Texture2D) -> Result<ID2D1Bitmap1> {
    let surface: IDXGISurface = texture.cast()?;
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: ManuallyDrop::new(None),
    };
    // SAFETY: the surface and the properties are valid for the call; the bitmap keeps the texture alive.
    unsafe { dc.CreateBitmapFromDxgiSurface(&surface, Some(&raw const props)) }
}

/// Draws `layer` over the whole `size` target at `opacity`; call between `BeginDraw` and `EndDraw`.
pub fn draw_layer(dc: &ID2D1DeviceContext, layer: &ID2D1Bitmap1, size: (u32, u32), opacity: f32) {
    let dest = windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: size.0 as f32,
        bottom: size.1 as f32,
    };
    // SAFETY: the bitmap and destination rectangle are valid for the call, inside a BeginDraw/EndDraw pair.
    unsafe {
        dc.DrawBitmap(
            layer,
            Some(&raw const dest),
            opacity,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
    }
}
