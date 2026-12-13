//! The Liquid Glass skin: its choice and the look the Slint notch draws for it.
//!
//! The notch cannot sample the desktop behind it, so the skin is smoked glass: a tinted body whose opacity,
//! brightness and saturation come from the Liquid Glass settings, an edge highlight and a specular sheen. The
//! settings that need a backdrop (blur, refraction, chromatic split, distortion) have no row for that reason.

use vnotch_core::settings::model::NotchSettings;

/// Whether `NotchStyle` selects the Liquid Glass skin (`liquidglass` as the C# app writes it).
#[must_use]
pub fn is_glass_style(style: &str) -> bool {
    style.eq_ignore_ascii_case("liquidglass") || style.eq_ignore_ascii_case("liquid-glass")
}

/// An `RGBA` colour, 8 bits per channel, not premultiplied.
pub type Rgba = (u8, u8, u8, u8);

/// The body never gets more transparent than this, so the pages' text stays readable over bright windows.
pub const MIN_BODY_ALPHA: f64 = 0.25;
/// Tint of a desaturated glass body (a mid grey with the notch's slight blue).
const GREY_TINT: (u8, u8, u8) = (60, 60, 66);
/// How far `saturation` of `1` pulls the body toward its tint.
const TINT_STRENGTH: f64 = 0.30;
/// Grey level the body gains at `brightness` of `0.5`.
const MAX_LIFT: f64 = 64.0;

/// What the Slint notch draws for the glass skin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlassLook {
    /// The body fill.
    pub fill: Rgba,
    /// The outline: white, as strong as the edge highlight and the Fresnel rim ask.
    pub edge: Rgba,
    /// Outline width in tenths of a DIP (a bigger glass depth reads as a thicker bevel).
    pub edge_tenths: u32,
    /// Top of the specular sheen, which fades out below it.
    pub sheen: Rgba,
}

fn byte(v: f64) -> u8 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 first"
    )]
    let b = v.round().clamp(0.0, 255.0) as u8;
    b
}

fn mix(from: u8, to: u8, t: f64) -> f64 {
    f64::from(from) + (f64::from(to) - f64::from(from)) * t
}

/// The glass look of `cfg` over the notch `accent`, `None` while another skin is selected.
#[must_use]
pub fn look(cfg: &NotchSettings, accent: (u8, u8, u8)) -> Option<GlassLook> {
    if !is_glass_style(&cfg.notch_style) {
        return None;
    }
    let g = &cfg.liquid_glass;
    let lift = g.brightness.max(0.0) * 2.0 * MAX_LIFT;
    let level = byte(lift);
    // Positive saturation tints the body with the accent, negative with grey.
    let (tint, strength) = if g.saturation >= 0.0 {
        (accent, g.saturation * TINT_STRENGTH)
    } else {
        (GREY_TINT, -g.saturation * TINT_STRENGTH)
    };
    let fill = (
        byte(mix(level, tint.0, strength)),
        byte(mix(level, tint.1, strength)),
        byte(mix(level, tint.2, strength)),
        byte(g.opacity.clamp(MIN_BODY_ALPHA, 1.0) * 255.0),
    );
    let edge_alpha = (g.edge_highlight * 0.6 + g.fresnel * 0.25).clamp(0.0, 0.85);
    let sheen_alpha = (g.specular * 0.35).clamp(0.0, 0.5);
    Some(GlassLook {
        fill,
        edge: (255, 255, 255, byte(edge_alpha * 255.0)),
        edge_tenths: byte((1.0 + g.z_radius.clamp(0.0, 1.0) * 3.0) * 10.0).into(),
        sheen: (255, 255, 255, byte(sheen_alpha * 255.0)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCENT: (u8, u8, u8) = (107, 155, 255);

    fn glass() -> NotchSettings {
        NotchSettings {
            notch_style: "liquidglass".to_owned(),
            ..NotchSettings::default()
        }
    }

    #[test]
    fn only_the_glass_skin_has_a_look() {
        assert!(look(&NotchSettings::default(), ACCENT).is_none());
        assert!(look(&glass(), ACCENT).is_some());
        let mut s = glass();
        "liquid-glass".clone_into(&mut s.notch_style);
        assert!(look(&s, ACCENT).is_some());
    }

    #[test]
    fn opacity_sets_the_body_alpha_but_never_below_the_legibility_floor() {
        let mut s = glass();
        s.liquid_glass.opacity = 1.0;
        assert_eq!(look(&s, ACCENT).unwrap().fill.3, 255);
        s.liquid_glass.opacity = 0.5;
        assert_eq!(look(&s, ACCENT).unwrap().fill.3, 128);
        s.liquid_glass.opacity = 0.0;
        assert_eq!(look(&s, ACCENT).unwrap().fill.3, 64);
    }

    #[test]
    fn brightness_lifts_the_body_and_saturation_tints_it() {
        let mut s = glass();
        s.liquid_glass.brightness = -0.3;
        s.liquid_glass.saturation = 0.0;
        assert_eq!(look(&s, ACCENT).unwrap().fill, (0, 0, 0, 255));
        s.liquid_glass.brightness = 0.5;
        let lifted = look(&s, ACCENT).unwrap().fill;
        assert_eq!(lifted.0, 64);
        s.liquid_glass.saturation = 1.0;
        let tinted = look(&s, ACCENT).unwrap().fill;
        assert!(tinted.2 > tinted.0, "accent blue pulls the blue channel up: {tinted:?}");
        s.liquid_glass.saturation = -1.0;
        let grey = look(&s, ACCENT).unwrap().fill;
        assert!(grey.2.abs_diff(grey.0) < 5, "a desaturated body stays neutral: {grey:?}");
    }

    #[test]
    fn edge_sheen_and_bevel_follow_their_sliders() {
        let mut s = glass();
        s.liquid_glass.edge_highlight = 0.0;
        s.liquid_glass.fresnel = 0.0;
        s.liquid_glass.specular = 0.0;
        s.liquid_glass.z_radius = 0.05;
        let flat = look(&s, ACCENT).unwrap();
        assert_eq!((flat.edge.3, flat.sheen.3), (0, 0));
        s.liquid_glass.edge_highlight = 1.0;
        s.liquid_glass.specular = 1.0;
        s.liquid_glass.z_radius = 0.6;
        let bright = look(&s, ACCENT).unwrap();
        assert!(bright.edge.3 > 100 && bright.sheen.3 > 50);
        assert!(bright.edge_tenths > flat.edge_tenths);
    }
}
