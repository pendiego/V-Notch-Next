//! Liquid Glass presets and the preset/custom-slot rules of C# `SettingsWindow.GlassSettings.cs`.

use vnotch_core::settings::model::{LiquidGlassConfig, NotchSettings};

/// The `LiquidGlassPreset` value of hand-tuned values.
pub const CUSTOM: &str = "custom";

/// Preset dropdown entries in C# order: `(LiquidGlassPreset value, label key)`.
pub const PRESETS: &[(&str, &str)] = &[
    (CUSTOM, "settings.glass.preset.custom"),
    ("frosted", "settings.glass.preset.frosted"),
    ("dark", "settings.glass.preset.dark"),
    ("ultrathin", "settings.glass.preset.ultrathin"),
    ("thin", "settings.glass.preset.thin"),
    ("regular", "settings.glass.preset.regular"),
    ("thick", "settings.glass.preset.thick"),
    ("ultrathick", "settings.glass.preset.ultrathick"),
    ("clear", "settings.glass.preset.clear"),
];

/// Optical and shading values of one built-in preset (C# `*GlassPreset()` initializers).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    blur: f64,
    refraction: f64,
    edge_bend: f64,
    chrom: f64,
    edge_highlight: f64,
    touch_light: f64,
    specular: f64,
    fresnel: f64,
    distortion: f64,
    noise: f64,
    z_radius: f64,
    opacity: f64,
    saturation: f64,
    brightness: f64,
    shadow_opacity: f64,
    shadow_spread: i32,
    bevel_mode: i32,
    variant: i32,
    curve: [f64; 6],
    glow: Option<[f64; 4]>,
}

/// `curve` = `[PowerFactor, RefractionA, RefractionB, RefractionC, RefractionD, FPower]`;
/// `glow` = `[GlowWeight, GlowBias, GlowEdge0, GlowEdge1]` (C# presets without glow keep the defaults).
const FROSTED: Look = Look {
    blur: 0.20,
    refraction: 0.50,
    edge_bend: 1.15,
    chrom: 0.08,
    edge_highlight: 0.42,
    touch_light: 0.95,
    specular: 0.22,
    fresnel: 0.58,
    distortion: 0.08,
    noise: 0.16,
    z_radius: 0.38,
    opacity: 1.0,
    saturation: -0.10,
    brightness: 0.06,
    shadow_opacity: 0.52,
    shadow_spread: 18,
    bevel_mode: 0,
    variant: 0,
    curve: [3.0, 0.55, 2.0, 4.6, 5.0, 1.0],
    glow: Some([0.60, 0.15, 0.08, -0.40]),
};

const DARK: Look = Look {
    blur: 0.25,
    refraction: 1.05,
    edge_bend: 1.65,
    chrom: 0.26,
    edge_highlight: 0.22,
    touch_light: 0.90,
    specular: 0.48,
    fresnel: 0.32,
    distortion: 0.10,
    noise: 0.06,
    z_radius: 0.44,
    opacity: 1.0,
    saturation: -0.28,
    brightness: -0.22,
    shadow_opacity: 0.85,
    shadow_spread: 30,
    bevel_mode: 1,
    variant: 0,
    curve: [3.0, 0.45, 2.7, 4.2, 4.8, 1.2],
    glow: Some([0.55, 0.10, 0.10, -0.35]),
};

const REGULAR: Look = Look {
    blur: 0.20,
    refraction: 0.80,
    edge_bend: 1.48,
    chrom: 0.18,
    edge_highlight: 0.34,
    touch_light: 0.95,
    specular: 0.45,
    fresnel: 0.38,
    distortion: 0.05,
    noise: 0.05,
    z_radius: 0.28,
    opacity: 1.0,
    saturation: 0.08,
    brightness: -0.02,
    shadow_opacity: 0.65,
    shadow_spread: 20,
    bevel_mode: 0,
    variant: 0,
    curve: [3.0, 0.60, 2.4, 5.0, 6.2, 1.1],
    glow: Some([0.692, 0.12, 0.05, -0.474]),
};

const CLEAR: Look = Look {
    blur: 0.05,
    refraction: 0.88,
    edge_bend: 1.45,
    chrom: 0.12,
    edge_highlight: 0.46,
    touch_light: 1.10,
    specular: 0.68,
    fresnel: 0.26,
    distortion: 0.01,
    noise: 0.0,
    z_radius: 0.16,
    opacity: 1.0,
    saturation: 0.16,
    brightness: 0.05,
    shadow_opacity: 0.22,
    shadow_spread: 10,
    bevel_mode: 0,
    variant: 1,
    curve: [3.0, 0.65, 2.6, 5.2, 7.2, 1.0],
    glow: None,
};

