//! Album art decoded from the SMTC thumbnail stream, square-cropped like the C# `MediaArtworkService`
//! (`CropToSquare`), as premultiplied BGRA ready for Direct2D.

use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use vnotch_core::imaging::CoreRect;
use vnotch_core::imaging::SubjectBounds;
use vnotch_core::imaging::artwork::detect_any_frame;
use vnotch_core::imaging::smartcrop::ParentCropInfo;
use vnotch_core::media::artwork::{
    ArtworkBoundsInput, compute_square_crop_metrics, detect_content_bounds,
};

use crate::media_smart;

/// Longest side the art is decoded to (C# `MaxDecodePixelDimension`).
const MAX_SIDE: u32 = 512;
/// Largest thumbnail stream read (C# `MaxArtworkDownloadSizeBytes`).
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// Longest side of the sample the frame detector reads.
const FRAME_SAMPLE_SIDE: f64 = 384.0;
/// Frames are only looked for in images at least this big.
const MIN_FRAME_DIMENSION: u32 = 64;
/// Side of the sample the letterbox detector reads.
const BOUNDS_SAMPLE: u32 = 64;

/// Decoded album art.
#[derive(Debug)]
pub struct Artwork {
    /// Changes whenever a new image is decoded, so drawing can cache a bitmap per image.
    pub generation: u64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Premultiplied BGRA pixels, row-major, `width * 4` bytes per row.
    pub bgra: Vec<u8>,
    /// Dominant subject, found only when subject blur is on (C# `GetDominantSubjectBounds`).
    pub subject: Option<SubjectBounds>,
}

/// Per-track decode switches, from the media settings.
#[derive(Debug, Default, Clone, Copy)]
pub struct DecodeOptions {
    /// Skips the square crop (covers from `SoundCloud` keep their framing).
    pub keep_framing: bool,
    /// Lets the smart-crop model choose the square (`EnableSmartCrop`).
    pub smart_crop: bool,
    /// Looks for the dominant subject (`EnableSubjectBlur`).
    pub subject_blur: bool,
}

/// Decodes a thumbnail and crops it to a square; `options.keep_framing` (covers from `SoundCloud`) skips the crop.
/// `None` when the bytes are not a supported image.
#[must_use]
pub fn decode_with(bytes: &[u8], options: DecodeOptions) -> Option<Artwork> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return None;
    }
    let image = image::load_from_memory(bytes).ok()?;
    let rgba = image.thumbnail(MAX_SIDE, MAX_SIDE).to_rgba8();
    let rgba = if options.keep_framing {
        rgba
    } else {
        crop_to_square(rgba, options.smart_crop)
    };
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let subject = options
        .subject_blur
        .then(|| media_smart::subject_bounds(&rgba))
        .flatten();
    let bgra = rgba
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .flat_map(premultiplied_bgra)
        .collect();
    Some(Artwork {
        generation: 0,
        width,
        height,
        bgra,
        subject,
    })
}

/// C# `CropToSquare`: trims a detected frame or letterbox, then takes the square, from the smart-crop model
/// when `smart` is set and the centred square otherwise (zoomed to 97 % unless nearly square).
fn crop_to_square(rgba: RgbaImage, smart: bool) -> RgbaImage {
    let (width, height) = rgba.dimensions();
    let frame = detect_frame(&rgba);
    let aspect = f64::from(width) / f64::from(height);
    if frame.is_none() && (aspect - 1.0).abs() < 0.02 {
        return rgba;
    }
    let content = frame.unwrap_or_else(|| content_bounds(&rgba));
    let (x, y, w, h) = content;
    let trimmed = f64::from(w) < f64::from(width) * 0.95 || f64::from(h) < f64::from(height) * 0.95;
    let parent = (smart && trimmed).then(|| parent_of(&rgba, content));
    let working = if trimmed {
        image::imageops::crop_imm(&rgba, x, y, w, h).to_image()
    } else {
        rgba
    };
    let (ww, wh) = working.dimensions();
    let square = smart
        .then(|| media_smart::smart_square(&working, square_side(ww, wh), parent))
        .flatten()
        .unwrap_or_else(|| square_rect(ww, wh));
    if !trimmed && square == (0, 0, ww, wh) {
        return working;
    }
    image::imageops::crop_imm(&working, square.0, square.1, square.2, square.3).to_image()
}

