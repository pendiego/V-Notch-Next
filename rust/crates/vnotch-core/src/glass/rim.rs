//! Procedural pixels of the Liquid Glass skin that the Slint notch cannot draw as gradients: the grain tile
//! (`GlassGrainBrush`) and the optical rim stack (`MainWindow.xaml` `GlassDepthRimBorder` .. `GlassSpecularBorder`).
//!
//! Slint borders take one colour and the software renderer ignores gradient borders, so the rim stack is rendered
//! here, once per geometry, as straight-alpha RGBA of the whole body and shown as an image.

use super::interaction::{
    DynamicFresnelInput, compute_cpu_rim_opacities, step_dynamic_fresnel,
};

/// Side of the grain tile in pixels (C# `GlassGrainBrush.TileSize`).
pub const GRAIN_TILE: usize = 256;
/// Seed of the grain tile (C# `GlassGrainBrush`).
const GRAIN_SEED: u64 = 1337;

/// The grain tile: `GRAIN_TILE`² straight-alpha RGBA pixels of signed noise (white where it lightens, black where it
/// darkens), deterministic. Its mean is neutral, so the overlay's opacity (`Noise * 1.5`) changes texture, not level.
#[must_use]
pub fn grain_tile() -> Vec<u8> {
    let mut state = GRAIN_SEED;
    let mut out = Vec::with_capacity(GRAIN_TILE * GRAIN_TILE * 4);
    for _ in 0..GRAIN_TILE * GRAIN_TILE {
        // splitmix64
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        // Two bytes summed: a triangular distribution in -255..=255.
        let n = i32::from((z & 0xFF) as u8) + i32::from(((z >> 8) & 0xFF) as u8) - 255;
        let lum = if n >= 0 { 255 } else { 0 };
        out.extend_from_slice(&[lum, lum, lum, n.unsigned_abs().min(255) as u8]);
    }
    out
}

/// The notch body the rim stack is drawn on, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RimSpec {
    /// Body width.
    pub w: u32,
    /// Body height.
    pub h: u32,
    /// Corner radius of the top corners (0 when the body hangs from the screen edge), pixels.
    pub top_radius: f64,
    /// Corner radius of the bottom corners, pixels.
    pub bottom_radius: f64,
    /// Physical pixels per DIP (the XAML border thicknesses are DIPs).
    pub scale: f64,
    /// `EdgeHighlight`.
    pub edge: f64,
    /// `Specular`.
    pub specular: f64,
    /// `Fresnel`.
    pub fresnel: f64,
    /// `ChromaticAberration`.
    pub chroma: f64,
}

#[derive(Clone, Copy)]
struct Stop {
    at: f64,
    rgba: [f64; 4],
}

const fn stop(at: f64, argb: u32) -> Stop {
    // `const fn` cannot call `f64::from`; the casts are exact for bytes.
    Stop {
        at,
        rgba: [
            ((argb >> 16) & 0xFF) as f64 / 255.0,
            ((argb >> 8) & 0xFF) as f64 / 255.0,
            (argb & 0xFF) as f64 / 255.0,
            ((argb >> 24) & 0xFF) as f64 / 255.0,
        ],
    }
}

fn stop_rgb(at: f64, rgb: [u8; 3], a: u8) -> Stop {
    let f = |v: u8| f64::from(v) / 255.0;
    Stop {
        at,
        rgba: [f(rgb[0]), f(rgb[1]), f(rgb[2]), f(a)],
    }
}

enum Brush {
    /// Unit-box start and end points.
    Linear((f64, f64), (f64, f64)),
    /// Unit-box centre, gradient origin and radii.
    Radial {
        center: (f64, f64),
        origin: (f64, f64),
        radius: (f64, f64),
    },
}

