//! The Liquid Glass look: the settings' `LiquidGlassConfig` mapped to the constants of `glass.hlsl`.
//!
//! The derivations are the ones `LiquidGlassController.CreateGpuGeometry` and `MainWindow.ApplyLiquidGlassConfig`
//! apply before they hand values to the native shader, so the same settings produce the same lens.

use vnotch_core::glass::policy::{compute_capture_interval_ms, compute_rim_width};
use vnotch_core::settings::model::LiquidGlassConfig;

/// Constants of `cbuffer GlassParams : register(b0)`, in declaration order (48 floats).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GlassCb {
    /// Backdrop texture width in pixels.
    pub src_w: f32,
    /// Backdrop texture height in pixels.
    pub src_h: f32,
    /// Notch width in pixels.
    pub notch_w: f32,
    /// Notch height in pixels.
    pub notch_h: f32,
    /// Notch left edge in backdrop pixels (the backdrop covers the whole window).
    pub off_x: f32,
    /// Notch top edge in backdrop pixels.
    pub off_y: f32,
    /// Bottom corner radius in pixels.
    pub bottom_corner_r: f32,
    /// Top corner radius in pixels; the notch hangs from the screen edge, so it is `0`.
    pub top_corner_r: f32,
    /// Squircle exponent of the lens outline.
    pub power_factor: f32,
    /// Exponential offset of the refraction profile.
    pub u_a: f32,
    /// Exponential amplitude of the refraction profile.
    pub u_b: f32,
    /// Base scale of the refraction profile.
    pub u_c: f32,
    /// Exponential rate of the refraction profile.
    pub u_d: f32,
    /// Refraction power.
    pub u_f_power: f32,
    /// Surface grain strength.
    pub u_noise: f32,
    /// Specular glow weight.
    pub u_glow_weight: f32,
    /// Specular glow bias.
    pub u_glow_bias: f32,
    /// Edge distortion amount.
    pub u_glow_edge0: f32,
    /// Blur radius sampled inside the refraction pass; the blur runs beforehand, so this is `0`.
    pub blur_radius: f32,
    /// Chromatic dispersion amount.
    pub u_chroma: f32,
    /// Saturation multiplier.
    pub sat_factor: f32,
    /// Brightness offset.
    pub bright_add: f32,
    /// Pointer X in the notch (`0..=1`); no pointer interaction, so unused.
    pub pointer_x: f32,
    /// Pointer Y in the notch (`0..=1`).
    pub pointer_y: f32,
    /// Whether the pointer is over the notch.
    pub pointer_active: f32,
    /// Press amount.
    pub press_amount: f32,
    /// Touch-light strength (`TouchLight`).
    pub highlight_strength: f32,
    /// Touch displacement flex in pixels.
    pub flex_strength: f32,
    /// Light source X in notch space (`0..=1`).
    pub light_x: f32,
    /// Light source Y in notch space.
    pub light_y: f32,
    /// Edge refraction multiplier.
    pub edge_bend: f32,
    /// `1` for the broad bevel, `0` for the continuous lens.
    pub bevel_mode: f32,
    /// Optical rim width in pixels (`ZRadius`).
    pub rim_cap: f32,
    /// Crossfade against the default skin, `0` = default, `1` = glass.
    pub skin_mix: f32,
    /// Opacity of the glass body (`Opacity`).
    pub host_opacity: f32,
    /// Opacity of the tint gradient.
    pub tint_opacity: f32,
    /// Padding to the 16-byte register boundary.
    pub pad: [f32; 12],
}

/// Constants of `cbuffer BlurParams : register(b1)` for one Dual-Kawase downsample or upsample pass.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct KawaseCb {
    /// Reciprocal source texture size.
    pub src_texel: [f32; 2],
    /// Reciprocal destination texture size.
    pub dst_inv: [f32; 2],
    /// Kawase sample offset multiplier.
    pub offset: f32,
    /// Octave blend factor (`1.0` for intermediate levels, smoothstep on the coarsest level).
    pub blend: f32,
    /// Padding to 32 bytes.
    pub _pad: [f32; 2],
}

