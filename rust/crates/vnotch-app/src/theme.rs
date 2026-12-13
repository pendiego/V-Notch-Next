//! The Island look: design tokens shared by the notch pages, banners and the settings window.
//!
//! Reference: <https://github.com/exuupery/island> (docs/img/en/*.png). A black liquid panel with very round
//! corners, near-black rounded cards, a pill-shaped active tab, white-on-dark type with dim secondary text,
//! a periwinkle accent, and a thin wavy line along the bottom edge.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::draw::Color;

/// Primary text and icons.
pub const INK: Color = Color(0xF4, 0xF5, 0xF8, 255);
/// Secondary text (artist, subtitle, meta).
pub const INK_DIM: Color = Color(255, 255, 255, 0xA6);
/// Tertiary text and inactive icons.
pub const INK_FAINT: Color = Color(255, 255, 255, 0x5C);
/// The accent: toggles, progress without a cover tint, focus.
pub const ACCENT_DEFAULT: Color = Color(0x6B, 0x9B, 0xFF, 255);

/// The user's accent swatch packed as `0xRRGGBB`; `NO_SWATCH` while the default accent applies.
static ACCENT_SWATCH: AtomicU32 = AtomicU32::new(NO_SWATCH);
const NO_SWATCH: u32 = u32::MAX;

/// The accent now in effect: the chosen swatch, or [`ACCENT_DEFAULT`].
#[must_use]
pub fn accent() -> Color {
    match ACCENT_SWATCH.load(Ordering::Relaxed) {
        NO_SWATCH => ACCENT_DEFAULT,
        rgb => Color((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255),
    }
}

/// Makes `rgb` the accent of every notch page, or restores the default with `None`.
pub fn set_accent(rgb: Option<(u8, u8, u8)>) {
    let packed = rgb.map_or(NO_SWATCH, |(r, g, b)| {
        u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
    });
    ACCENT_SWATCH.store(packed, Ordering::Relaxed);
}
/// Pocket style: section headers, "Clear", highlights (gold).
pub const GOLD: Color = Color(0xFF, 0xB2, 0x24, 255);
/// The default tint of the wavy edge when nothing supplies one.
pub const WAVE: Color = Color(0xB0, 0x4A, 0x6A, 255);
/// Destructive actions.
pub const DANGER: Color = Color(0xFF, 0x5F, 0x57, 255);

/// The thin line inside the folded pill's bottom edge while nothing tints it: the track.
pub const PILL_LINE: Color = Color(255, 255, 255, 0x1F);
/// Stroke width of that line in DIPs.
pub const PILL_LINE_STROKE: f32 = 2.0;

/// Raised surface (fields, chips) on a card.
pub const SURFACE_2: Color = Color(0x1C, 0x1E, 0x26, 255);
/// Hovered or selected surface.
pub const SURFACE_3: Color = Color(0x27, 0x2A, 0x35, 255);
/// Track of bars and rings.
pub const TRACK: Color = Color(255, 255, 255, 0x1F);
/// Success and charging.
pub const OK: Color = Color(0x34, 0xD3, 0x99, 255);
/// Warning and attention.
pub const WARN: Color = Color(0xFF, 0xB2, 0x24, 255);
