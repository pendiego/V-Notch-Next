//! GPU presentation: a `Direct3D11` swap chain composed by `DirectComposition`, drawn with `Direct2D` and `DirectWrite`.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use windows::Win32::Foundation::{E_FAIL, HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1CreateFactory, ID2D1Bitmap1, ID2D1DeviceContext,
    ID2D1Factory, ID2D1Factory1, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISurface,
    IDXGISwapChain1,
};
use windows::core::{Interface, Result};

use crate::draw::{DrawCx, LocalTime, Widget};
use crate::fonts::Fonts;
use crate::glass::{self, GlassLook, GlassPass, NotchGeom, Source};
use crate::icon_data;
use crate::icons::PathCache;
use crate::log;

mod pill;
mod shadow;

pub(crate) use pill::{EDGE_ROOM_DIP, PillEdge, PillMotion};

/// What to draw in one frame. All lengths are physical pixels.
#[derive(Debug, Clone, Copy)]
pub struct Scene {
    /// Notch width.
    pub width: f32,
    /// Notch height.
    pub height: f32,
    /// Bottom corner radius.
    pub radius: f32,
    /// Opacity of the expanded content, `0..=1`.
    pub content_alpha: f32,
    /// Opacity of the notch itself (body, glass, flares and content), `0..=1`.
    pub notch_alpha: f32,
    /// Offset of the whole notch from its resting place in pixels (a dragged banner).
    pub offset: (f32, f32),
    /// DIP to pixel scale of the monitor.
    pub scale: f32,
    /// Wall-clock time of this frame.
    pub time: LocalTime,
    /// Liquid Glass look when the glass skin is selected, otherwise `None`.
    pub glass: Option<GlassLook>,
    /// Crossfade from the default skin (`0`) to the glass skin (`1`).
    pub skin_mix: f32,
    /// Top edge of the notch in pixels; `0` for the default notch hanging from the screen edge.
    pub top: f32,
    /// Whether the top corners are rounded (dynamic island) instead of hidden above the screen edge.
    pub round_top: bool,
    /// Whether the flares joining the notch to the screen edge are drawn.
    pub ears: bool,
    /// What moves the folded pill's liquid edge.
    pub pill: PillMotion,
}

/// Width of each flare joining the notch to the top edge of the screen, in DIPs (`LeftEar`/`RightEar`).
pub const EAR_WIDTH_DIP: f32 = 17.0;
/// Height of the flares, in DIPs.
pub const EAR_HEIGHT_DIP: f32 = 16.0;

const TRANSPARENT: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

impl Scene {
    /// The notch's geometry in a `canvas_width`-pixel target, for the glass pass.
    #[must_use]
    pub fn notch_geom(&self, canvas_width: f32) -> NotchGeom {
        NotchGeom {
            left: (canvas_width - self.width) / 2.0 + self.offset.0,
            top: self.top + self.offset.1,
            width: self.width,
            height: self.height,
            radius: self.radius,
            round_top: self.round_top,
        }
    }
}

/// The target a frame is drawn on: its size in pixels and the Liquid Glass layer rendered for it, if any.
#[derive(Clone, Copy)]
pub struct Canvas<'a> {
    /// Width and height of the target in pixels.
    pub size: (f32, f32),
    /// Glass layer, drawn over the default notch body.
    pub glass: Option<&'a ID2D1Bitmap1>,
}

/// Direct2D resources that turn a [`Scene`] into pixels on any target bitmap.
pub struct Painter {
    dc: ID2D1DeviceContext,
    fill: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    dwrite: IDWriteFactory,
    fonts: Fonts,
    paths: PathCache,
    shadow_dc: ID2D1DeviceContext,
    shadow: Cell<bool>,
    shadow_cache: RefCell<Option<shadow::Cached>>,
}

