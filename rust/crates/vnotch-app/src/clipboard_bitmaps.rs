//! Pixel preparation for the Clipboard page, done on the store worker: cover-fitted thumbnails with
//! rounded top corners, fitted detail images and shell icons, all as premultiplied BGRA ready for
//! the Direct2D bitmaps the UI thread uploads.

use image::imageops::FilterType;
use image::{ImageFormat, RgbaImage};
use vnotch_rust::sys::m04::shell_icons::extract_icon_or_thumbnail_bgra8;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1, ID2D1DeviceContext,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;

/// `SHGFI_USEFILEATTRIBUTES`: look the icon up by name without touching the file.
const SHGFI_USEFILEATTRIBUTES: u32 = 0x10;
/// Shell icon kinds of [`extract_icon_or_thumbnail_bgra8`].
const ICON_FILE_INFO: u32 = 0;
const ICON_EXTRACT: u32 = 2;

/// Premultiplied BGRA pixels with a pitch of `width * 4`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bgra {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The pixels.
    pub pixels: Vec<u8>,
}

/// Decodes `png`, cover-fits it into `width` x `height` pixels with the top two corners rounded by
/// `radius` pixels; the bottom corners stay square because the card footer continues below them.
#[must_use]
pub fn thumbnail_bgra(png: &[u8], width: u32, height: u32, radius: f32) -> Option<Bgra> {
    if width == 0 || height == 0 {
        return None;
    }
    let source = decode(png)?;
    let cropped = cover_crop(&source, width, height);
    drop(source);
    let resized = image::imageops::resize(&cropped, width, height, FilterType::Triangle);
    let mut pixels = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for (x, y, px) in resized.enumerate_pixels() {
        let coverage = corner_coverage(x, y, width, radius);
        push_premultiplied(&mut pixels, px.0, coverage);
    }
    Some(Bgra {
        width,
        height,
        pixels,
    })
}

/// Decodes `png` scaled down so neither edge exceeds `max_edge` pixels.
#[must_use]
pub fn fit_bgra(png: &[u8], max_edge: u32) -> Option<Bgra> {
    let source = decode(png)?;
    let (w, h) = source.dimensions();
    let scale = (f64::from(max_edge) / f64::from(w.max(h))).min(1.0);
    let (tw, th) = (
        ((f64::from(w) * scale).round() as u32).max(1),
        ((f64::from(h) * scale).round() as u32).max(1),
    );
    let fitted = if (tw, th) == (w, h) {
        source
    } else {
        image::imageops::resize(&source, tw, th, FilterType::Triangle)
    };
    let mut pixels = Vec::with_capacity((tw as usize) * (th as usize) * 4);
    for px in fitted.pixels() {
        push_premultiplied(&mut pixels, px.0, 1.0);
    }
    Some(Bgra {
        width: tw,
        height: th,
        pixels,
    })
}

/// The large shell icon of `path`: by file type when `by_type` (the path need not exist),
/// otherwise the icon embedded in the executable (`FileIconProvider`).
#[must_use]
pub fn icon_bgra(path: &str, by_type: bool) -> Option<Bgra> {
    let found = if by_type {
        extract_icon_or_thumbnail_bgra8(path, ICON_FILE_INFO, 0, SHGFI_USEFILEATTRIBUTES)
    } else {
        extract_icon_or_thumbnail_bgra8(path, ICON_EXTRACT, 0, 0)
            .or_else(|_| extract_icon_or_thumbnail_bgra8(path, ICON_FILE_INFO, 0, 0))
    };
    let (w, h, straight) = found.ok()?;
    let (width, height) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    if width == 0 || height == 0 || straight.len() < (width * height * 4) as usize {
        return None;
    }
    let (pixels, _) = straight.as_chunks::<4>();
    let mut out = Vec::with_capacity(straight.len());
    for px in pixels {
        let alpha = f32::from(px[3]) / 255.0;
        let channel = |c: u8| (f32::from(c) * alpha).round() as u8;
        out.extend_from_slice(&[channel(px[0]), channel(px[1]), channel(px[2]), px[3]]);
    }
    Some(Bgra {
        width,
        height,
        pixels: out,
    })
}

/// Decodes the JPEG `jpeg`, scales it to a `size` x `size` square and rounds all four corners by
/// `radius` pixels.
#[must_use]
pub fn rounded_square_jpeg_bgra(jpeg: &[u8], size: u32, radius: f32) -> Option<Bgra> {
    let source = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    let resized = image::imageops::resize(&source, size, size, FilterType::Lanczos3);
    let mut pixels = Vec::with_capacity((size as usize).pow(2) * 4);
    for (x, y, px) in resized.enumerate_pixels() {
        let coverage = corner_coverage(x, y.min(size - 1 - y), size, radius);
        push_premultiplied(&mut pixels, px.0, coverage);
    }
    Some(Bgra {
        width: size,
        height: size,
        pixels,
    })
}

fn decode(png: &[u8]) -> Option<RgbaImage> {
    Some(
        image::load_from_memory_with_format(png, ImageFormat::Png)
            .ok()?
            .to_rgba8(),
    )
}

/// The largest centred region of `source` with the target aspect ratio.
fn cover_crop(source: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let (sw, sh) = source.dimensions();
    let target = f64::from(width) / f64::from(height);
    let (cw, ch) = if f64::from(sw) / f64::from(sh) > target {
        ((f64::from(sh) * target).round() as u32, sh)
    } else {
        (sw, (f64::from(sw) / target).round() as u32)
    };
    let (cw, ch) = (cw.clamp(1, sw), ch.clamp(1, sh));
    let x = (sw - cw) / 2;
    let y = (sh - ch) / 2;
    image::imageops::crop_imm(source, x, y, cw, ch).to_image()
}

/// Opacity of the pixel at `(x, y)` inside the rounded top corners; `1.0` everywhere else.
fn corner_coverage(x: u32, y: u32, width: u32, radius: f32) -> f32 {
    if radius <= 0.0 || y as f32 >= radius {
        return 1.0;
    }
    let px = x as f32 + 0.5;
    let py = y as f32 + 0.5;
    let cx = if px < radius {
        radius
    } else if px > width as f32 - radius {
        width as f32 - radius
    } else {
        return 1.0;
    };
    let distance = ((px - cx).powi(2) + (py - radius).powi(2)).sqrt();
    (radius + 0.5 - distance).clamp(0.0, 1.0)
}

fn push_premultiplied(out: &mut Vec<u8>, rgba: [u8; 4], coverage: f32) {
    let alpha = f32::from(rgba[3]) / 255.0 * coverage;
    let channel = |c: u8| (f32::from(c) * alpha).round() as u8;
    out.extend_from_slice(&[
        channel(rgba[2]),
        channel(rgba[1]),
        channel(rgba[0]),
        (alpha * 255.0).round() as u8,
    ]);
}

/// Uploads `image` to a Direct2D bitmap usable on `dc`.
///
/// # Errors
/// Returns the failing `CreateBitmap` call.
pub fn upload(dc: &ID2D1DeviceContext, image: &Bgra) -> Result<ID2D1Bitmap1> {
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: std::mem::ManuallyDrop::new(None),
    };
    let size = D2D_SIZE_U {
        width: image.width,
        height: image.height,
    };
    // SAFETY: `image.pixels` holds `width * height` premultiplied pixels with a pitch of
    // `width * 4`, and the bitmap copies them during the call.
    unsafe {
        dc.CreateBitmap(
            size,
            Some(image.pixels.as_ptr().cast()),
            image.width * 4,
            &raw const props,
        )
    }
}
