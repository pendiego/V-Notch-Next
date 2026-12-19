//! Measuring SVG path data for the Slint pages: the fill rule of the app's `F0 `/`F1 ` prefix, and the square viewbox
//! that makes a `Path` fit its box like the former `DrawCx::icon` (a uniform fit centred on the path's own bounds).

use std::f64::consts::TAU;

use crate::pathdata::{self, Arc, Seg};

/// Samples per curve when measuring bounds.
const CURVE_STEPS: u32 = 32;

/// Path commands for a Slint `Path`, without the app's `F0 `/`F1 ` fill-rule prefix.
pub(crate) fn commands(data: &str) -> &str {
    split_fill_rule(data).0
}

/// Splits an `F0 `/`F1 ` fill-rule prefix off path data: the commands, and whether the fill is even-odd (the default).
pub(crate) fn split_fill_rule(data: &str) -> (&str, bool) {
    let data = data.trim_start();
    match data.as_bytes() {
        [b'F' | b'f', rule @ (b'0' | b'1'), ..] => (data[2..].trim_start(), *rule == b'0'),
        _ => (data, true),
    }
}

/// The square viewbox `(x, y, side)` that centres `data` (path data without a fill-rule prefix) like a uniform fit
/// into a square box does: the side of its larger bounds dimension, centred on the bounds.
pub(crate) fn glyph_view(data: &str) -> (f32, f32, f32) {
    let Some(b) = bounds(data) else {
        return (0.0, 0.0, 24.0);
    };
    let side = (b.max[0] - b.min[0])
        .max(b.max[1] - b.min[1])
        .max(f32::EPSILON);
    (
        f32::midpoint(b.min[0], b.max[0]) - side / 2.0,
        f32::midpoint(b.min[1], b.max[1]) - side / 2.0,
        side,
    )
}

/// The box a path's ink fits in, in the path's own units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bounds {
    /// Smallest `[x, y]`.
    pub(crate) min: [f32; 2],
    /// Largest `[x, y]`.
    pub(crate) max: [f32; 2],
}

impl Bounds {
    /// The box that grew to hold `point`.
    fn with(self, point: [f32; 2]) -> Self {
        Self {
            min: [self.min[0].min(point[0]), self.min[1].min(point[1])],
            max: [self.max[0].max(point[0]), self.max[1].max(point[1])],
        }
    }
}

/// Bounds of path data in its own units, curves and arcs sampled; `None` for malformed or empty data.
pub(crate) fn bounds(data: &str) -> Option<Bounds> {
    let path = pathdata::parse(data)?;
    let mut acc: Option<Bounds> = None;
    let (mut at, mut start) = ([0.0_f32; 2], [0.0_f32; 2]);
    for seg in &path.segs {
        let points = match *seg {
            Seg::Move(x, y) => {
                start = [x, y];
                vec![start]
            }
            Seg::Line(x, y) => vec![[x, y]],
            Seg::Cubic(c1, c2, to) => cubic_points([at, c1, c2, to]),
            Seg::Arc(arc) => arc_points(at, &arc),
            Seg::Close => vec![start],
        };
        for point in points {
            acc = Some(acc.map_or(
                Bounds {
                    min: point,
                    max: point,
                },
                |b| b.with(point),
            ));
            at = point;
        }
    }
    acc.filter(|b| b.max[0] > b.min[0] || b.max[1] > b.min[1])
}

/// Points along the cubic through the four points `[from, control 1, control 2, to]`, ending on `to`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "icon coordinates are small and fit in f32"
)]
fn cubic_points(points: [[f32; 2]; 4]) -> Vec<[f32; 2]> {
    (1..=CURVE_STEPS)
        .map(|i| {
            let t = f64::from(i) / f64::from(CURVE_STEPS);
            let u = 1.0 - t;
            let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let axis = |k: usize| {
                weights
                    .iter()
                    .zip(&points)
                    .map(|(w, p)| w * f64::from(p[k]))
                    .sum::<f64>() as f32
            };
            [axis(0), axis(1)]
        })
        .collect()
}

/// An arc in centre form: its centre, radii and rotation, the start angle and the signed sweep.
struct CentreArc {
    centre: [f64; 2],
    radii: [f64; 2],
    sin_cos: (f64, f64),
    start: f64,
    sweep: f64,
}

