//! Liquid Glass notch skin: desktop duplication, a refraction lens and its composition.

pub mod capture;
pub mod look;
pub mod pass;

pub use look::{GlassLook, NotchGeom};
pub use pass::{GlassPass, Source, draw_layer};

/// Whether `NotchStyle` selects the Liquid Glass skin (`liquidglass` as the C# app writes it).
#[must_use]
pub fn is_glass_style(style: &str) -> bool {
    style.eq_ignore_ascii_case("liquidglass") || style.eq_ignore_ascii_case("liquid-glass")
}
