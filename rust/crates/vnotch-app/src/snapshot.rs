//! Offscreen render of a [`Scene`] to a PNG, for verifying the UI without capturing the desktop.

use std::path::Path;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_MAP_OPTIONS_READ, ID2D1Bitmap1, ID2D1DeviceContext,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use crate::draw::Widget;
use crate::gfx::{Canvas, Painter, Scene, create_d3d_device};
use crate::glass::{GlassPass, Source};

const PREVIEW_BACKDROP_GREY: u8 = 0x70;

fn bitmap_props(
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

/// The Liquid Glass layer for `scene` on `size`, drawn over the primary monitor's top edge; `None` for the default skin.
fn glass_layer(
    device: &ID3D11Device,
    dc: &ID2D1DeviceContext,
    scene: &Scene,
    size: (u32, u32),
) -> windows::core::Result<Option<ID2D1Bitmap1>> {
    let Some(look) = scene.glass else {
        return Ok(None);
    };
    let mut pass = GlassPass::new(device, dc, size, Source::Primary)?;
    pass.draw(&look, scene.notch_geom(size.0 as f32), scene.skin_mix)?;
    Ok(Some(pass.layer().clone()))
}

fn render_bgra(
    scene: Option<&Scene>,
    size: (u32, u32),
    draw: impl FnOnce(&Painter, &Canvas<'_>) -> windows::core::Result<()>,
) -> windows::core::Result<Vec<u8>> {
    let device = create_d3d_device((0, 0))?;
    let painter = Painter::new(&device)?;
    let dc = painter.context();
    let layer = scene.map_or(Ok(None), |scene| glass_layer(&device, dc, scene, size))?;
    let dims = D2D_SIZE_U {
        width: size.0,
        height: size.1,
    };
    let target_props = bitmap_props(D2D1_BITMAP_OPTIONS_TARGET);
    let read_props = bitmap_props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
    // SAFETY: plain COM calls on live objects; the mapped memory is copied before `Unmap`.
    unsafe {
        let target = dc.CreateBitmap(dims, None, 0, &raw const target_props)?;
        let readback = dc.CreateBitmap(dims, None, 0, &raw const read_props)?;
        dc.SetTarget(&target);
        dc.BeginDraw();
        let canvas = Canvas {
            size: (size.0 as f32, size.1 as f32),
            glass: layer.as_ref(),
        };
        let drawn = draw(&painter, &canvas);
        let ended = dc.EndDraw(None, None);
        dc.SetTarget(None);
        drawn?;
        ended?;
        readback.CopyFromBitmap(None, &target, None)?;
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

pub(crate) fn to_rgba_over_backdrop(bgra: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bgra.len());
    for px in bgra.as_chunks::<4>().0 {
        let inv = 255 - u16::from(px[3]);
        let back = u16::from(PREVIEW_BACKDROP_GREY) * inv / 255;
        for channel in [px[2], px[1], px[0]] {
            out.push((u16::from(channel) + back).min(255) as u8);
        }
        out.push(255);
    }
    out
}

/// Renders `scene` to a PNG at `path`.
///
/// # Errors
/// Returns a message for GPU failures or when the file cannot be written.
pub fn write_png(
    scene: &Scene,
    widget: &dyn Widget,
    size: (u32, u32),
    path: &Path,
) -> Result<(), String> {
    save_png(Some(scene), size, path, |painter, canvas| {
        painter.draw(canvas, scene, widget)
    })
}

/// Renders what `draw` paints on a `size` pixel canvas, without a glass layer, to a PNG at `path`.
///
/// # Errors
/// Returns a message for GPU failures or when the file cannot be written.
pub fn write_png_with(
    size: (u32, u32),
    path: &Path,
    draw: impl FnOnce(&Painter) -> windows::core::Result<()>,
) -> Result<(), String> {
    save_png(None, size, path, |painter, _| draw(painter))
}

fn save_png(
    scene: Option<&Scene>,
    size: (u32, u32),
    path: &Path,
    draw: impl FnOnce(&Painter, &Canvas<'_>) -> windows::core::Result<()>,
) -> Result<(), String> {
    let bgra = render_bgra(scene, size, draw).map_err(|e| format!("render failed: {e}"))?;
    let rgba = to_rgba_over_backdrop(&bgra);
    image::RgbaImage::from_raw(size.0, size.1, rgba)
        .ok_or_else(|| "pixel buffer size mismatch".to_owned())?
        .save(path)
        .map_err(|e| format!("png write failed: {e}"))
}

/// Renders `widget` over a whole `size` window at DIP-to-pixel `scale` to a PNG at `path`.
///
/// # Errors
/// Returns a message for GPU failures or when the file cannot be written.
pub fn write_surface_png(
    widget: &dyn Widget,
    size: (u32, u32),
    scale: f32,
    path: &Path,
) -> Result<(), String> {
    let canvas = (size.0 as f32, size.1 as f32);
    write_png_with(size, path, |painter| {
        painter.draw_surface(canvas, scale, widget)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_pixels_become_backdrop_and_black_stays_black() {
        let out = to_rgba_over_backdrop(&[0, 0, 0, 0, 0, 0, 0, 255]);
        assert_eq!(
            &out[..4],
            &[
                PREVIEW_BACKDROP_GREY,
                PREVIEW_BACKDROP_GREY,
                PREVIEW_BACKDROP_GREY,
                255
            ]
        );
        assert_eq!(&out[4..], &[0, 0, 0, 255]);
    }
}
