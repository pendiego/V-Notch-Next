//! The Liquid Glass skin: its choice and the look the Slint notch draws for it.
//!
//! The body shows the desktop under the notch, blurred and bent at the rim (`glass_backdrop`), under the C#
//! `GlassTintOverlay` gradient, an edge highlight and a specular sheen. Until the first captured frame arrives,
//! or when every capture source fails, the body is smoked glass: a tinted fill whose opacity, brightness and
//! saturation come from the Liquid Glass settings.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use vnotch_core::glass::rim::{GRAIN_TILE, RimSpec, grain_tile, render_rim};
use vnotch_core::settings::model::NotchSettings;

use crate::slint_ui::generated::NotchBridge;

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
    /// Opacity of the captured backdrop (`Opacity`, C# `GlassBackdropHost.Opacity`), 0 to 255.
    pub backdrop: u8,
    /// Opacity of the tint gradient over the backdrop (C# `GlassTintOverlay.Opacity`), 0 to 255.
    pub tint: u8,
    /// Opacity of the grain overlay (C# `Noise * 1.5`), 0 to 255.
    pub grain: u8,
    /// `TouchLight`, 0 to 2 as 0 to 255.
    pub touch: u8,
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
    // A live backdrop replaces the smoked fill.
    let fill_alpha = if crate::glass_backdrop::is_live() {
        0
    } else {
        byte(g.opacity.clamp(MIN_BODY_ALPHA, 1.0) * 255.0)
    };
    let fill = (
        byte(mix(level, tint.0, strength)),
        byte(mix(level, tint.1, strength)),
        byte(mix(level, tint.2, strength)),
        fill_alpha,
    );
    // C# `ApplyLiquidGlassSettings`: the clear variant keeps a faint tint, the others thicken it with the frost.
    let tint_opacity = if g.variant == 1 {
        0.16
    } else {
        (0.42 + g.blur_amount * 0.42 - g.brightness * 0.85).clamp(0.14, 0.96)
    };
    let edge_alpha = (g.edge_highlight * 0.6 + g.fresnel * 0.25).clamp(0.0, 0.85);
    let sheen_alpha = (g.specular * 0.35).clamp(0.0, 0.5);
    Some(GlassLook {
        fill,
        edge: (255, 255, 255, byte(edge_alpha * 255.0)),
        edge_tenths: byte((1.0 + g.z_radius.clamp(0.0, 1.0) * 3.0) * 10.0).into(),
        sheen: (255, 255, 255, byte(sheen_alpha * 255.0)),
        backdrop: byte(g.opacity.clamp(0.0, 1.0) * 255.0),
        tint: byte(tint_opacity * 255.0),
        grain: byte((g.noise * 1.5).clamp(0.0, 1.0) * 255.0),
        touch: byte(g.touch_light.clamp(0.0, 2.0) * 127.5),
    })
}

/// The rim stack of `cfg` for a body of `w` x `h` physical pixels with corner `radius` DIPs, `None` off the glass skin.
#[must_use]
pub fn rim_spec(cfg: &NotchSettings, w: u32, h: u32, radius: f64, scale: f64) -> Option<RimSpec> {
    let g = &cfg.liquid_glass;
    is_glass_style(&cfg.notch_style).then_some(RimSpec {
        w,
        h,
        top_radius: radius * scale,
        bottom_radius: radius * scale,
        scale,
        edge: g.edge_highlight,
        specular: g.specular,
        fresnel: g.fresnel,
        chroma: g.chromatic_aberration,
    })
}

/// The rim image last pushed to the notch, so a tick with the same body costs one comparison.
#[derive(Default)]
pub struct RimCache(Option<RimSpec>);

impl RimCache {
    /// Renders and shows the rim of `spec` when it differs from the one shown; `None` switches it off.
    /// While the shell `resting` is false a rim already shown stays (the view stretches it to the animated body);
    /// the next resting tick renders it at the final size.
    pub fn sync(&mut self, bridge: &NotchBridge<'_>, spec: Option<RimSpec>, resting: bool) {
        if self.0 == spec || (!resting && self.0.is_some() && spec.is_some()) {
            return;
        }
        self.0 = spec;
        let Some(spec) = spec else {
            bridge.set_glass_rim_on(false);
            return;
        };
        let px = render_rim(&spec);
        let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&px, spec.w, spec.h);
        bridge.set_glass_rim(Image::from_rgba8(buf));
        bridge.set_glass_rim_on(spec.w > 0 && spec.h > 0);
    }
}

/// The grain tile as a Slint image (C# `GlassGrainBrush`).
#[must_use]
pub fn grain_image() -> Image {
    let n = u32::try_from(GRAIN_TILE).unwrap_or(256);
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&grain_tile(), n, n))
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
    fn frost_thickens_the_tint_and_brightness_thins_it() {
        let mut s = glass();
        s.liquid_glass.blur_amount = 0.0;
        s.liquid_glass.brightness = 0.0;
        let clear = look(&s, ACCENT).unwrap().tint;
        assert_eq!(clear, byte(0.42 * 255.0));
        s.liquid_glass.blur_amount = 1.0;
        let frosted = look(&s, ACCENT).unwrap().tint;
        assert!(frosted > clear);
        s.liquid_glass.brightness = 0.5;
        assert!(look(&s, ACCENT).unwrap().tint < frosted);
        s.liquid_glass.variant = 1;
        assert_eq!(look(&s, ACCENT).unwrap().tint, byte(0.16 * 255.0));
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