/// Creates a hardware Direct3D device on the adapter that drives the output under desktop `point`.
///
/// Desktop Duplication needs the device on the output's own adapter; with no matching output the
/// default hardware adapter is used.
pub(crate) fn create_d3d_device(point: (i32, i32)) -> Result<ID3D11Device> {
    let adapter: Option<IDXGIAdapter> = glass::capture::adapter_at(point)
        .map(|a| a.cast())
        .transpose()?;
    let driver = if adapter.is_some() {
        D3D_DRIVER_TYPE_UNKNOWN
    } else {
        D3D_DRIVER_TYPE_HARDWARE
    };
    let mut device: Option<ID3D11Device> = None;
    // SAFETY: out-pointer is a valid `Option<ID3D11Device>`; no feature-level array is supplied; the adapter
    // (when present) is a live object for the duration of the call.
    unsafe {
        D3D11CreateDevice(
            adapter.as_ref(),
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            None,
        )?;
    }
    device.ok_or_else(|| windows::core::Error::from(E_FAIL))
}

pub(crate) fn create_swapchain(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<IDXGISwapChain1> {
    let dxgi: IDXGIDevice = device.cast()?;
    // SAFETY: plain COM calls on live objects; the descriptor is fully initialized.
    unsafe {
        let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        factory.CreateSwapChainForComposition(device, &raw const desc, None)
    }
}

pub(crate) fn attach_composition(
    device: &ID3D11Device,
    hwnd: *mut core::ffi::c_void,
    swapchain: &IDXGISwapChain1,
) -> Result<(
    IDCompositionDevice,
    IDCompositionTarget,
    IDCompositionVisual,
)> {
    let dxgi: IDXGIDevice = device.cast()?;
    // SAFETY: plain COM calls on live objects; `hwnd` is the window that will own the target.
    unsafe {
        let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
        let target = dcomp.CreateTargetForHwnd(HWND(hwnd), true)?;
        let visual = dcomp.CreateVisual()?;
        visual.SetContent(swapchain)?;
        target.SetRoot(&visual)?;
        dcomp.Commit()?;
        Ok((dcomp, target, visual))
    }
}

/// The round-capped, round-joined stroke used for lines and outlines.
fn round_stroke(factory: &ID2D1Factory1) -> Result<ID2D1StrokeStyle> {
    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 10.0,
        dashStyle: D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
    };
    // SAFETY: plain COM call on a live factory; `props` lives for the call.
    unsafe { ID2D1Factory::CreateStrokeStyle(factory, &raw const props, None) }
}

