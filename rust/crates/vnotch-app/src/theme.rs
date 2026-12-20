//! The Island look: design tokens shared by the notch pages, banners and the settings window.
//!
//! Reference: <https://github.com/exuupery/island> (docs/img/en/*.png). A black liquid panel with very round
//! corners, near-black rounded cards, a pill-shaped active tab, white-on-dark type with dim secondary text,
//! a periwinkle accent, and a thin wavy line along the bottom edge.

mod palettes;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

pub use palettes::{PALETTES, Palette};

use crate::draw::Color;
use vnotch_core::settings::look::{CardStyle, Roundness, TextSize};

/// Index into [`PALETTES`] of the active theme.
static THEME: AtomicUsize = AtomicUsize::new(0);

/// Index into [`PALETTES`] of the theme `id`; an unknown id is Midnight's.
fn index_of(id: &str) -> usize {
    PALETTES.iter().position(|p| p.id.eq_ignore_ascii_case(id)).unwrap_or(0)
}

/// The colours of the theme `id`; an unknown id is Midnight.
#[must_use]
pub fn by_id(id: &str) -> &'static Palette {
    &PALETTES[index_of(id)]
}

/// Activates the theme `id`; an unknown id falls back to Midnight.
pub fn set_theme(id: &str) {
    THEME.store(index_of(id), Ordering::Relaxed);
}

#[must_use]
pub fn palette() -> &'static Palette {
    &PALETTES[THEME.load(Ordering::Relaxed)]
}

/// The settings window's light look (the notch itself never uses it).
pub const LIGHT: Palette = Palette {
    id: "light",
    name: "Light",
    s1: Color(0xff, 0xff, 0xff, 255),
    s2: Color(0xf3, 0xf4, 0xf6, 255),
    s3: Color(0xe5, 0xe7, 0xeb, 255),
    hair: Color(0, 0, 0, 0x1a),
    hair_strong: Color(0, 0, 0, 0x2e),
    ink: Color(0x11, 0x18, 0x27, 255),
    ink2: Color(0x4b, 0x55, 0x63, 255),
    ink3: Color(0x9c, 0xa3, 0xaf, 255),
    track: Color(0xd1, 0xd5, 0xdb, 255),
    accent: Color(0x4f, 0x46, 0xe5, 255),
    on_accent: Color(0xff, 0xff, 0xff, 255),
    ok: Color(0x05, 0x96, 0x69, 255),
    warn: Color(0xb4, 0x53, 0x09, 255),
    danger: Color(0xdc, 0x26, 0x26, 255),
    win_bg: Color(0xff, 0xff, 0xff, 255),
    win_sidebar: Color(0xf7, 0xf8, 0xfa, 255),
};

/// Highest relative luminance an accent may have on the light window before text and borders lose contrast.
// White text on the accent needs a 4.5:1 contrast: (1.0 + 0.05) / 4.5 - 0.05.
const LIGHT_ACCENT_MAX_LUMINANCE: f32 = 0.18;

fn luminance(c: Color) -> f32 {
    let lin = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
}

/// `accent` darkened (hue kept) until it reads on white; accents that already do are returned as they are.
#[must_use]
pub fn accent_on_light(accent: Color) -> Color {
    let mut c = accent;
    while luminance(c) > LIGHT_ACCENT_MAX_LUMINANCE {
        let dim = |v: u8| (f32::from(v) * 0.92) as u8;
        c = Color(dim(c.0), dim(c.1), dim(c.2), c.3);
    }
    c
}

/// Primary text and icons.
#[must_use]
pub fn ink() -> Color {
    palette().ink
}
/// Secondary text (artist, subtitle, meta).
#[must_use]
pub fn ink_dim() -> Color {
    palette().ink2
}
/// Tertiary text and inactive icons.
#[must_use]
pub fn ink_faint() -> Color {
    palette().ink3
}
/// Raised surface (fields, chips) on a card.
#[must_use]
pub fn surface_2() -> Color {
    palette().s2
}
/// Hovered or selected surface.
#[must_use]
pub fn surface_3() -> Color {
    palette().s3
}
/// Track of bars and rings, and the thin line inside the folded pill's bottom edge while nothing tints it.
#[must_use]
pub fn track() -> Color {
    palette().track
}
/// Success and charging.
#[must_use]
pub fn ok() -> Color {
    palette().ok
}
/// Warning, attention and the Pocket highlights.
#[must_use]
pub fn warn() -> Color {
    palette().warn
}
/// Destructive actions.
#[must_use]
pub fn danger() -> Color {
    palette().danger
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub text_scale: f32,
    pub radius_scale: f32,
    pub card_outline: bool,
}

