//! Ambient blurred album-art backdrop and adaptive palette colours for the Media page
//! (`MainWindow.MediaBackground.cs`).

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Matrix3x2, Result, Vector2};
use std::mem::ManuallyDrop;

use vnotch_core::imaging::SubjectBounds;
use vnotch_core::imaging::blur::{
    FastBlurParams, SubjectBlurParams, fast_blur_bgra32, subject_blur_bgra32,
};
use vnotch_core::imaging::palette::{
    compute_brightness_dim, extract_advanced_palette, get_adaptive_blur_opacity,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    ID2D1RadialGradientBrush, ID2D1RenderTarget,
};
#[cfg(windows)]
use windows::core::{Interface, Result};
#[cfg(windows)]
use windows_numerics::{Matrix3x2, Vector2};

use super::art::{ArtCache, ArtShape};
use super::media_page::GLOW_INNER;
use super::shell::NotchSpace;
use crate::draw::Color;
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::media_art::Artwork;
use crate::media_tint::{
    self, BLUR_DARKEN, PRIMARY_MASK, Palette, RadialMask, RawPalette, Rect, Rgb, Rgba,
    SECONDARY_MASK, artist_tint, darkness_boost, lift_dark, luminance, progress_dark,
    resample_bgra, resolve_palette, title_tint,
};
use crate::theme;

const BLUR_SIDE: u32 = 128;
const BLUR_RADIUS: i32 = 8;
const BLUR_PASSES: i32 = 2;
const SECONDARY: Color = Color(255, 255, 255, 0xB3);
/// Side of the cover glow bitmap, stretched over the glow box.
const GLOW_SIDE: u32 = 48;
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
    cache: ArtCache,
    colors: MediaColors,
    backdrop_opacity: f32,
    dim_opacity: f32,
    glow: Option<Artwork>,
    glow_cache: ArtCache,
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

    #[cfg(windows)]
    /// The cover's soft halo, filling `bounds` (pixels) behind the cover.
    pub(crate) fn draw_glow(&self, cx: &DrawCx<'_>, bounds: (f32, f32, f32, f32)) -> Result<()> {
        let Some(glow) = self.glow.as_ref() else {
            return Ok(());
        };
        let rect = D2D_RECT_F {
            left: bounds.0,
            top: bounds.1,
            right: bounds.0 + bounds.2,
            bottom: bounds.1 + bounds.3,
        };
        let shape = ArtShape {
            rect,
            radius: 0.0,
            opacity: 1.0,
        };
        self.glow_cache.fill(cx, shape, glow)
    }

    #[cfg(windows)]
    /// Draws the two radial-masked blurred layers and brightness dim overlay behind the Media page.
    pub(crate) fn draw(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        size_dip: (f32, f32),
    ) -> Result<()> {
        let Some(blurred) = self.blurred.as_ref() else {
            return Ok(());
        };
        if self.backdrop_opacity <= 0.001 {
            return Ok(());
        }
        let fp = media_tint::footprint(f64::from(size_dip.0), f64::from(size_dip.1));
        draw_layer(
            cx,
            &self.cache,
            blurred,
            (
                space_rect(space, fp.primary),
                PRIMARY_MASK,
                self.backdrop_opacity,
            ),
        )?;
        draw_layer(
            cx,
            &self.cache,
            blurred,
            (
                space_rect(space, fp.secondary),
                SECONDARY_MASK,
                self.backdrop_opacity * 0.85,
            ),
        )?;
        if self.dim_opacity > 0.001 {
            let alpha = (self.dim_opacity * 255.0).clamp(0.0, 255.0) as u8;
            cx.rounded_rect(space.rect((0.0, 0.0), size_dip), 0.0, Color(0, 0, 0, alpha))?;
        }
        Ok(())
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

#[cfg(windows)]
fn draw_layer(
    cx: &DrawCx<'_>,
    cache: &ArtCache,
    blurred: &Artwork,
    (bounds, mask, opacity): (D2D_RECT_F, RadialMask, f32),
) -> Result<()> {
    let brush = radial_mask_brush(cx, bounds, mask)?;
    let mut params = D2D1_LAYER_PARAMETERS1 {
        contentBounds: bounds,
        geometricMask: ManuallyDrop::new(None),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2::identity(),
        opacity,
        opacityBrush: ManuallyDrop::new(Some(brush.cast()?)),
        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
    };
    let shape = ArtShape {
        rect: bounds,
        radius: 0.0,
        opacity: 1.0,
    };
    // SAFETY: layer push/pop pair on the live context within BeginDraw/EndDraw; `params` outlives push.
    unsafe {
        cx.dc.PushLayer(&raw const params, None);
        let result = cache.fill(cx, shape, blurred);
        cx.dc.PopLayer();
        ManuallyDrop::drop(&mut params.opacityBrush);
        result
    }
}

#[cfg(windows)]
fn radial_mask_brush(
    cx: &DrawCx<'_>,
    bounds: D2D_RECT_F,
    mask: RadialMask,
) -> Result<ID2D1RadialGradientBrush> {
    let stops = mask.stops.map(|(position, a)| D2D1_GRADIENT_STOP {
        position: position as f32,
        color: D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: f32::from(a) / 255.0,
        },
    });
    let width = bounds.right - bounds.left;
    let height = bounds.bottom - bounds.top;
    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
        center: Vector2 {
            X: bounds.left + mask.center.0 as f32 * width,
            Y: bounds.top + mask.center.1 as f32 * height,
        },
        gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 },
        radiusX: mask.radius.0 as f32 * width,
        radiusY: mask.radius.1 as f32 * height,
    };
    let target: &ID2D1RenderTarget = cx.dc;
    // SAFETY: plain COM calls on the live render target; `stops` and `props` outlive the calls.
    unsafe {
        let collection =
            target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        target.CreateRadialGradientBrush(&raw const props, None, &collection)
    }
}

fn space_rect(space: &NotchSpace, rect: Rect) -> D2D_RECT_F {
    let (left, top, width, height) = space.rect(
        (rect.x as f32, rect.y as f32),
        (rect.width as f32, rect.height as f32),
    );
    D2D_RECT_F {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// A soft halo of `color` for the cover: opaque under the cover's footprint `inner` (a fraction of the glow box), fading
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
            let edge = ((1.0 - u.abs().max(v.abs())) / (1.0 - inner)).clamp(0.0, 1.0);
            let a = (GLOW_OPACITY * edge * edge * 255.0) as u8;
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
