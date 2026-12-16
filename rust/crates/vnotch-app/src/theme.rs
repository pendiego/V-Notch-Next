//! The Island look: design tokens shared by the notch pages, banners and the settings window.
//!
//! Reference: <https://github.com/exuupery/island> (docs/img/en/*.png). A black liquid panel with very round
//! corners, near-black rounded cards, a pill-shaped active tab, white-on-dark type with dim secondary text,
//! a periwinkle accent, and a thin wavy line along the bottom edge.

mod palettes;

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

pub use palettes::{PALETTES, Palette};

use crate::draw::Color;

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

/// The active theme's colours.
#[must_use]
pub fn palette() -> &'static Palette {
    &PALETTES[THEME.load(Ordering::Relaxed)]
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
