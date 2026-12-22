//! The dashed outline of the drop tile as path commands. Slint strokes have no dash pattern, so the dashes of the old
//! native stroke (6 on and 4 off, as the board's dashed outline) are cut out of the rounded rectangle here.

use std::f32::consts::FRAC_PI_2;
use std::fmt::Write;

const HEIGHT: f32 = 144.0;
const RADIUS: f32 = 14.0;

fn tile(width: f32) -> Shape {
    Shape {
        width,
        height: HEIGHT,
        radius: RADIUS,
    }
}
/// The stroke width.
const STROKE: f32 = 1.0;
/// Dash and gap lengths in DIPs.
const ON: f32 = 6.0;
const OFF: f32 = 4.0;
/// Longest straight piece of a dash outline.
const STEP: f32 = 1.5;

/// A rounded rectangle.
#[derive(Debug, Clone, Copy)]
struct Shape {
    width: f32,
    height: f32,
    radius: f32,
}

impl Shape {
    /// The shape inset by `inset` on every side, with the same corner radius (a stroke drawn inside its box).
    fn inset(self, inset: f32) -> Self {
        Self {
            width: self.width - 2.0 * inset,
            height: self.height - 2.0 * inset,
            radius: self.radius,
        }
    }

    /// The lengths of the eight pieces of the outline, clockwise from the end of the top-left corner: a side, a corner,
    /// a side, a corner, and so on.
    fn pieces(self) -> [f32; 8] {
        let top = self.width - 2.0 * self.radius;
        let side = self.height - 2.0 * self.radius;
        let corner = FRAC_PI_2 * self.radius;
        [top, corner, side, corner, top, corner, side, corner]
    }
}

/// The drop tile's outline, stroked inside its `width` x [`HEIGHT`] box.
pub(super) fn drop_tile(width: f32) -> String {
    dashed_rounded_rect(tile(width), STROKE / 2.0, (ON, OFF))
}

/// The point `distance` along the outline of `shape`, going clockwise from the end of the top-left corner.
#[allow(clippy::too_many_lines, reason = "one arm per piece of the outline")]
fn point_at(distance: f32, shape: Shape) -> (f32, f32) {
    let Shape {
        width,
        height,
        radius,
    } = shape;
    let lengths = shape.pieces();
    let mut rest = distance.rem_euclid(lengths.iter().sum::<f32>());
    let mut index = 0;
    while index < 7 && rest > lengths[index] {
        rest -= lengths[index];
        index += 1;
    }
    let along = rest / lengths[index].max(f32::EPSILON);
    let (top, side) = (width - 2.0 * radius, height - 2.0 * radius);
    let angle = |quarter: f32| (quarter + along) * FRAC_PI_2;
    match index {
        0 => (radius + along * top, 0.0),
        1 => (
            width - radius + radius * angle(-1.0).cos(),
            radius + radius * angle(-1.0).sin(),
        ),
        2 => (width, radius + along * side),
        3 => (
            width - radius + radius * angle(0.0).cos(),
            height - radius + radius * angle(0.0).sin(),
        ),
        4 => (width - radius - along * top, height),
        5 => (
            radius + radius * angle(1.0).cos(),
            height - radius + radius * angle(1.0).sin(),
        ),
        6 => (0.0, height - radius - along * side),
        _ => (
            radius + radius * angle(2.0).cos(),
            radius + radius * angle(2.0).sin(),
        ),
    }
}

/// Path commands of the dashes of `shape`, inset by `inset` on every side.
fn dashed_rounded_rect(shape: Shape, inset: f32, (on, off): (f32, f32)) -> String {
    let inner = shape.inset(inset);
    let total: f32 = inner.pieces().iter().sum();
    let mut out = String::new();
    let mut start = 0.0;
    while start < total {
        let end = (start + on).min(total);
        let pieces = ((end - start) / STEP).ceil().max(1.0) as u32;
        for k in 0..=pieces {
            let distance = start + (end - start) * k as f32 / pieces as f32;
            let (x, y) = point_at(distance, inner);
            let command = if k == 0 { 'M' } else { 'L' };
            let _ = write!(out, "{command} {:.2} {:.2} ", x + inset, y + inset);
        }
        start += on + off;
    }
    out.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(path: &str) -> Vec<f32> {
        path.split_whitespace()
            .filter_map(|t| t.parse().ok())
            .collect()
    }

    #[test]
    fn the_outline_is_cut_into_dashes_of_the_old_pattern() {
        for width in [136.0, 580.0] {
            let path = drop_tile(width);
            let total: f32 = tile(width).inset(STROKE / 2.0).pieces().iter().sum();
            let dashes = (total / (ON + OFF)).ceil() as usize;
            assert_eq!(path.matches('M').count(), dashes);
            assert!(path.starts_with("M "));
        }
    }

    #[test]
    fn every_point_lies_on_the_tile_inside_its_stroke() {
        for width in [136.0, 580.0] {
            let path = drop_tile(width);
            let n = numbers(&path);
            assert!(n.len() > 100 && n.len().is_multiple_of(2));
            for pair in n.chunks(2) {
                assert!((STROKE / 2.0 - 0.01..=width - STROKE / 2.0 + 0.01).contains(&pair[0]));
                assert!((STROKE / 2.0 - 0.01..=HEIGHT - STROKE / 2.0 + 0.01).contains(&pair[1]));
            }
        }
    }

    #[test]
    fn a_dash_keeps_its_length() {
        let square = Shape {
            width: 100.0,
            height: 100.0,
            radius: 10.0,
        };
        let path = dashed_rounded_rect(square, 0.0, (6.0, 4.0));
        let first: Vec<&str> = path.split('M').nth(1).unwrap_or("").split('L').collect();
        let points: Vec<(f32, f32)> = first
            .iter()
            .map(|p| {
                let v = numbers(p);
                (v[0], v[1])
            })
            .collect();
        let length: f32 = points
            .windows(2)
            .map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt())
            .sum();
        assert!((length - 6.0).abs() < 0.1, "dash length {length}");
    }
}
