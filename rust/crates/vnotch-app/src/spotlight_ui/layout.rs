//! The two layout facts Rust owns: how many rows are on screen for a result count, and the path of the wavy edge.
//! Everything else (sizes, offsets, hit areas) is laid out in `ui/spotlight/spotlight.slint`.

use std::f32::consts::TAU;

use crate::theme;

/// Step of the wave polyline in DIPs.
const WAVE_STEP: f32 = 2.0;

/// Rows shown for `rows` results with room for `max` on screen: at least one, so an empty list keeps its message
/// row, and at most `max`.
#[must_use]
pub const fn visible_slots(rows: usize, max: usize) -> usize {
    if rows == 0 {
        1
    } else if rows > max {
        max
    } else {
        rows
    }
}

/// SVG path of the wavy edge in a `width` by `height` DIP box: the notch's Island sine at the box's middle.
#[must_use]
pub fn wave_path(width: f32, height: f32) -> String {
    use std::fmt::Write;

    let k = TAU / theme::WAVE_LENGTH;
    let mid = height / 2.0;
    let at = |x: f32| mid - theme::WAVE_AMPLITUDE * (k * x).sin();
    let mut path = format!("M 0 {:.2}", at(0.0));
    let mut x = 0.0_f32;
    while x < width {
        x = (x + WAVE_STEP).min(width);
        // Writing to a String cannot fail.
        let _ = write!(path, " L {x:.2} {:.2}", at(x));
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_slots_keeps_one_row_for_empty_and_caps_at_max() {
        assert_eq!(visible_slots(0, 8), 1);
        assert_eq!(visible_slots(3, 8), 3);
        assert_eq!(visible_slots(40, 8), 8);
    }

    #[test]
    fn wave_starts_at_the_middle_and_ends_on_the_width() {
        let path = wave_path(600.0, 12.0);
        assert!(path.starts_with("M 0 6.00"));
        assert!(path.ends_with(&format!(
            " L 600.00 {:.2}",
            6.0 - theme::WAVE_AMPLITUDE
                * (std::f32::consts::TAU / theme::WAVE_LENGTH * 600.0).sin()
        )));
        assert_eq!(path.matches('L').count(), 300);
    }
}