impl Brush {
    /// The gradient offset at the unit-box point `(u, v)`.
    fn offset(&self, u: f64, v: f64) -> f64 {
        match *self {
            Self::Linear((sx, sy), (ex, ey)) => {
                let (dx, dy) = (ex - sx, ey - sy);
                ((u - sx) * dx + (v - sy) * dy) / (dx * dx + dy * dy)
            }
            Self::Radial {
                center,
                origin,
                radius,
            } => {
                let p = ((u - center.0) / radius.0, (v - center.1) / radius.1);
                let o = ((origin.0 - center.0) / radius.0, (origin.1 - center.1) / radius.1);
                let d = (p.0 - o.0, p.1 - o.1);
                let len = d.0.hypot(d.1);
                if len < 1e-9 {
                    return 0.0;
                }
                // Distance from the origin to the unit circle along `d`: |o + t d/len| = 1.
                let u = (d.0 / len, d.1 / len);
                let b = o.0 * u.0 + o.1 * u.1;
                let t = -b + (b * b - (o.0 * o.0 + o.1 * o.1 - 1.0)).max(0.0).sqrt();
                len / t.max(1e-9)
            }
        }
    }
}

fn sample(stops: &[Stop], t: f64) -> [f64; 4] {
    let t = t.clamp(0.0, 1.0);
    let Some(i) = stops.iter().position(|s| s.at >= t) else {
        return stops[stops.len() - 1].rgba;
    };
    if i == 0 {
        return stops[0].rgba;
    }
    let (a, b) = (stops[i - 1], stops[i]);
    let k = (t - a.at) / (b.at - a.at).max(1e-9);
    std::array::from_fn(|c| a.rgba[c] + (b.rgba[c] - a.rgba[c]) * k)
}

/// One border layer: a band `inset..inset + thickness` inside the body edge (DIPs), softened by `blur` (DIPs).
struct Layer {
    brush: Brush,
    stops: Vec<Stop>,
    thickness: f64,
    inset: f64,
    blur: f64,
    opacity: f64,
}

/// The distance from `(x, y)` to the body edge, positive inside. `rt` and `rb` are the top and bottom radii.
fn inside_distance(x: f64, y: f64, w: f64, h: f64, rt: f64, rb: f64) -> f64 {
    let r = if y < h / 2.0 { rt } else { rb };
    let q = ((x - w / 2.0).abs() - (w / 2.0 - r), (y - h / 2.0).abs() - (h / 2.0 - r));
    r - q.0.max(q.1).min(0.0) - q.0.max(0.0).hypot(q.1.max(0.0))
}

