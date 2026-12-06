//! The D3D11 device the capture runs on, and the staging copy that reads a captured BGRA frame back to memory.

use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
use windows::core::Interface;

/// The device, its immediate context and the WinRT wrapper that Windows.Graphics.Capture needs.
pub struct Gpu {
    /// The hardware D3D11 device with BGRA support.
    pub device: ID3D11Device,
    /// Its immediate context; only the recorder worker uses it.
    pub context: ID3D11DeviceContext,
    /// The same device as a WinRT `IDirect3DDevice`, for the capture frame pool.
    pub winrt: IDirect3DDevice,
}

impl Gpu {
    /// Creates the hardware device.
    ///
    /// # Errors
    /// Returns the failing D3D11 or WinRT call as text.
    pub fn new() -> Result<Self, String> {
        let mut device = None;
        let mut context = None;
        // SAFETY: out-pointers to locals; the default adapter (`None`) and the hardware driver are valid inputs.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                Some(&raw mut context),
            )
        }
        .map_err(|e| format!("D3D11 device: {e}"))?;
        let device = device.ok_or("D3D11 device was not created")?;
        let context = context.ok_or("D3D11 context was not created")?;
        let dxgi: IDXGIDevice = device.cast().map_err(|e| format!("DXGI device: {e}"))?;
        // SAFETY: wraps a live DXGI device in the WinRT device type; `dxgi` outlives the call.
        let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .map_err(|e| format!("WinRT D3D device: {e}"))?;
        let winrt = inspectable
            .cast::<IDirect3DDevice>()
            .map_err(|e| format!("WinRT D3D device cast: {e}"))?;
        Ok(Self {
            device,
            context,
            winrt,
        })
    }
}

/// A staging texture the size of the recording, used to read captured frames into system memory.
pub struct Readback {
    context: ID3D11DeviceContext,
    staging: ID3D11Texture2D,
    width: u32,
    height: u32,
}

impl Readback {
    /// Creates the staging texture for `width` x `height` BGRA frames on the device of `gpu`.
    ///
    /// # Errors
    /// Returns the failing D3D11 call as text.
    pub fn new(gpu: &Gpu, width: u32, height: u32) -> Result<Self, String> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
            MiscFlags: 0,
        };
        let mut staging = None;
        // SAFETY: `desc` is fully initialised and `staging` is a valid out-pointer.
        unsafe {
            gpu.device
                .CreateTexture2D(&raw const desc, None, Some(&raw mut staging))
        }
        .map_err(|e| format!("staging texture: {e}"))?;
        let staging = staging.ok_or("staging texture was not created")?;
        Ok(Self {
            context: gpu.context.clone(),
            staging,
            width,
            height,
        })
    }

    /// Copies `frame` (a BGRA texture of the recording's size) into `dst`, which takes `stride` bytes per row.
    ///
    /// # Errors
    /// Returns the failing D3D11 call, or a size mismatch, as text.
    pub fn read(
        &self,
        frame: &ID3D11Texture2D,
        dst: &mut [u8],
        stride: usize,
    ) -> Result<(), String> {
        let row_bytes = self.width as usize * 4;
        let rows = self.height as usize;
        if stride < row_bytes || dst.len() < stride * rows {
            return Err("frame buffer is too small".to_owned());
        }
        let source: ID3D11Resource = frame.cast().map_err(|e| format!("frame resource: {e}"))?;
        let target: ID3D11Resource = self
            .staging
            .cast()
            .map_err(|e| format!("staging resource: {e}"))?;
        // SAFETY: both resources are live textures of identical size and format on this device and context.
        unsafe { self.context.CopyResource(&target, &source) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `target` is a staging texture; the map is released below on every path that succeeds.
        unsafe {
            self.context
                .Map(&target, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))
        }
        .map_err(|e| format!("frame map: {e}"))?;
        let pitch = mapped.RowPitch as usize;
        if pitch < row_bytes || mapped.pData.is_null() {
            // SAFETY: balances the successful `Map` above.
            unsafe { self.context.Unmap(&target, 0) };
            return Err("frame map has an unexpected layout".to_owned());
        }
        // SAFETY: while mapped, the subresource holds `rows` rows of `pitch` bytes at `pData`.
        let src = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * rows) };
        copy_rows(
            src,
            dst,
            Rows {
                count: rows,
                bytes: row_bytes,
                src_pitch: pitch,
                dst_stride: stride,
            },
        );
        // SAFETY: balances the successful `Map` above; `src` is not used after this.
        unsafe { self.context.Unmap(&target, 0) };
        Ok(())
    }
}

/// The shape of a frame copy: `count` rows of `bytes` each, `src_pitch` apart in the source and `dst_stride`
/// apart in the destination.
#[derive(Clone, Copy)]
struct Rows {
    count: usize,
    bytes: usize,
    src_pitch: usize,
    dst_stride: usize,
}

/// Copies the rows of `src` into `dst`, the left `bytes` of each row.
fn copy_rows(src: &[u8], dst: &mut [u8], rows: Rows) {
    for (y, out) in dst.chunks_mut(rows.dst_stride).take(rows.count).enumerate() {
        let start = y * rows.src_pitch;
        out[..rows.bytes].copy_from_slice(&src[start..start + rows.bytes]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_rows_skips_source_padding_and_destination_stride() {
        // Two rows of 4 bytes, 6 bytes apart in the source (2 bytes of padding); 8 bytes apart in the destination.
        let src = [1, 2, 3, 4, 9, 9, 5, 6, 7, 8, 9, 9];
        let mut dst = [0u8; 16];
        copy_rows(
            &src,
            &mut dst,
            Rows {
                count: 2,
                bytes: 4,
                src_pitch: 6,
                dst_stride: 8,
            },
        );
        assert_eq!(&dst[..4], &[1, 2, 3, 4]);
        assert_eq!(&dst[8..12], &[5, 6, 7, 8]);
        assert_eq!(&dst[4..8], &[0, 0, 0, 0]);
    }
}