/// The centre form of the SVG arc from `from` (SVG implementation notes F.6.5), or `None` when it is a point or a
/// line (a zero radius, or equal ends).
#[allow(
    clippy::too_many_lines,
    reason = "one standard algorithm (SVG implementation notes F.6.5), clearer unsplit"
)]
fn centre_arc(from: [f32; 2], arc: &Arc) -> Option<CentreArc> {
    let [x1, y1] = from.map(f64::from);
    let [x2, y2] = arc.to.map(f64::from);
    let (mut rx, mut ry) = (f64::from(arc.rx).abs(), f64::from(arc.ry).abs());
    if rx < f64::EPSILON
        || ry < f64::EPSILON
        || ((x1 - x2).abs() < f64::EPSILON && (y1 - y2).abs() < f64::EPSILON)
    {
        return None;
    }
    let (sin, cos) = f64::from(arc.rotation).to_radians().sin_cos();
    let (dx, dy) = ((x1 - x2) / 2.0, (y1 - y2) / 2.0);
    let (xp, yp) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let lambda = (xp / rx).powi(2) + (yp / ry).powi(2);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let numerator = (rx * ry).powi(2) - (rx * yp).powi(2) - (ry * xp).powi(2);
    let denominator = (rx * yp).powi(2) + (ry * xp).powi(2);
    let mut coef = (numerator / denominator).max(0.0).sqrt();
    if arc.large == arc.sweep {
        coef = -coef;
    }
    let (cxp, cyp) = (coef * rx * yp / ry, -coef * ry * xp / rx);
    let centre = [
        cos * cxp - sin * cyp + f64::midpoint(x1, x2),
        sin * cxp + cos * cyp + f64::midpoint(y1, y2),
    ];
    let start = ((yp - cyp) / ry).atan2((xp - cxp) / rx);
    let mut sweep = ((-yp - cyp) / ry).atan2((-xp - cxp) / rx) - start;
    if arc.sweep && sweep < 0.0 {
        sweep += TAU;
    } else if !arc.sweep && sweep > 0.0 {
        sweep -= TAU;
    }
    Some(CentreArc {
        centre,
        radii: [rx, ry],
        sin_cos: (sin, cos),
        start,
        sweep,
    })
}

/// Points along the SVG arc from `from`, ending on its end point.
#[allow(
    clippy::cast_possible_truncation,
    reason = "icon coordinates are small and fit in f32"
)]
fn arc_points(from: [f32; 2], arc: &Arc) -> Vec<[f32; 2]> {
    let Some(a) = centre_arc(from, arc) else {
        return vec![arc.to];
    };
    let (sin, cos) = a.sin_cos;
    (1..=CURVE_STEPS * 2)
        .map(|i| {
            let angle = a.start + a.sweep * f64::from(i) / f64::from(CURVE_STEPS * 2);
            let (ex, ey) = (a.radii[0] * angle.cos(), a.radii[1] * angle.sin());
            [
                (cos * ex - sin * ey + a.centre[0]) as f32,
                (sin * ex + cos * ey + a.centre[1]) as f32,
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.02
    }

    #[test]
    fn the_fill_rule_prefix_is_split_off() {
        assert_eq!(split_fill_rule("F0 M0 0L1 1"), ("M0 0L1 1", true));
        assert_eq!(split_fill_rule("F1 M0 0L1 1"), ("M0 0L1 1", false));
        assert_eq!(split_fill_rule("M0 0L1 1"), ("M0 0L1 1", true));
    }

    #[test]
    fn bounds_follow_curves_and_arcs() {
        // A circle of radius 5 at (10, 20) from two half arcs reaches past both endpoints.
        let b = bounds("M5 20A5 5 0 1 1 15 20A5 5 0 1 1 5 20Z").unwrap();
        assert!(
            close(b.min[0], 5.0)
                && close(b.min[1], 15.0)
                && close(b.max[0], 15.0)
                && close(b.max[1], 25.0)
        );
        // A cubic that bulges past its endpoints.
        let b = bounds("M0 10C0 -10 10 -10 10 10").unwrap();
        assert!(close(b.min[1], -5.0) && close(b.max[1], 10.0));
    }

    #[test]
    fn the_glyph_viewbox_is_a_centred_square() {
        let (x, y, side) = glyph_view("M0 0L10 0L10 4Z");
        assert!(close(side, 10.0) && close(x, 0.0) && close(y, -3.0));
    }

    #[test]
    fn the_brand_marks_fit_a_square_viewbox() {
        for logo in [
            crate::icon_data::BRAND_CODEX,
            crate::icon_data::BRAND_CLAUDE,
            crate::icon_data::BRAND_ANTIGRAVITY,
            crate::icon_data::BRAND_OPENCODE,
            crate::icon_data::BRAND_COPILOT,
            crate::icon_data::BRAND_STEAM,
            crate::icon_data::BRAND_HYDRA,
        ] {
            let (commands, _) = split_fill_rule(logo);
            assert!(bounds(commands).is_some(), "{commands:.20}");
        }
    }
}