/// Geometry of the notch for one frame, in physical pixels within the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NotchGeom {
    /// Left edge of the notch.
    pub left: f32,
    /// Top edge of the notch.
    pub top: f32,
    /// Width of the notch.
    pub width: f32,
    /// Height of the notch.
    pub height: f32,
    /// Corner radius of the bottom corners, and of the top corners when they are rounded.
    pub radius: f32,
    /// Whether the top corners are rounded; a notch hanging from the screen edge has square top corners.
    pub round_top: bool,
}

/// The settings-derived part of the glass look, independent of the notch's current size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassLook {
    cb: GlassCb,
    blur_sigma: f32,
    z_radius: f64,
    scale: f32,
    poll_ms: u32,
}

/// Backdrop poll period: the target FPS (the animation rate when unset) clamped to `30..=1000`, limited to
/// the display rate unless Ultimate GPU is on.
fn poll_interval_ms(cfg: &LiquidGlassConfig, animation_fps: f64, refresh_hz: Option<u32>) -> u32 {
    let configured = if cfg.target_fps <= 0 {
        animation_fps.round() as i32
    } else {
        cfg.target_fps
    };
    let hz = refresh_hz.map_or(0, |hz| i32::try_from(hz).unwrap_or(0));
    let interval =
        compute_capture_interval_ms(configured.clamp(30, 1000), hz, cfg.use_ultimate_gpu);
    interval.round().max(1.0) as u32
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

/// `BlurAmountToSigma`: a quadratic blur curve in physical pixels, clamped to a sane DPI factor.
fn blur_sigma(amount: f64, scale: f64) -> f64 {
    let normalized = finite_or(amount, 0.0).clamp(0.0, 1.0);
    28.0 * normalized * normalized * scale.clamp(0.5, 4.0)
}

/// `(refraction B scale, edge-bend gain)`: both vanish when refraction is off.
fn refraction_gains(refraction: f64) -> (f64, f64) {
    if refraction <= 1e-4 {
        return (0.0, 0.0);
    }
    let r = refraction.clamp(0.0, 3.0);
    (0.15 + 1.15 * r, 0.25 + 0.95 * r)
}

/// `(glow weight, glow bias)` of the specular rim, from the highlight and fresnel settings.
fn glow_terms(cfg: &LiquidGlassConfig) -> (f64, f64) {
    let glow_weight = cfg.specular * 1.15 + cfg.edge_highlight * 0.65 + cfg.glow_weight * 0.12;
    let glow_bias = cfg.fresnel * 1.15 + cfg.edge_highlight * 0.40 + cfg.glow_bias.max(0.0);
    (glow_weight.clamp(0.0, 2.5), glow_bias.clamp(0.0, 2.5))
}

/// Opacity of the tint gradient over the glass: a fixed value for the clear variant.
fn tint_opacity(cfg: &LiquidGlassConfig) -> f64 {
    if cfg.variant == 1 {
        0.16
    } else {
        (0.42 + cfg.blur_amount * 0.42 - cfg.brightness * 0.85).clamp(0.14, 0.96)
    }
}

/// The settings' refraction, optics and colour parameters as shader constants (geometry left at zero).
fn shader_constants(cfg: &LiquidGlassConfig) -> GlassCb {
    let (refract_b, bend_gain) = refraction_gains(finite_or(cfg.refraction, 0.0));
    let z_radius = finite_or(cfg.z_radius, 0.25);
    let d_scale = 0.25 / z_radius.clamp(0.04, 1.0);
    let (glow_weight, glow_bias) = glow_terms(cfg);
    GlassCb {
        power_factor: cfg.power_factor as f32,
        u_a: cfg.refraction_a as f32,
        u_b: (cfg.refraction_b * refract_b) as f32,
        u_c: cfg.refraction_c as f32,
        u_d: (cfg.refraction_d * d_scale).clamp(1.2, 24.0) as f32,
        u_f_power: cfg.f_power as f32,
        u_noise: cfg.noise as f32,
        u_glow_weight: glow_weight as f32,
        u_glow_bias: glow_bias as f32,
        u_glow_edge0: cfg.distortion.clamp(0.0, 2.0) as f32,
        u_chroma: cfg.chromatic_aberration.clamp(0.0, 2.0) as f32,
        sat_factor: (1.0 + cfg.saturation) as f32,
        bright_add: cfg.brightness as f32,
        highlight_strength: cfg.touch_light as f32,
        flex_strength: 1.10,
        light_x: 0.15,
        light_y: -0.15,
        pointer_x: 0.5,
        pointer_y: 0.5,
        edge_bend: (finite_or(cfg.edge_bend, 0.0).max(0.0) * bend_gain) as f32,
        bevel_mode: if cfg.bevel_mode >= 1 { 1.0 } else { 0.0 },
        host_opacity: cfg.opacity.clamp(0.0, 1.0) as f32,
        tint_opacity: tint_opacity(cfg) as f32,
        ..GlassCb::default()
    }
}

impl GlassLook {
    /// Maps `cfg` at `scale` physical pixels per DIP; `animation_fps` stands in for an unset `TargetFps`
    /// and `refresh_hz` is the display's rate.
    #[must_use]
    pub fn from_config(
        cfg: &LiquidGlassConfig,
        scale: f32,
        animation_fps: f64,
        refresh_hz: Option<u32>,
    ) -> Self {
        Self {
            poll_ms: poll_interval_ms(cfg, animation_fps, refresh_hz),
            cb: shader_constants(cfg),
            blur_sigma: blur_sigma(cfg.blur_amount, f64::from(scale)) as f32,
            z_radius: finite_or(cfg.z_radius, 0.25),
            scale,
        }
    }

    /// Period of the backdrop poll in milliseconds (`UpdateFps` + `ComputeCaptureIntervalMs`).
    #[must_use]
    pub const fn poll_ms(&self) -> u32 {
        self.poll_ms
    }

    /// Standard deviation of the backdrop blur in physical pixels (`0` disables it).
    #[must_use]
    pub const fn blur_sigma(&self) -> f32 {
        self.blur_sigma
    }

    /// The refraction constants for the notch at `geom`, crossfaded by `skin_mix`.
    #[must_use]
    pub fn constants(&self, geom: NotchGeom, backdrop: (u32, u32), skin_mix: f32) -> GlassCb {
        let min_half = f64::from(geom.width.min(geom.height)) * 0.5;
        let rim = compute_rim_width(self.z_radius, f64::from(self.scale), min_half);
        GlassCb {
            src_w: backdrop.0 as f32,
            src_h: backdrop.1 as f32,
            notch_w: geom.width,
            notch_h: geom.height,
            off_x: geom.left,
            off_y: geom.top,
            bottom_corner_r: geom.radius,
            top_corner_r: if geom.round_top { geom.radius } else { 0.0 },
            rim_cap: rim as f32,
            skin_mix,
            ..self.cb
        }
    }

    /// Effective blur radius and pyramid level count (`0..=5`) for Dual-Kawase (`GpuGlass.cpp`).
    #[must_use]
    pub fn kawase_plan(&self) -> (f32, usize) {
        dual_kawase_levels(self.blur_sigma)
    }
}

/// Maps `blur_sigma` to `(effective_blur, levels)` (`0..=5`), matching `vnotch-ffi` `GpuGlass`.
#[must_use]
pub fn dual_kawase_levels(blur: f32) -> (f32, usize) {
    if blur <= 0.0 {
        return (0.0, 0);
    }
    let eff = if blur < 1.0 {
        blur * blur * ((1.0_f32 / 28.0).powf(0.55) * 28.0)
    } else {
        ((blur / 28.0).powf(0.55) * 28.0).clamp(0.0, 60.0)
    };
    let raw = eff.max(1.0).log2().ceil() as i32;
    (eff, usize::try_from(raw.clamp(1, 5)).unwrap_or(1))
}

/// Smoothstep octave blend for the coarsest Dual-Kawase level so blur stays continuous across powers of two.
#[must_use]
pub fn kawase_blend(eff: f32, levels: usize) -> f32 {
    if levels == 0 {
        return 0.0;
    }
    let upper = (1_u32 << levels) as f32;
    let lower = if levels == 1 { 0.0 } else { upper * 0.5 };
    let frac = ((eff - lower) / (upper - lower).max(1.0)).clamp(0.0, 1.0);
    frac * frac * (3.0 - 2.0 * frac)
}
