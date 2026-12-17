//! The layout facts Rust owns: how many rows are on screen for a result count, and how tall the list is. Everything
//! else (offsets, hit areas) is laid out in `ui/spotlight/spotlight.slint`.

/// Height of one result row in DIPs, margins included; `Metrics.row-h` in `spotlight.slint`.
pub const ROW_H: f32 = 58.0;
/// Width of the panel and height of its search row in DIPs; `Metrics.width` and `Metrics.search-h` in `spotlight.slint`.
pub const PANEL_W: f32 = 720.0;
pub const SEARCH_H: f32 = 64.0;
/// The quick actions panel: its header, the separator under it and one action row, `Metrics.actions-*` in
/// `spotlight.slint`, and the room under the last row.
pub const ACTIONS_HEADER_H: f32 = 52.0;
pub const ACTIONS_SEP_H: f32 = 7.0;
pub const ACTION_ROW_H: f32 = 34.0;
pub const ACTIONS_BOTTOM: f32 = 2.0;
/// Height of the empty-state panel (no results, searching) in DIPs; `Metrics.empty-h` in `spotlight.slint`.
pub const EMPTY_H: f32 = 112.0;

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

/// Height of the list for `rows` result rows on screen; with none, the empty-state panel when `empty_state` is set
/// and nothing otherwise.
#[must_use]
pub fn list_height(rows: usize, empty_state: bool) -> f32 {
    if rows > 0 {
        ROW_H * rows as f32
    } else if empty_state {
        EMPTY_H
    } else {
        0.0
    }
}

/// Height of the quick actions panel for `rows` actions.
#[must_use]
pub fn actions_height(rows: usize) -> f32 {
    ACTIONS_HEADER_H + ACTIONS_SEP_H + ACTION_ROW_H * rows as f32 + ACTIONS_BOTTOM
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
    fn the_actions_panel_is_its_header_its_separator_and_its_rows() {
        assert!((actions_height(5) - (52.0 + 7.0 + 170.0 + 2.0)).abs() < f32::EPSILON);
    }

    #[test]
    fn list_height_is_rows_then_the_empty_panel_then_nothing() {
        assert!((list_height(4, false) - 232.0).abs() < f32::EPSILON);
        assert!((list_height(0, true) - EMPTY_H).abs() < f32::EPSILON);
        assert!(list_height(0, false).abs() < f32::EPSILON);
    }
}
