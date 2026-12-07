//! The handwriting as polylines: each stroke's path flattened, and cut to the part written so far. Slint has no dashed
//! strokes, so the stroke-on reveal of `Greeting::draw` (a dash of the full length, slid off the start) is done by
//! trimming the geometry instead. Pure maths, no graphics API.

use crate::pathdata::{Path, Seg};

/// A flattened figure.
pub(super) type Polyline = Vec<(f32, f32)>;

/// Segments per curve at most, and the chord length one segment covers (canvas units).
const MAX_STEPS: usize = 64;
const STEP_CHORD: f32 = 4.0;

/// The figures of `path` as polylines. A Bezier is cut into straight pieces; an arc, which no handwriting stroke
/// uses, is a straight line to its end.
pub(super) fn flatten(path: &Path) -> Vec<Polyline> {
    let mut figures: Vec<Polyline> = Vec::new();
    let mut current: Polyline = Vec::new();
    for seg in &path.segs {
        match *seg {
            Seg::Move(x, y) => {
                if current.len() > 1 {
                    figures.push(std::mem::take(&mut current));
                }
                current = vec![(x, y)];
            }
            Seg::Line(x, y) => current.push((x, y)),
            Seg::Cubic(c1, c2, end) => {
                if let Some(&from) = current.last() {
                    cubic(&mut current, from, (c1, c2, end));
                }
            }
            Seg::Arc(arc) => current.push((arc.to[0], arc.to[1])),
            Seg::Close => {
                if let Some(&first) = current.first() {
                    current.push(first);
                }
            }
        }
    }
    if current.len() > 1 {
        figures.push(current);
    }
    figures
}

/// Appends the Bezier from `from` to `current`.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a step count of at most 64 converts exactly"
)]
fn cubic(current: &mut Polyline, from: (f32, f32), (c1, c2, end): ([f32; 2], [f32; 2], [f32; 2])) {
    let chord = (end[0] - from.0).hypot(end[1] - from.1)
        + (c1[0] - from.0).hypot(c1[1] - from.1)
        + (c2[0] - c1[0]).hypot(c2[1] - c1[1]);
    let steps = ((chord / STEP_CHORD).ceil() as usize).clamp(8, MAX_STEPS);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        current.push((
            w[0] * from.0 + w[1] * c1[0] + w[2] * c2[0] + w[3] * end[0],
            w[0] * from.1 + w[1] * c1[1] + w[2] * c2[1] + w[3] * end[1],
        ));
    }
}

/// The total length of `figures`.
pub(super) fn length(figures: &[Polyline]) -> f32 {
    figures.iter().map(|f| figure_length(f)).sum()
}

fn figure_length(figure: &[(f32, f32)]) -> f32 {
    figure
        .windows(2)
        .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
        .sum()
}

/// The first `fraction` (`0..=1`) of `figures` by length, figure by figure.
pub(super) fn trim(figures: &[Polyline], fraction: f64) -> Vec<Polyline> {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a fraction of a length fits in f32"
    )]
    let mut left = length(figures) * fraction.clamp(0.0, 1.0) as f32;
    let mut out = Vec::new();
    for figure in figures {
        if left <= 0.0 {
            break;
        }
        let mut kept: Polyline = vec![figure[0]];
        for w in figure.windows(2) {
            let seg = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
            if seg <= left {
                kept.push(w[1]);
                left -= seg;
            } else {
                let t = if seg > 0.0 { left / seg } else { 0.0 };
                kept.push((
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                ));
                left = 0.0;
                break;
            }
        }
        out.push(kept);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pathdata;

    fn straight() -> Vec<Polyline> {
        flatten(&pathdata::parse("M0 0L10 0L10 10").expect("valid path"))
    }

    #[test]
    fn a_polyline_keeps_its_length() {
        assert!((length(&straight()) - 20.0).abs() < 1e-4);
    }

    #[test]
    fn trimming_cuts_inside_the_segment_that_runs_out() {
        let half = trim(&straight(), 0.75);
        assert_eq!(half.len(), 1);
        assert_eq!(half[0].first(), Some(&(0.0, 0.0)));
        let end = half[0].last().copied().unwrap_or_default();
        assert!((end.0 - 10.0).abs() < 1e-4 && (end.1 - 5.0).abs() < 1e-4);
    }

    #[test]
    fn nothing_is_written_at_zero_and_all_at_one() {
        assert_eq!(trim(&straight(), 0.0), Vec::<Polyline>::new());
        assert!((length(&trim(&straight(), 1.0)) - 20.0).abs() < 1e-4);
    }

    #[test]
    fn a_bezier_flattens_close_to_its_chord_for_a_straight_curve() {
        let figures = flatten(&pathdata::parse("M0 0C10 0 20 0 30 0").expect("valid path"));
        assert!((length(&figures) - 30.0).abs() < 1e-3);
    }
}
