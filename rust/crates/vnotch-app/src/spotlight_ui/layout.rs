//! The layout facts Rust owns: how many rows are on screen for a result count, and how tall the list is with its group
//! headers. Everything else (offsets, hit areas) is laid out in `ui/spotlight/spotlight.slint`.

/// Height of one result row in DIPs; `Metrics.row-h` in `spotlight.slint`.
pub const ROW_H: f32 = 46.0;
/// Height of a group header in DIPs; `Metrics.head-h` in `spotlight.slint`.
pub const HEAD_H: f32 = 22.0;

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

/// Height of the list for `headers` group headers and `rows` result rows on screen (one row's height when empty).
#[must_use]
pub fn list_height(headers: usize, rows: usize) -> f32 {
    HEAD_H * headers as f32 + ROW_H * rows.max(1) as f32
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
    fn list_height_adds_headers_and_keeps_a_row_for_the_empty_message() {
        assert!((list_height(0, 0) - 46.0).abs() < f32::EPSILON);
        assert!((list_height(3, 4) - (66.0 + 184.0)).abs() < f32::EPSILON);
    }
}