const ULTRA_THIN: Look = Look {
    blur: 0.10,
    refraction: 0.32,
    edge_bend: 1.05,
    chrom: 0.04,
    edge_highlight: 0.30,
    touch_light: 0.85,
    specular: 0.38,
    fresnel: 0.18,
    distortion: 0.015,
    noise: 0.02,
    z_radius: 0.10,
    opacity: 0.96,
    saturation: 0.04,
    brightness: 0.02,
    shadow_opacity: 0.30,
    shadow_spread: 10,
    bevel_mode: 0,
    variant: 0,
    curve: [3.0, 0.80, 1.8, 5.6, 9.2, 1.0],
    glow: None,
};

const THIN: Look = Look {
    blur: 0.20,
    refraction: 0.55,
    edge_bend: 1.28,
    chrom: 0.10,
    edge_highlight: 0.28,
    touch_light: 0.90,
    specular: 0.36,
    fresnel: 0.28,
    distortion: 0.03,
    noise: 0.04,
    z_radius: 0.18,
    opacity: 1.0,
    saturation: -0.02,
    brightness: 0.0,
    shadow_opacity: 0.50,
    shadow_spread: 15,
    bevel_mode: 0,
    variant: 0,
    curve: [3.0, 0.70, 2.1, 5.2, 7.6, 1.0],
    glow: None,
};

const THICK: Look = Look {
    blur: 0.35,
    refraction: 1.15,
    edge_bend: 1.95,
    chrom: 0.38,
    edge_highlight: 0.42,
    touch_light: 1.05,
    specular: 0.56,
    fresnel: 0.60,
    distortion: 0.15,
    noise: 0.09,
    z_radius: 0.48,
    opacity: 1.0,
    saturation: -0.14,
    brightness: -0.10,
    shadow_opacity: 0.78,
    shadow_spread: 26,
    bevel_mode: 1,
    variant: 0,
    curve: [2.6, 0.40, 2.9, 4.0, 4.2, 1.35],
    glow: None,
};

const ULTRA_THICK: Look = Look {
    blur: 0.50,
    refraction: 1.40,
    edge_bend: 2.40,
    chrom: 0.55,
    edge_highlight: 0.52,
    touch_light: 1.20,
    specular: 0.72,
    fresnel: 0.78,
    distortion: 0.26,
    noise: 0.14,
    z_radius: 0.60,
    opacity: 1.0,
    saturation: -0.22,
    brightness: -0.16,
    shadow_opacity: 0.90,
    shadow_spread: 34,
    bevel_mode: 1,
    variant: 0,
    curve: [2.4, 0.30, 3.3, 3.6, 3.5, 1.65],
    glow: None,
};

fn look(preset: &str) -> Option<Look> {
    Some(match preset {
        "frosted" => FROSTED,
        "dark" => DARK,
        "regular" => REGULAR,
        "ultrathin" => ULTRA_THIN,
        "thin" => THIN,
        "thick" => THICK,
        "ultrathick" => ULTRA_THICK,
        "clear" => CLEAR,
        _ => return None,
    })
}

/// A fresh `LiquidGlassConfig` (C# `new()` defaults) carrying `look`.
fn config_of(look: &Look) -> LiquidGlassConfig {
    let mut config = LiquidGlassConfig {
        blur_amount: look.blur,
        refraction: look.refraction,
        edge_bend: look.edge_bend,
        chromatic_aberration: look.chrom,
        edge_highlight: look.edge_highlight,
        touch_light: look.touch_light,
        specular: look.specular,
        fresnel: look.fresnel,
        distortion: look.distortion,
        noise: look.noise,
        z_radius: look.z_radius,
        opacity: look.opacity,
        saturation: look.saturation,
        brightness: look.brightness,
        shadow_opacity: look.shadow_opacity,
        shadow_spread: look.shadow_spread,
        bevel_mode: look.bevel_mode,
        variant: look.variant,
        ..LiquidGlassConfig::default()
    };
    apply_curve(&mut config, look);
    config
}

/// Sets the refraction curve and, when the look names one, the glow of `config`.
fn apply_curve(config: &mut LiquidGlassConfig, look: &Look) {
    let [power, a, b, c, d, f_power] = look.curve;
    config.power_factor = power;
    config.refraction_a = a;
    config.refraction_b = b;
    config.refraction_c = c;
    config.refraction_d = d;
    config.f_power = f_power;
    if let Some([weight, bias, edge0, edge1]) = look.glow {
        config.glow_weight = weight;
        config.glow_bias = bias;
        config.glow_edge0 = edge0;
        config.glow_edge1 = edge1;
    }
}

