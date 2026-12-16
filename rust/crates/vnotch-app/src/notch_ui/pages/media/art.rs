//! Bitmaps of the Media page for Slint: the cover, its halo and the two radial-masked backdrop layers.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::media_art::Artwork;
use crate::media_tint::{RadialMask, Rect};

/// The dominant colour of `art` (see `vnotch_core::media::palette`); its pixels are opaque in practice, so premultiplication is ignored.
pub(super) fn dominant_tint(art: &Artwork) -> Option<[u8; 3]> {
    let rgba: Vec<u8> = art
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect();
    vnotch_core::media::palette::dominant_color(&rgba)
}

/// The premultiplied BGRA pixels of `art` as a Slint image.
pub(super) fn image_of(art: &Artwork) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(art.width.max(1), art.height.max(1));
    for (dst, src) in buffer
        .make_mut_slice()
        .iter_mut()
        .zip(art.bgra.as_chunks::<4>().0)
    {
        *dst = Rgba8Pixel {
            r: src[2],
            g: src[1],
            b: src[0],
            a: src[3],
        };
    }
    Image::from_rgba8_premultiplied(buffer)
}

/// The alpha (`0..=1`) of `mask` at distance `t` (fractions of its radius): linear between its stops, clamped at the
/// ends, like the former radial gradient the old page used as an opacity brush.
pub(super) fn mask_alpha(mask: &RadialMask, t: f64) -> f64 {
    let stops = &mask.stops;
    if t <= stops[0].0 {
        return f64::from(stops[0].1) / 255.0;
    }
    for pair in stops.windows(2) {
        let ((p0, a0), (p1, a1)) = (pair[0], pair[1]);
        if t <= p1 {
            let f = if p1 > p0 { (t - p0) / (p1 - p0) } else { 1.0 };
            return (f64::from(a0) + (f64::from(a1) - f64::from(a0)) * f) / 255.0;
        }
    }
    f64::from(stops[stops.len() - 1].1) / 255.0
}

/// The bilinear sample of the premultiplied BGRA `art` at `(u, v)` in `0..=1`, as four channels in `0..=255`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "artwork is at most a few hundred pixels across, so sizes are exact in f64 and the clamped indices fit usize"
)]
fn sample(art: &Artwork, across: f64, down: f64) -> [f64; 4] {
    let (cols, rows) = (art.width as usize, art.height as usize);
    let x = (across * cols as f64 - 0.5).clamp(0.0, (cols - 1) as f64);
    let y = (down * rows as f64 - 0.5).clamp(0.0, (rows - 1) as f64);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(cols - 1), (y0 + 1).min(rows - 1));
    let (fx, fy) = (x - x0 as f64, y - y0 as f64);
    let at = |px: usize, py: usize, c: usize| f64::from(art.bgra[(py * cols + px) * 4 + c]);
    let mut out = [0.0; 4];
    for (c, slot) in out.iter_mut().enumerate() {
        let top = at(x0, y0, c) * (1.0 - fx) + at(x1, y0, c) * fx;
        let bottom = at(x0, y1, c) * (1.0 - fx) + at(x1, y1, c) * fx;
        *slot = top * (1.0 - fy) + bottom * fy;
    }
    out
}

/// One backdrop layer: `blurred` stretched over `bounds` (page DIPs, one pixel per DIP), faded by `mask` and by
/// `opacity` (the layer's `PushLayer` opacity), as a premultiplied image.
pub(super) fn backdrop_layer(blurred: &Artwork, bounds: Rect, fade: (RadialMask, f32)) -> Image {
    let (width, height, pixels) = layer_pixels(blurred, bounds, fade);
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    buffer.make_mut_slice().copy_from_slice(&pixels);
    Image::from_rgba8_premultiplied(buffer)
}

/// The size and premultiplied pixels of [`backdrop_layer`].
#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a backdrop is a few hundred pixels across: sizes and indices are exact in f64 and u32, and channels are clamped to 0..=255"
)]
fn layer_pixels(
    blurred: &Artwork,
    bounds: Rect,
    (mask, opacity): (RadialMask, f32),
) -> (u32, u32, Vec<Rgba8Pixel>) {
    let width = bounds.width.ceil().max(1.0) as u32;
    let height = bounds.height.ceil().max(1.0) as u32;
    let mut pixels = vec![
        Rgba8Pixel {
            r: 0,
            g: 0,
            b: 0,
            a: 0
        };
        width as usize * height as usize
    ];
    let (cx, cy) = (
        mask.center.0 * f64::from(width),
        mask.center.1 * f64::from(height),
    );
    let (rx, ry) = (
        mask.radius.0 * f64::from(width),
        mask.radius.1 * f64::from(height),
    );
    for (i, px) in pixels.iter_mut().enumerate() {
        let (x, y) = (
            f64::from(i as u32 % width) + 0.5,
            f64::from(i as u32 / width) + 0.5,
        );
        let t = (((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2)).sqrt();
        let gain = mask_alpha(&mask, t) * f64::from(opacity);
        if gain <= 0.0 {
            continue;
        }
        let s = sample(blurred, x / f64::from(width), y / f64::from(height));
        let channel = |c: f64| (c * gain).round().clamp(0.0, 255.0) as u8;
        *px = Rgba8Pixel {
            r: channel(s[2]),
            g: channel(s[1]),
            b: channel(s[0]),
            a: channel(s[3]),
        };
    }
    (width, height, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_tint::PRIMARY_MASK;

    fn flat(value: u8) -> Artwork {
        Artwork {
            generation: 1,
            width: 4,
            height: 4,
            bgra: vec![value; 4 * 4 * 4],
            subject: None,
        }
    }

    #[test]
    fn mask_is_opaque_at_the_centre_and_clear_past_the_last_stop() {
        assert!((mask_alpha(&PRIMARY_MASK, 0.0) - 1.0).abs() < 1e-9);
        assert!(mask_alpha(&PRIMARY_MASK, 0.99).abs() < 1e-9);
        let mid = mask_alpha(&PRIMARY_MASK, 0.175);
        assert!((mid - 0.8).abs() < 1e-9, "halfway from 0xFF to 0x99: {mid}");
    }

    #[test]
    fn layer_fades_from_the_mask_centre() {
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
        };
        let (width, _, pixels) = layer_pixels(&flat(200), bounds, (PRIMARY_MASK, 0.5));
        assert_eq!(width, 100);
        let centre = pixels[28 * 100 + 30];
        let corner = pixels[49 * 100 + 99];
        assert!(centre.a > 90 && centre.a < 110, "centre alpha {}", centre.a);
        assert_eq!(corner.a, 0);
    }
}