impl Look {
    pub const DEFAULT: Self = Self {
        text_scale: 1.0,
        radius_scale: 1.0,
        card_outline: false,
    };

    #[must_use]
    pub fn from_settings(settings: &vnotch_core::settings::model::NotchSettings) -> Self {
        Self {
            text_scale: TextSize::parse(&settings.notch_text_size).scale(),
            radius_scale: Roundness::parse(&settings.notch_roundness).scale(),
            card_outline: CardStyle::parse(&settings.notch_card_style).outlined(),
        }
    }
}

static TEXT_SCALE: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static RADIUS_SCALE: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static CARD_OUTLINE: AtomicBool = AtomicBool::new(false);

pub fn set_look(look: Look) {
    TEXT_SCALE.store(look.text_scale.to_bits(), Ordering::Relaxed);
    RADIUS_SCALE.store(look.radius_scale.to_bits(), Ordering::Relaxed);
    CARD_OUTLINE.store(look.card_outline, Ordering::Relaxed);
}

#[must_use]
pub fn look() -> Look {
    Look {
        text_scale: f32::from_bits(TEXT_SCALE.load(Ordering::Relaxed)),
        radius_scale: f32::from_bits(RADIUS_SCALE.load(Ordering::Relaxed)),
        card_outline: CARD_OUTLINE.load(Ordering::Relaxed),
    }
}

/// The user's accent swatch packed as `0xRRGGBB`; `NO_SWATCH` while the theme's own accent applies.
static ACCENT_SWATCH: AtomicU32 = AtomicU32::new(NO_SWATCH);
const NO_SWATCH: u32 = u32::MAX;

/// The accent now in effect: the chosen swatch, or the active theme's accent.
#[must_use]
pub fn accent() -> Color {
    match ACCENT_SWATCH.load(Ordering::Relaxed) {
        NO_SWATCH => palette().accent,
        rgb => Color((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255),
    }
}

/// Makes `rgb` the accent of every notch page, or restores the theme's accent with `None`.
pub fn set_accent(rgb: Option<(u8, u8, u8)>) {
    let packed = rgb.map_or(NO_SWATCH, |(r, g, b)| {
        u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
    });
    ACCENT_SWATCH.store(packed, Ordering::Relaxed);
}

/// The default tint of the wavy edge when nothing supplies one.
pub const WAVE: Color = Color(0xB0, 0x4A, 0x6A, 255);
/// Stroke width of the pill's bottom line in DIPs.
pub const PILL_LINE_STROKE: f32 = 2.0;

#[cfg(test)]
mod look_tests {
    use super::*;
    use vnotch_core::settings::model::NotchSettings;

    #[test]
    fn settings_map_to_look_scales_and_card_style() {
        let defaults = Look::from_settings(&NotchSettings::default());
        assert_eq!(defaults, Look::DEFAULT);

        let look = Look::from_settings(&NotchSettings {
            notch_roundness: "round".to_owned(),
            notch_text_size: "large".to_owned(),
            notch_card_style: "outlined".to_owned(),
            ..NotchSettings::default()
        });
        assert!((look.text_scale - 1.12).abs() < f32::EPSILON);
        assert!((look.radius_scale - 1.5).abs() < f32::EPSILON);
        assert!(look.card_outline);

        let look = Look::from_settings(&NotchSettings {
            notch_roundness: "square".to_owned(),
            notch_text_size: "small".to_owned(),
            notch_card_style: "filled".to_owned(),
            ..NotchSettings::default()
        });
        assert!((look.text_scale - 0.92).abs() < f32::EPSILON);
        assert!((look.radius_scale - 0.4).abs() < f32::EPSILON);
        assert!(!look.card_outline);
    }
}

#[cfg(test)]
mod light_tests {
    use super::*;

    #[test]
    fn pale_accents_darken_and_dark_ones_stay() {
        let yellow = accent_on_light(Color(0xff, 0xea, 0x00, 255));
        assert!(luminance(yellow) <= LIGHT_ACCENT_MAX_LUMINANCE);
        assert!(yellow.0 > yellow.2, "hue is kept");
        let indigo = Color(0x4f, 0x46, 0xe5, 255);
        assert_eq!(accent_on_light(indigo).0, indigo.0);
    }
}