impl Painter {
    /// Builds the Direct2D device context and shared resources on `device`.
    ///
    /// # Errors
    /// Returns the first failing COM call.
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let dxgi: IDXGIDevice = device.cast()?;
        // SAFETY: plain COM calls on live objects.
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = factory.CreateDevice(&dxgi)?;
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            // Draw in physical pixels.
            dc.SetDpi(96.0, 96.0);
            let shadow_dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            shadow_dc.SetDpi(96.0, 96.0);
            let round = round_stroke(&factory)?;
            let black = D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            };
            let fill = dc.CreateSolidColorBrush(&raw const black, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let paths = PathCache::new(factory.cast::<ID2D1Factory>()?);
            Ok(Self {
                dc,
                fill,
                round,
                fonts: Fonts::load(&dwrite),
                dwrite,
                paths,
                shadow_dc,
                shadow: Cell::new(false),
                shadow_cache: RefCell::new(None),
            })
        }
    }

    /// The device context, for callers that manage their own target bitmap.
    #[must_use]
    pub const fn context(&self) -> &ID2D1DeviceContext {
        &self.dc
    }

    fn draw_ears(cx: &DrawCx<'_>, left: f32, scene: &Scene) -> Result<()> {
        let (width, height) = (EAR_WIDTH_DIP * scene.scale, EAR_HEIGHT_DIP * scene.scale);
        let black = crate::draw::Color(0, 0, 0, 255);
        cx.icon(
            icon_data::EAR_LEFT,
            (left - width, scene.top, width, height),
            black,
        )?;
        cx.icon(
            icon_data::EAR_RIGHT,
            (left + scene.width, scene.top, width, height),
            black,
        )
    }

    /// Fills the folded pill with its sagging bottom edge; false when the outline could not be built.
    fn fill_sagging(&self, left: f32, top: f32, scene: &Scene) -> bool {
        let sag = 1.0 - scene.content_alpha;
        if !scene.ears || sag <= 0.0 {
            return false;
        }
        let edge = PillEdge {
            left,
            width: scene.width,
            radius: scene.radius,
            scale: scene.scale,
            motion: scene.pill,
        };
        let bottom = scene.top + scene.height;
        let Ok(outline) = edge.outline(self.paths.factory(), (top, bottom), sag) else {
            return false;
        };
        // SAFETY: drawing happens between BeginDraw/EndDraw on a live context and target.
        unsafe { self.dc.FillGeometry(&outline, &self.fill, None) };
        true
    }

    fn fill_shape(&self, left: f32, scene: &Scene, alpha: f32) {
        let top = if scene.round_top {
            scene.top
        } else {
            scene.top - scene.radius
        };
        // SAFETY: drawing happens between BeginDraw/EndDraw on a live context and target.
        unsafe {
            let black = D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: alpha,
            };
            self.fill.SetColor(&raw const black);
            self.dc.Clear(Some(&TRANSPARENT));
        }
        if self.fill_sagging(left, top, scene) {
            return;
        }
        let shape = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left,
                top,
                right: left + scene.width,
                bottom: scene.top + scene.height,
            },
            radiusX: scene.radius,
            radiusY: scene.radius,
        };
        // SAFETY: drawing happens between BeginDraw/EndDraw on a live context and target.
        unsafe { self.dc.FillRoundedRectangle(&raw const shape, &self.fill) };
    }

    /// Clears the target and draws the notch shape plus `widget` on `canvas`.
    ///
    /// With a glass layer, the layer is drawn over the default body, which fades out by `scene.skin_mix`.
    /// The layer must have been rendered for this frame before `BeginDraw`.
    ///
    /// Must be called between `BeginDraw` and `EndDraw`.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call from the widget.
    pub fn draw(&self, canvas: &Canvas<'_>, scene: &Scene, widget: &dyn Widget) -> Result<()> {
        let (canvas_width, canvas_height) = canvas.size;
        let scene = &Scene {
            top: scene.top + scene.offset.1,
            ..*scene
        };
        let left = (canvas_width - scene.width) / 2.0 + scene.offset.0;
        let fill_alpha = if canvas.glass.is_some() {
            1.0 - scene.skin_mix
        } else {
            1.0
        };
        if self.shadow.get() && scene.notch_alpha > 0.0 {
            self.draw_notch_shadow(left, scene)?;
        }
        self.fill_shape(left, scene, fill_alpha * scene.notch_alpha);
        if let Some(layer) = canvas.glass {
            glass::draw_layer(
                &self.dc,
                layer,
                (canvas_width as u32, canvas_height as u32),
                scene.skin_mix * scene.notch_alpha,
            );
        }
        self.draw_ink(left, scene, widget)
    }

    /// Clears the target and draws `widget` over a canvas of `size` pixels, without the notch shape
    /// or glass; `scale` is the DIP-to-pixel factor the widget applies to its coordinates.
    ///
    /// Must be called between `BeginDraw` and `EndDraw`.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call from the widget.
    pub fn draw_surface(&self, size: (f32, f32), scale: f32, widget: &dyn Widget) -> Result<()> {
        // SAFETY: drawing happens between BeginDraw/EndDraw on a live context and target.
        unsafe { self.dc.Clear(Some(&TRANSPARENT)) };
        let cx = DrawCx {
            dc: &self.dc,
            dwrite: &self.dwrite,
            round: &self.round,
            paths: &self.paths,
            fonts: &self.fonts,
            scale,
            alpha: 1.0,
        };
        let area = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: size.0,
            bottom: size.1,
        };
        widget.draw(&cx, area, &LocalTime::now())
    }

    /// The flares and, once the notch has opened enough, the widget's content.
    fn draw_ink(&self, left: f32, scene: &Scene, widget: &dyn Widget) -> Result<()> {
        let ink = DrawCx {
            dc: &self.dc,
            dwrite: &self.dwrite,
            round: &self.round,
            paths: &self.paths,
            fonts: &self.fonts,
            scale: scene.scale,
            alpha: scene.notch_alpha,
        };
        if scene.ears {
            Self::draw_ears(&ink, left, scene)?;
        }
        let area = D2D_RECT_F {
            left,
            top: scene.top,
            right: left + scene.width,
            bottom: scene.top + scene.height,
        };
        if scene.content_alpha > 0.01 {
            let cx = DrawCx {
                alpha: scene.content_alpha * scene.notch_alpha,
                ..ink
            };
            widget.draw(&cx, area, &scene.time)?;
        } else {
            widget.draw_collapsed(&ink, area, &scene.time)?;
        }
        Ok(())
    }
}