/// The uncropped artwork a trimmed view came from: its fingerprint and the view's rectangle inside it.
fn parent_of(rgba: &RgbaImage, (x, y, w, h): (u32, u32, u32, u32)) -> ParentCropInfo {
    ParentCropInfo {
        parent_fingerprint: media_smart::fingerprint(rgba),
        crop_rect: CoreRect {
            x: to_i32(x),
            y: to_i32(y),
            width: to_i32(w),
            height: to_i32(h),
        },
    }
}

/// The centred square of a `width`×`height` image, `(x, y, side, side)`.
fn square_rect(width: u32, height: u32) -> (u32, u32, u32, u32) {
    let side = square_side(width, height);
    ((width - side) / 2, (height - side) / 2, side, side)
}

/// Side of the centred square of a `width`×`height` image.
fn square_side(width: u32, height: u32) -> u32 {
    let metrics = compute_square_crop_metrics(to_i32(width), to_i32(height));
    u32::try_from(metrics.size)
        .unwrap_or(0)
        .clamp(1, width.min(height).max(1))
}

/// A solid frame (white or coloured border) around the art, in source pixels.
fn detect_frame(rgba: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let (width, height) = rgba.dimensions();
    if width.min(height) < MIN_FRAME_DIMENSION {
        return None;
    }
    let scale = (FRAME_SAMPLE_SIDE / f64::from(width.max(height))).min(1.0);
    let sample = resized(rgba, scaled(width, scale), scaled(height, scale));
    let (sw, sh) = sample.dimensions();
    let rect = detect_any_frame(
        &bgra_bytes(&sample),
        [to_i32(sw), to_i32(sh)],
        [to_i32(width), to_i32(height)],
    )
    .ok()
    .flatten()?;
    let x = u32::try_from(rect.x).ok()?;
    let y = u32::try_from(rect.y).ok()?;
    let w = u32::try_from(rect.width).ok()?;
    let h = u32::try_from(rect.height).ok()?;
    (w > 0 && h > 0 && x + w <= width && y + h <= height).then_some((x, y, w, h))
}

/// Content inside dark letterbox/pillarbox bars, in source pixels.
fn content_bounds(rgba: &RgbaImage) -> (u32, u32, u32, u32) {
    let (width, height) = rgba.dimensions();
    let sample = resized(rgba, BOUNDS_SAMPLE, BOUNDS_SAMPLE);
    let pixels = bgra_bytes(&sample);
    let side = to_i32(BOUNDS_SAMPLE);
    let bounds = detect_content_bounds(ArtworkBoundsInput {
        pixels: &pixels,
        stride: side * 4,
        sw: side,
        sh: side,
        width: to_i32(width),
        height: to_i32(height),
        scale_x: f64::from(BOUNDS_SAMPLE) / f64::from(width),
        scale_y: f64::from(BOUNDS_SAMPLE) / f64::from(height),
    });
    let x = u32::try_from(bounds.x).unwrap_or(0).min(width - 1);
    let y = u32::try_from(bounds.y).unwrap_or(0).min(height - 1);
    let w = u32::try_from(bounds.width)
        .unwrap_or(width)
        .clamp(1, width - x);
    let h = u32::try_from(bounds.height)
        .unwrap_or(height)
        .clamp(1, height - y);
    (x, y, w, h)
}

fn resized(rgba: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    DynamicImage::ImageRgba8(rgba.clone())
        .resize_exact(width.max(1), height.max(1), FilterType::Triangle)
        .to_rgba8()
}

/// Straight BGRA bytes of `rgba`, the layout the detectors and the smart-crop engine read.
pub(crate) fn bgra_bytes(rgba: &RgbaImage) -> Vec<u8> {
    rgba.as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|px| [px[2], px[1], px[0], px[3]])
        .collect()
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The scaled side is a positive pixel count no larger than the source side"
)]
fn scaled(side: u32, scale: f64) -> u32 {
    ((f64::from(side) * scale).round() as u32).max(1)
}

fn to_i32(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// One RGBA pixel as premultiplied BGRA.
fn premultiplied_bgra(px: [u8; 4]) -> [u8; 4] {
    let alpha = u16::from(px[3]);
    let scale = |channel: u8| {
        let value = (u16::from(channel) * alpha + 127) / 255;
        u8::try_from(value).unwrap_or(u8::MAX)
    };
    [scale(px[2]), scale(px[1]), scale(px[0]), px[3]]
}
