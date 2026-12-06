//! Offscreen render of popup content to a PNG, for verifying a window without showing it.

use std::path::Path;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_MAP_OPTIONS_READ, ID2D1Bitmap1,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;

use crate::draw::DrawCx;
use crate::gfx::{Painter, create_d3d_device};
use crate::snapshot::to_rgba_over_backdrop;

use super::surface::dip_matrix;

fn props(
    options: windows::Win32::Graphics::Direct2D::D2D1_BITMAP_OPTIONS,
) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: options,
        colorContext: std::mem::ManuallyDrop::new(None),
    }
}

/// Paints `paint` (DIP coordinates, `scale` pixels per DIP) into a `width_px` × `height_px` PNG at `path`.
///
/// # Errors
/// Returns a message for GPU failures or when the file cannot be written.
pub fn write_png(
    size_dip: (f32, f32),
    scale: f32,
    path: &Path,
    paint: impl FnOnce(&DrawCx<'_>) -> Result<()>,
) -> std::result::Result<(), String> {
    let width = (size_dip.0 * scale).round() as u32;
    let height = (size_dip.1 * scale).round() as u32;
    let bgra =
        render_bgra(scale, (width, height), paint).map_err(|e| format!("render failed: {e}"))?;
    let rgba = to_rgba_over_backdrop(&bgra);
    image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "pixel buffer size mismatch".to_owned())?
        .save(path)
        .map_err(|e| format!("png write failed: {e}"))
}

fn render_bgra(
    scale: f32,
    size: (u32, u32),
    paint: impl FnOnce(&DrawCx<'_>) -> Result<()>,
) -> Result<Vec<u8>> {
    let device = create_d3d_device((0, 0))?;
    let painter = Painter::new(&device)?;
    let dc = painter.context();
    let dims = D2D_SIZE_U {
        width: size.0,
        height: size.1,
    };
    let target_props = props(D2D1_BITMAP_OPTIONS_TARGET);
    let read_props = props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
    // SAFETY: plain COM calls on live objects; the readback bitmap is mapped only after the copy.
    unsafe {
        let target = dc.CreateBitmap(dims, None, 0, &raw const target_props)?;
        let readback = dc.CreateBitmap(dims, None, 0, &raw const read_props)?;
        dc.SetTarget(&target);
        dc.BeginDraw();
        dc.SetTransform(&dip_matrix(scale));
        let drawn = paint(&painter.cx(scale));
        let ended = dc.EndDraw(None, None);
        dc.SetTarget(None);
        drawn?;
        ended?;
        readback.CopyFromBitmap(None, &target, None)?;
        read_back(&readback, size)
    }
}

/// Copies the rows of a CPU-readable bitmap into a tightly packed buffer.
///
/// # Safety
/// `readback` must be a live CPU-readable bitmap of `size` pixels.
unsafe fn read_back(readback: &ID2D1Bitmap1, size: (u32, u32)) -> Result<Vec<u8>> {
    // SAFETY: the mapping is valid until `Unmap`; every row read lies inside it.
    unsafe {
        let mapped = readback.Map(D2D1_MAP_OPTIONS_READ)?;
        let row = size.0 as usize * 4;
        let mut out = Vec::with_capacity(row * size.1 as usize);
        for y in 0..size.1 as usize {
            let src = std::slice::from_raw_parts(mapped.bits.add(y * mapped.pitch as usize), row);
            out.extend_from_slice(src);
        }
        readback.Unmap()?;
        Ok(out)
    }
}
