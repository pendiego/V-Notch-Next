//! Ambient blurred album-art backdrop and adaptive palette colours for the Media page
//! (`MainWindow.MediaBackground.cs`).

use vnotch_core::imaging::SubjectBounds;
use vnotch_core::imaging::blur::{
    FastBlurParams, SubjectBlurParams, fast_blur_bgra32, subject_blur_bgra32,
};
use vnotch_core::imaging::palette::{
    compute_brightness_dim, extract_advanced_palette, get_adaptive_blur_opacity,
};

use super::media_page::GLOW_INNER;
use crate::draw::Color;
use crate::media_art::Artwork;
use crate::media_tint::{
    BLUR_DARKEN, Palette, RawPalette, Rgb, Rgba, artist_tint, darkness_boost, lift_dark, luminance,
    progress_dark, resample_bgra, resolve_palette, title_tint,
};
use crate::theme;

const BLUR_SIDE: u32 = 128;
const BLUR_RADIUS: i32 = 8;
const BLUR_PASSES: i32 = 2;
const SECONDARY: Color = Color(255, 255, 255, 0xB3);
/// Side of the cover glow bitmap, stretched over the glow box.
const GLOW_SIDE: u32 = 96;
/// Corner radius of the cover, as a fraction of half the glow box (18 DIPs of 58.6).
const GLOW_CORNER: f32 = 0.307;
/// Opacity of the cover glow at the cover's edge.
const GLOW_OPACITY: f32 = 0.5;

/// Adaptive UI colours derived from the active album art.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MediaColors {
    pub title: Color,
    pub artist: Color,
    pub accent: Color,
    pub progress_dark: Color,
}

impl Default for MediaColors {
    fn default() -> Self {
        Self {
            title: Color::WHITE,
            artist: SECONDARY,
            accent: theme::accent(),
            progress_dark: theme::accent(),
        }
    }
}

/// Cached blurred artwork and extracted palette for the expanded media page.
#[derive(Default)]
pub(crate) struct MediaBackground {
    generation: Option<u64>,
    blurred: Option<Artwork>,
    colors: MediaColors,
    backdrop_opacity: f32,
    dim_opacity: f32,
    glow: Option<Artwork>,
}

impl MediaBackground {
    /// Updates cached palette and blurred backdrop when the artwork generation changes.
    pub(crate) fn sync(&mut self, art: Option<&Artwork>) {
        let next_gen = art.map(|a| a.generation);
        if self.generation == next_gen {
            return;
        }
        self.generation = next_gen;
        let Some(art) = art else {
            self.blurred = None;
            self.glow = None;
            self.colors = MediaColors::default();
            self.backdrop_opacity = 0.0;
            self.dim_opacity = 0.0;
            return;
        };
        let straight = resample_bgra(
            &art.bgra,
            (art.width as usize, art.height as usize),
            (BLUR_SIDE as usize, BLUR_SIDE as usize),
        );
        let palette = extract_palette(&straight);
        let lum = luminance(palette.main);
        let lifted = lift_dark(palette.sub);
        let title_rgb = title_tint(lifted);
        self.colors = MediaColors {
            title: rgb(title_rgb),
            artist: rgba(artist_tint(title_rgb)),
            accent: rgb(lifted),
            progress_dark: rgb(progress_dark(lifted)),
        };
        self.glow = Some(cover_glow(art.generation, self.colors.accent, GLOW_INNER));
        let target = get_adaptive_blur_opacity(lum, 0.0);
        self.backdrop_opacity = darkness_boost(target, lum) as f32;
        self.dim_opacity = compute_brightness_dim(&straight, (BLUR_SIDE * BLUR_SIDE) as i32) as f32;
        self.blurred = blur_artwork(art, &straight);
    }

    /// The blurred backdrop artwork, when the artwork has one.
    pub(crate) fn blurred(&self) -> Option<&Artwork> {
        self.blurred.as_ref()
    }

    /// The cover's soft halo bitmap.
    pub(crate) fn glow(&self) -> Option<&Artwork> {
        self.glow.as_ref()
    }

    /// Opacity of the two backdrop layers' base.
    pub(crate) fn backdrop_opacity(&self) -> f32 {
        self.backdrop_opacity
    }

    /// Opacity of the black dim over the backdrop.
    pub(crate) fn dim_opacity(&self) -> f32 {
        self.dim_opacity
    }

    pub(crate) fn colors(&self) -> MediaColors {
        // Without artwork the palette is the live accent, which can change while the generation does not.
        if self.generation.is_none() {
            return MediaColors::default();
        }
        self.colors
    }
}

fn extract_palette(straight_bgra: &[u8]) -> Palette {
    let side = BLUR_SIDE as i32;
    let res = extract_advanced_palette(straight_bgra, side, side, side * 4);
    let raw = (res.is_monotone == 0).then(|| {
        let accent = if res.accent_a > 0 {
            Some([res.accent_r, res.accent_g, res.accent_b])
        } else if res.secondary_a > 0 {
            Some([res.secondary_r, res.secondary_g, res.secondary_b])
        } else {
            None
        };
        RawPalette {
            primary: [res.primary_r, res.primary_g, res.primary_b],
            accent,
        }
    });
    resolve_palette(raw, |_| [res.text_r, res.text_g, res.text_b])
}

