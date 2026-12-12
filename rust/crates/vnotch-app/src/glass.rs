//! The Liquid Glass skin choice.

/// Whether `NotchStyle` selects the Liquid Glass skin (`liquidglass` as the C# app writes it).
#[must_use]
pub fn is_glass_style(style: &str) -> bool {
    style.eq_ignore_ascii_case("liquidglass") || style.eq_ignore_ascii_case("liquid-glass")
}