/// The selected preset value (`custom` when blank or unknown).
#[must_use]
pub fn selected(s: &NotchSettings) -> String {
    let preset = s.liquid_glass_preset.trim();
    if PRESETS.iter().any(|(id, _)| *id == preset) {
        preset.to_owned()
    } else {
        CUSTOM.to_owned()
    }
}

/// Selects `preset` as C# `GlassPresetCombo_SelectionChanged`: a built-in preset (or the custom slot)
/// replaces the glass values while the target FPS, GPU modes and capture hiding are kept.
pub fn select(s: &mut NotchSettings, preset: &str) {
    // A built-in preset overwrites the live values: keep them first, so "Custom" can bring them back.
    ensure_custom(s);
    let next = match look(preset) {
        Some(l) => Some(config_of(&l)),
        None => s.liquid_glass_custom.clone(),
    };
    if let Some(mut next) = next {
        let current = &s.liquid_glass;
        next.target_fps = current.target_fps;
        next.use_gpu_refraction = current.use_gpu_refraction;
        next.use_ultimate_gpu = current.use_ultimate_gpu;
        next.hide_from_screen_capture = current.hide_from_screen_capture;
        s.liquid_glass = next;
    }
    s.liquid_glass_preset = if look(preset).is_some() {
        preset.to_owned()
    } else {
        CUSTOM.to_owned()
    };
}

/// After a glass slider moved (C# `GlassConfigSlider_Changed`): the values become the custom slot and
/// the preset switches to Custom.
pub fn tuned(s: &mut NotchSettings) {
    s.liquid_glass_custom = Some(s.liquid_glass.clone());
    CUSTOM.clone_into(&mut s.liquid_glass_preset);
}

/// Ensures the custom slot exists (C# `LoadLiquidGlassUi`: `LiquidGlassCustom ??= LiquidGlass`).
pub fn ensure_custom(s: &mut NotchSettings) {
    if s.liquid_glass_custom.is_none() {
        s.liquid_glass_custom = Some(s.liquid_glass.clone());
    }
}

/// Whether the Liquid Glass skin is selected.
#[must_use]
pub fn is_glass(s: &NotchSettings) -> bool {
    crate::glass::is_glass_style(&s.notch_style)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_preset_keeps_fps_and_gpu_modes() {
        let mut s = NotchSettings::default();
        s.liquid_glass.target_fps = 90;
        s.liquid_glass.use_gpu_refraction = false;
        s.liquid_glass.use_ultimate_gpu = true;
        select(&mut s, "clear");
        assert_eq!(s.liquid_glass_preset, "clear");
        assert_eq!(s.liquid_glass.variant, 1);
        assert_eq!(s.liquid_glass.target_fps, 90);
        assert!(!s.liquid_glass.use_gpu_refraction);
        assert!(s.liquid_glass.use_ultimate_gpu);
        assert!((s.liquid_glass.specular - 0.68).abs() < 1e-9);
    }

    #[test]
    fn custom_restores_the_tuned_slot() {
        let mut s = NotchSettings::default();
        s.liquid_glass.blur_amount = 0.77;
        tuned(&mut s);
        select(&mut s, "thick");
        assert!((s.liquid_glass.blur_amount - 0.35).abs() < 1e-9);
        select(&mut s, CUSTOM);
        assert_eq!(s.liquid_glass_preset, CUSTOM);
        assert!((s.liquid_glass.blur_amount - 0.77).abs() < 1e-9);
    }

    #[test]
    fn custom_slot_survives_the_first_preset_pick_of_a_legacy_file() {
        // A file with the glass skin and tuned values but no custom slot (never opened in the C# window).
        let mut s = NotchSettings::default();
        s.liquid_glass.blur_amount = 0.77;
        assert!(s.liquid_glass_custom.is_none());
        select(&mut s, "thick");
        select(&mut s, CUSTOM);
        assert!((s.liquid_glass.blur_amount - 0.77).abs() < 1e-9);
    }

    #[test]
    fn unknown_preset_reads_as_custom() {
        let mut s = NotchSettings {
            liquid_glass_preset: "bogus".to_owned(),
            ..NotchSettings::default()
        };
        assert_eq!(selected(&s), CUSTOM);
        s.liquid_glass_preset = "frosted".to_owned();
        assert_eq!(selected(&s), "frosted");
    }

    #[test]
    fn presets_without_glow_keep_default_glow() {
        let c = config_of(&THIN);
        let d = LiquidGlassConfig::default();
        assert!((c.glow_weight - d.glow_weight).abs() < 1e-12);
        assert!((config_of(&FROSTED).glow_bias - 0.15).abs() < 1e-12);
    }
}