/// Background blur radius of the subject pass: C# uses 16 at 192 px, scaled to the working size.
const SUBJECT_BG_RADIUS: i32 = 11;
/// Subject-layer blur radius: C# uses 6 at 192 px, scaled to the working size.
const SUBJECT_SUB_RADIUS: i32 = 4;
/// C# `BackgroundDarkenFactor`.
const SUBJECT_BG_DARKEN: f32 = 0.78;
/// C# `SubjectBrightenFactor`.
const SUBJECT_BRIGHTEN: f32 = 1.04;

fn blur_artwork(art: &Artwork, straight_bgra: &[u8]) -> Option<Artwork> {
    let bgra = match art.subject {
        Some(subject) => subject_blurred(straight_bgra, subject)?,
        None => plain_blurred(straight_bgra)?,
    };
    Some(Artwork {
        generation: art.generation,
        width: BLUR_SIDE,
        height: BLUR_SIDE,
        bgra,
        subject: None,
    })
}

fn plain_blurred(straight_bgra: &[u8]) -> Option<Vec<u8>> {
    let mut pixels = premultiply_bgra(straight_bgra);
    let mut scratch = vec![0_u8; pixels.len()];
    let params = FastBlurParams {
        width: BLUR_SIDE as i32,
        height: BLUR_SIDE as i32,
        radius: BLUR_RADIUS,
        passes: BLUR_PASSES,
        darken_factor: BLUR_DARKEN as f32,
    };
    fast_blur_bgra32(&mut pixels, &mut scratch, params).ok()?;
    Some(pixels)
}

/// C# `SubjectAwareBlurService`: blur and darken the background, sharpen the subject, then composite them.
fn subject_blurred(straight_bgra: &[u8], subject: SubjectBounds) -> Option<Vec<u8>> {
    let mut background = straight_bgra.to_vec();
    let mut subject_layer = vec![0_u8; background.len()];
    let mut scratch = vec![0_u8; background.len()];
    let params = SubjectBlurParams {
        width: BLUR_SIDE as i32,
        height: BLUR_SIDE as i32,
        stride: BLUR_SIDE as i32 * 4,
        center_x: subject.center_x,
        center_y: subject.center_y,
        sub_width: subject.width,
        sub_height: subject.height,
        bg_radius: SUBJECT_BG_RADIUS,
        sub_radius: SUBJECT_SUB_RADIUS,
        bg_darken: SUBJECT_BG_DARKEN,
        sub_brighten: SUBJECT_BRIGHTEN,
    };
    subject_blur_bgra32(&mut background, &mut subject_layer, &mut scratch, params).ok()?;
    Some(premultiply_bgra(&background))
}

fn premultiply_bgra(straight: &[u8]) -> Vec<u8> {
    let mut out = straight.to_vec();
    for px in out.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        px[0] = ((u16::from(px[0]) * a + 127) / 255) as u8;
        px[1] = ((u16::from(px[1]) * a + 127) / 255) as u8;
        px[2] = ((u16::from(px[2]) * a + 127) / 255) as u8;
    }
    out
}

/// A soft halo of `color` for the cover: full under the cover's rounded footprint `inner` (a fraction of the glow box), fading
/// to nothing at the box edge. Built once per track.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "Alpha is clamped to 0..=255 and the grid is a few dozen pixels, exact in f32"
)]
fn cover_glow(generation: u64, color: Color, inner: f32) -> Artwork {
    let mut bgra = Vec::with_capacity((GLOW_SIDE * GLOW_SIDE * 4) as usize);
    for y in 0..GLOW_SIDE {
        for x in 0..GLOW_SIDE {
            let u = (x as f32 + 0.5) / GLOW_SIDE as f32 * 2.0 - 1.0;
            let v = (y as f32 + 0.5) / GLOW_SIDE as f32 * 2.0 - 1.0;
            // Distance outside the cover's rounded rectangle, so the halo hugs its corners instead of squaring off.
            let (qx, qy) = (u.abs() - (inner - GLOW_CORNER), v.abs() - (inner - GLOW_CORNER));
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - GLOW_CORNER;
            let edge = (1.0 - d / (1.0 - inner)).clamp(0.0, 1.0);
            let a = (GLOW_OPACITY * edge * edge * (3.0 - 2.0 * edge) * 255.0) as u8;
            let premul = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
            bgra.extend_from_slice(&[premul(color.2), premul(color.1), premul(color.0), a]);
        }
    }
    Artwork {
        generation,
        width: GLOW_SIDE,
        height: GLOW_SIDE,
        bgra,
        subject: None,
    }
}

const fn rgb(c: Rgb) -> Color {
    Color(c[0], c[1], c[2], 255)
}

const fn rgba(c: Rgba) -> Color {
    Color(c.red, c.green, c.blue, c.alpha)
}