/// The Liquid Glass pass of one window, created on the first glass frame.
enum GlassSlot {
    /// Not created yet.
    Unset,
    /// Ready to draw.
    Ready(Box<GlassPass>),
    /// Creation or drawing failed; the window stays on the default skin.
    Failed,
}

/// Owns the device chain and the composition tree for one window.
pub struct Gfx {
    device: ID3D11Device,
    swapchain: IDXGISwapChain1,
    painter: Painter,
    hwnd: *mut c_void,
    glass: RefCell<GlassSlot>,
    // Kept alive: DirectComposition releases the tree when these drop.
    _dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    width: u32,
    height: u32,
    glass_reported: Cell<bool>,
}

impl Gfx {
    /// Builds the device chain and attaches the swap chain to `hwnd` through `DirectComposition`.
    ///
    /// The device sits on the adapter that drives the window's centre, so desktop duplication can read it.
    ///
    /// # Errors
    /// Returns the first failing COM call (no hardware device, `DirectComposition` unavailable, ...).
    pub fn new(hwnd: *mut c_void, width: u32, height: u32) -> Result<Self> {
        let device = create_d3d_device(window_centre(hwnd))?;
        let swapchain = create_swapchain(&device, width, height)?;
        let painter = Painter::new(&device)?;
        let (dcomp, target, visual) = attach_composition(&device, hwnd, &swapchain)?;
        Ok(Self {
            device,
            swapchain,
            painter,
            hwnd,
            glass: RefCell::new(GlassSlot::Unset),
            _dcomp: dcomp,
            _target: target,
            _visual: visual,
            width,
            height,
            glass_reported: Cell::new(false),
        })
    }

    /// Polls the desktop behind the glass without drawing; returns `true` when the backdrop changed.
    #[must_use]
    pub fn poll_backdrop(&self) -> bool {
        match &mut *self.glass.borrow_mut() {
            GlassSlot::Ready(pass) => pass.refresh(),
            GlassSlot::Unset | GlassSlot::Failed => false,
        }
    }

    /// Renders the glass layer for `scene`, creating the pass on first use; `None` when the default skin applies.
    fn glass_layer(&self, scene: &Scene, look: GlassLook) -> Option<ID2D1Bitmap1> {
        let mut slot = self.glass.borrow_mut();
        if matches!(*slot, GlassSlot::Unset) {
            let source = Source::Window(self.hwnd);
            *slot = match GlassPass::new(
                &self.device,
                self.painter.context(),
                (self.width, self.height),
                source,
            ) {
                Ok(pass) => GlassSlot::Ready(Box::new(pass)),
                Err(e) => {
                    self.report_glass(&format!("glass pass unavailable, default skin: {e}"));
                    GlassSlot::Failed
                }
            };
        }
        let GlassSlot::Ready(pass) = &mut *slot else {
            return None;
        };
        match pass.draw(&look, scene.notch_geom(self.width as f32), scene.skin_mix) {
            Ok(()) => Some(pass.layer().clone()),
            Err(e) => {
                self.report_glass(&format!("glass draw failed, default skin: {e}"));
                *slot = GlassSlot::Failed;
                None
            }
        }
    }