/// How much of a one-pixel sample at `inside` the band `[from, to]` covers; `soft` widens both edges.
fn band_cover(inside: f64, from: f64, to: f64, soft: f64) -> f64 {
    if soft > 0.0 {
        // A blurred band: a smooth bump of the same area.
        let edge = |d: f64| (d / soft * 0.5 + 0.5).clamp(0.0, 1.0);
        let s = |v: f64| v * v * (3.0 - 2.0 * v);
        return (s(edge(inside - from)) - s(edge(inside - to))).clamp(0.0, 1.0);
    }
    ((inside - from + 0.5).clamp(0.0, 1.0) - (inside - to + 0.5).clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

fn layers(spec: &RimSpec) -> Vec<Layer> {
    let o = compute_cpu_rim_opacities(spec.edge, spec.specular, spec.fresnel, spec.chroma);
    // The dynamic Fresnel brush at rest: light straight ahead, mid contrast, the neutral tint.
    let fx = step_dynamic_fresnel(DynamicFresnelInput {
        now_ticks: 1000,
        last_ticks: 0,
        active_fresnel_level: o.active_fresnel,
        light_x: 0.0,
        light_y: 0.0,
        contrast: 0.5,
        optic_rgb: [128, 128, 128],
        cur_x: 0.42,
        cur_y: 0.34,
        cur_contrast: 0.5,
        cur_tint_rgb: [104, 116, 130],
    });
    let fresnel_brush = || Brush::Radial {
        center: (fx.fresnel_x, fx.fresnel_y),
        origin: (fx.origin_x, fx.origin_y),
        radius: (fx.radius_x, fx.radius_y),
    };
    let fresnel_stops = || {
        vec![
            stop_rgb(0.0, fx.bright_rgb, 255),
            stop_rgb(0.18, fx.mid_rgb, 200),
            stop_rgb(0.48, fx.tint_rgb, 112),
            stop_rgb(0.78, fx.tint_rgb, 18),
            stop_rgb(1.0, fx.tint_rgb, 0),
        ]
    };
    let mut v = vec![
        Layer {
            brush: Brush::Linear((0.0, 0.0), (1.0, 1.0)),
            stops: vec![
                stop(0.0, 0x0000_0000),
                stop(0.42, 0x0800_0000),
                stop(0.78, 0xB800_0000),
                stop(1.0, 0x5400_0000),
            ],
            thickness: 1.2,
            inset: 0.0,
            blur: 0.0,
            opacity: o.depth_rim,
        },
        Layer {
            brush: Brush::Radial {
                center: (0.14, 0.72),
                origin: (0.14, 0.72),
                radius: (0.68, 0.82),
            },
            stops: vec![
                stop(0.0, 0xE57D_92FF),
                stop(0.26, 0x8871_C8FF),
                stop(0.58, 0x247B_DFFF),
                stop(1.0, 0x007B_DFFF),
            ],
            thickness: 1.8,
            inset: 0.0,
            blur: 0.0,
            opacity: o.cool_rim,
        },
        Layer {
            brush: Brush::Radial {
                center: (0.9, 0.2),
                origin: (0.9, 0.2),
                radius: (0.58, 0.76),
            },
            stops: vec![
                stop(0.0, 0xE5FF_D27A),
                stop(0.3, 0x7CFF_AB5C),
                stop(0.64, 0x18FF_9348),
                stop(1.0, 0x00FF_9348),
            ],
            thickness: 1.65,
            inset: 0.0,
            blur: 0.0,
            opacity: o.warm_rim,
        },
        Layer {
            brush: fresnel_brush(),
            stops: fresnel_stops(),
            thickness: 3.2,
            inset: 0.0,
            blur: 3.2,
            opacity: fx.bloom_opacity,
        },
        Layer {
            brush: fresnel_brush(),
            stops: fresnel_stops(),
            thickness: 1.15,
            inset: 0.0,
            blur: 0.0,
            opacity: fx.fresnel_opacity,
        },
        Layer {
            brush: Brush::Linear((0.14, 0.08), (0.86, 0.92)),
            stops: vec![
                stop_rgb(0.0, fx.bright_rgb, 255),
                stop_rgb(0.2, fx.tint_rgb, 150),
                stop_rgb(0.48, fx.tint_rgb, 18),
                stop_rgb(0.74, [0, 0, 0], fx.inner_shadow_a),
                stop_rgb(1.0, fx.mid_rgb, 184),
            ],
            thickness: 0.8,
            inset: 1.15,
            blur: 0.0,
            opacity: fx.inner_fresnel_opacity,
        },
        Layer {
            brush: Brush::Linear((0.04, 0.0), (0.96, 1.0)),
            stops: vec![
                stop(0.0, 0xFFFF_FFFF),
                stop(0.16, 0xB8E9_F7FF),
                stop(0.38, 0x30FF_FFFF),
                stop(0.57, 0x1800_0000),
                stop(0.76, 0xA600_0000),
                stop(0.91, 0x48FF_FFFF),
                stop(1.0, 0xD8FF_FFFF),
            ],
            thickness: 0.75,
            inset: 0.0,
            blur: 0.0,
            // C# `ComputeOuterRimOpacity`.
            opacity: (spec.edge * 0.50).clamp(0.0, 0.65),
        },
        Layer {
            brush: Brush::Radial {
                center: (0.22, 0.08),
                origin: (0.18, 0.02),
                radius: (0.38, 0.62),
            },
            stops: vec![
                stop(0.0, 0xFFFF_FFFF),
                stop(0.13, 0xFFFF_FFFF),
                stop(0.34, 0x8CFF_FFFF),
                stop(0.68, 0x10FF_FFFF),
                stop(1.0, 0x00FF_FFFF),
            ],
            thickness: 1.15,
            inset: 0.0,
            blur: 0.0,
            opacity: o.specular,
        },
    ];
    v.retain(|l| l.opacity > 0.002);
    v
}

/// Renders the rim stack of `spec` as `w * h` straight-alpha RGBA pixels; transparent away from the edge.
#[must_use]
pub fn render_rim(spec: &RimSpec) -> Vec<u8> {
    let (w, h) = (spec.w as usize, spec.h as usize);
    let mut out = vec![0_u8; w * h * 4];
    let stack = layers(spec);
    if stack.is_empty() || w == 0 || h == 0 {
        return out;
    }
    let s = spec.scale.max(0.5);
    let reach = stack
        .iter()
        .map(|l| (l.inset + l.thickness + l.blur) * s)
        .fold(0.0_f64, f64::max)
        + 1.0;
    let (wf, hf) = (f64::from(spec.w), f64::from(spec.h));
    let corner = spec.top_radius.max(spec.bottom_radius);
    for y in 0..h {
        let yc = y as f64 + 0.5;
        for x in 0..w {
            let xc = x as f64 + 0.5;
            let (dx, dy) = (xc.min(wf - xc), yc.min(hf - yc));
            if dx >= reach && dy >= reach && !(dx < corner && dy < corner) {
                continue;
            }
            let inside = inside_distance(xc, yc, wf, hf, spec.top_radius, spec.bottom_radius);
            if inside < -0.5 || inside > reach {
                continue;
            }
            // Premultiplied accumulation, painter's order.
            let mut acc = [0.0_f64; 4];
            for l in &stack {
                let cover = band_cover(
                    inside,
                    l.inset * s,
                    (l.inset + l.thickness) * s,
                    l.blur * s,
                );
                if cover <= 0.0 {
                    continue;
                }
                let c = sample(&l.stops, l.brush.offset(xc / wf, yc / hf));
                let a = c[3] * l.opacity * cover;
                for k in 0..3 {
                    acc[k] = c[k] * a + acc[k] * (1.0 - a);
                }
                acc[3] = a + acc[3] * (1.0 - a);
            }
            if acc[3] > 0.0 {
                // Round-to-nearest on values already clamped to 0..=255.
                let px = &mut out[(y * w + x) * 4..][..4];
                for k in 0..3 {
                    px[k] = (acc[k] / acc[3] * 255.0).round().clamp(0.0, 255.0) as u8;
                }
                px[3] = (acc[3] * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> RimSpec {
        RimSpec {
            w: 120,
            h: 60,
            top_radius: 0.0,
            bottom_radius: 16.0,
            scale: 1.0,
            edge: 0.6,
            specular: 0.8,
            fresnel: 0.5,
            chroma: 0.4,
        }
    }

    fn alpha(px: &[u8], w: usize, x: usize, y: usize) -> u8 {
        px[(y * w + x) * 4 + 3]
    }

    #[test]
    fn grain_is_deterministic_and_balanced() {
        let a = grain_tile();
        assert_eq!(a, grain_tile());
        assert_eq!(a.len(), GRAIN_TILE * GRAIN_TILE * 4);
        let (mut light, mut dark) = (0_i64, 0_i64);
        for p in a.chunks_exact(4) {
            if p[0] == 255 {
                light += i64::from(p[3]);
            } else {
                dark += i64::from(p[3]);
            }
        }
        let total = light + dark;
        assert!((light - dark).abs() * 20 < total, "light {light} dark {dark}");
    }

    #[test]
    fn rim_hugs_the_edge_and_leaves_the_middle_clear() {
        let px = render_rim(&spec());
        assert_eq!(px.len(), 120 * 60 * 4);
        assert_eq!(alpha(&px, 120, 60, 30), 0, "centre");
        assert_eq!(alpha(&px, 120, 60, 20), 0, "well inside");
        let edge: u32 = (0..120).map(|x| u32::from(alpha(&px, 120, x, 59))).sum();
        assert!(edge > 0, "bottom edge carries the rim");
        assert_eq!(alpha(&px, 120, 0, 59), 0, "outside the rounded corner stays clear");
    }

    #[test]
    fn rim_follows_its_levels() {
        let mut off = spec();
        (off.edge, off.specular, off.fresnel, off.chroma) = (0.0, 0.0, 0.0, 0.0);
        assert!(render_rim(&off).iter().all(|&b| b == 0));
    }
}