    fn report_glass(&self, message: &str) {
        if !self.glass_reported.replace(true) {
            log::error("GLASS", message);
        }
    }

    /// Swap-chain size in pixels.
    #[must_use]
    pub const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Turns the notch's drop shadow (`enable_shadow`) on or off; the next frame applies it.
    pub fn set_shadow(&self, on: bool) {
        self.painter.shadow.set(on);
    }

    /// Draws `scene` into the back buffer and presents it, paced by vblank.
    ///
    /// # Errors
    /// Returns the failing COM call; the caller decides whether to rebuild the device chain.
    pub fn render(&self, scene: &Scene, widget: &dyn Widget) -> Result<()> {
        let layer = scene.glass.and_then(|look| self.glass_layer(scene, look));
        let canvas = Canvas {
            size: (self.width as f32, self.height as f32),
            glass: layer.as_ref(),
        };
        self.present(|painter| painter.draw(&canvas, scene, widget))
    }

    /// Runs `draw` between `BeginDraw` and `EndDraw` on the back buffer, then presents it.
    ///
    /// # Errors
    /// Returns the failing COM call, or the first error of `draw`.
    pub fn present(&self, draw: impl FnOnce(&Painter) -> Result<()>) -> Result<()> {
        let dc = self.painter.context();
        let bitmap = self.back_buffer_bitmap()?;
        // SAFETY: the bitmap target is set and detached around the draw, on the live device context.
        unsafe {
            dc.SetTarget(&bitmap);
            dc.BeginDraw();
            let drawn = draw(&self.painter);
            let ended = dc.EndDraw(None, None);
            dc.SetTarget(None);
            drawn?;
            ended?;
            self.swapchain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    /// Draws `widget` over the whole back buffer (no notch shape, no glass) and presents it.
    ///
    /// # Errors
    /// Returns the failing COM call; the caller decides whether to rebuild the device chain.
    pub fn render_full(&self, widget: &dyn Widget, scale: f32) -> Result<()> {
        let dc = self.painter.context();
        let bitmap = self.back_buffer_bitmap()?;
        let size = (self.width as f32, self.height as f32);
        // SAFETY: the bitmap target is set and detached around the draw, on the live device context.
        unsafe {
            dc.SetTarget(&bitmap);
            dc.BeginDraw();
            let drawn = self.painter.draw_surface(size, scale, widget);
            let ended = dc.EndDraw(None, None);
            dc.SetTarget(None);
            drawn?;
            ended?;
            self.swapchain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    /// A Direct2D target bitmap over the swap chain's back buffer.
    fn back_buffer_bitmap(&self) -> Result<ID2D1Bitmap1> {
        // SAFETY: the back buffer is a live DXGI surface owned by the swap chain for this frame.
        unsafe {
            let surface: IDXGISurface = self.swapchain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            self.painter
                .context()
                .CreateBitmapFromDxgiSurface(&surface, Some(&raw const props))
        }
    }
}

/// The centre of the window's desktop rectangle, or the origin when the window is gone.
pub(crate) fn window_centre(hwnd: *mut c_void) -> (i32, i32) {
    glass::capture::window_bounds(hwnd).map_or((0, 0), |(left, top, right, bottom)| {
        (i32::midpoint(left, right), i32::midpoint(top, bottom))
    })
}

impl Painter {
    /// A drawing context at `scale` DIP-to-pixel with full opacity, for content outside a [`Scene`].
    #[must_use]
    pub const fn cx(&self, scale: f32) -> DrawCx<'_> {
        DrawCx {
            dc: &self.dc,
            dwrite: &self.dwrite,
            round: &self.round,
            paths: &self.paths,
            fonts: &self.fonts,
            scale,
            alpha: 1.0,
        }
    }
}
