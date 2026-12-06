//! Geometry of the command bar in DIPs (device-independent pixels): panel size, the search row, result rows, the
//! confirmation strip and the wavy edge, plus pointer hit tests and the DPI conversion to device pixels.
//!
//! The window is sized for the largest list. [`panel_height`] gives the part that is drawn and clipped to for the
//! rows on screen.

/// Panel width in DIPs.
pub const WIDTH: f32 = 720.0;
/// Corner radius of the panel in DIPs.
pub const CORNER: f32 = 28.0;
/// Horizontal inset of the search row's content in DIPs.
pub const PAD_X: f32 = 18.0;
/// Height of the search row in DIPs.
pub const SEARCH_H: f32 = 60.0;
/// Left edge of the search text: after the magnifier.
pub const FIELD_X: f32 = PAD_X + 16.0 + 12.0;
/// Gap between the search text and the shortcut chip in DIPs.
pub const CHIP_GAP: f32 = 12.0;
/// Height of the shortcut chip in DIPs.
pub const CHIP_H: f32 = 24.0;
/// Space above and below the rows inside the list in DIPs.
pub const LIST_PAD: f32 = 6.0;
/// Height of one result row in DIPs.
pub const ROW_H: f32 = 46.0;
/// Inset of a result row from the panel edges in DIPs.
pub const ROW_INSET: f32 = 10.0;
/// Corner radius of the selected row in DIPs.
pub const ROW_RADIUS: f32 = 14.0;
/// Padding inside a row before its icon, and after its last item, in DIPs.
pub const ROW_PAD: f32 = 14.0;
/// Edge of a row's leading icon in DIPs.
pub const ICON: f32 = 18.0;
/// Gap between the icon and the title in DIPs.
pub const ICON_GAP: f32 = 12.0;
/// Most rows on screen at once; more scroll.
pub const MAX_VISIBLE: usize = 8;
/// Height of the strip under the list that shows the confirmation or a message, in DIPs.
pub const STRIP_H: f32 = 28.0;
/// Height of the wavy edge at the bottom of the panel, in DIPs.
pub const WAVE_H: f32 = 12.0;
/// Horizontal inset of the wavy edge in DIPs.
pub const WAVE_INSET: f32 = 60.0;
/// Scale at the start of the open animation; the panel grows to 1.0.
pub const OPEN_SCALE_FROM: f32 = 0.96;

/// The Windows default DPI, which a scale of 1.0 means.
#[cfg(test)]
const BASE_DPI: u32 = 96;

/// Rows shown for `rows` results: at least one, so an empty list keeps its message row, and at most [`MAX_VISIBLE`].
#[must_use]
pub const fn visible_slots(rows: usize) -> usize {
    if rows == 0 {
        1
    } else if rows > MAX_VISIBLE {
        MAX_VISIBLE
    } else {
        rows
    }
}

/// Height of the panel drawn with `slots` rows on screen.
#[must_use]
pub const fn panel_height(slots: usize) -> f32 {
    list_bottom(slots) + STRIP_H + WAVE_H
}

/// Height of the largest panel: the window's height.
#[must_use]
pub const fn max_height() -> f32 {
    panel_height(MAX_VISIBLE)
}

/// Top of the first row: under the search row and the list's top padding.
#[must_use]
pub const fn rows_top() -> f32 {
    SEARCH_H + LIST_PAD
}

/// Bottom of the list with `slots` rows on screen.
#[must_use]
pub const fn list_bottom(slots: usize) -> f32 {
    rows_top() + ROW_H * slots as f32 + LIST_PAD
}

/// `rect` of row `slot` (on-screen position) as `(left, top, width, height)` in DIPs.
#[must_use]
pub fn row_rect(slot: usize) -> (f32, f32, f32, f32) {
    (
        ROW_INSET,
        rows_top() + ROW_H * slot as f32,
        WIDTH - 2.0 * ROW_INSET,
        ROW_H,
    )
}

/// `rect` of the strip under the list with `slots` rows on screen.
#[must_use]
pub fn strip_rect(slots: usize) -> (f32, f32, f32, f32) {
    (0.0, list_bottom(slots), WIDTH, STRIP_H)
}

/// The on-screen row slot under `y` (DIPs), or `None` above the rows, below them, or past `slots`.
#[must_use]
pub fn row_at(y: f32, slots: usize) -> Option<usize> {
    let offset = y - rows_top();
    if offset < 0.0 {
        return None;
    }
    let slot = (offset / ROW_H) as usize;
    (slot < slots).then_some(slot)
}

/// Width of the search text for a chip `chip_w` DIPs wide (`0` when there is no chip).
#[must_use]
pub fn field_width(chip_w: f32) -> f32 {
    let reserved = if chip_w > 0.0 { chip_w + CHIP_GAP } else { 0.0 };
    (WIDTH - FIELD_X - PAD_X - reserved).max(0.0)
}

/// `rect` of the shortcut chip, right-aligned in the search row.
#[must_use]
pub fn chip_rect(chip_w: f32) -> (f32, f32, f32, f32) {
    (
        WIDTH - PAD_X - chip_w,
        (SEARCH_H - CHIP_H) / 2.0,
        chip_w,
        CHIP_H,
    )
}

/// Horizontal scroll of the search text that keeps the caret (at `caret_x` DIPs in the unscrolled text) in a field
/// `field_w` wide.
#[must_use]
pub fn scroll_for_caret(caret_x: f32, scroll_x: f32, field_w: f32) -> f32 {
    let scroll = if caret_x - scroll_x > field_w {
        caret_x - field_w
    } else if caret_x < scroll_x {
        caret_x
    } else {
        scroll_x
    };
    scroll.max(0.0)
}

/// The device scale of a monitor with `dpi` (`1.0` at 96 DPI).
#[must_use]
#[cfg(test)]
pub fn scale_for_dpi(dpi: u32) -> f32 {
    dpi.max(1) as f32 / BASE_DPI as f32
}

/// A DIP length in device pixels at `scale`, rounded to the nearest pixel.
#[must_use]
#[cfg(test)]
pub fn to_px(dip: f32, scale: f32) -> i32 {
    (dip * scale).round() as i32
}

/// Progress of the open animation (`0.0` closed, `1.0` open): the panel's alpha.
#[must_use]
pub fn open_alpha(progress: f32) -> f32 {
    progress.clamp(0.0, 1.0)
}

/// Progress of the open animation as the panel's scale.
#[must_use]
pub fn open_scale(progress: f32) -> f32 {
    OPEN_SCALE_FROM + (1.0 - OPEN_SCALE_FROM) * progress.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn visible_slots_keeps_one_row_for_empty_and_caps_at_max() {
        assert_eq!(visible_slots(0), 1);
        assert_eq!(visible_slots(3), 3);
        assert_eq!(visible_slots(40), MAX_VISIBLE);
    }

    #[test]
    fn panel_grows_with_rows_and_max_is_the_window_size() {
        assert!(panel_height(2) > panel_height(1));
        assert!(close(max_height(), panel_height(MAX_VISIBLE)));
        assert!(panel_height(1) < max_height());
    }

    #[test]
    fn row_hit_test_maps_pointer_to_visible_slot_only() {
        let top = rows_top();
        assert_eq!(row_at(top + 1.0, 3), Some(0));
        assert_eq!(row_at(top + ROW_H + 1.0, 3), Some(1));
        assert_eq!(row_at(top + ROW_H * 3.0 + 1.0, 3), None);
        assert_eq!(row_at(SEARCH_H - 1.0, 3), None);
    }

    #[test]
    fn row_rects_stack_without_gaps() {
        let (_, y0, _, h) = row_rect(0);
        let (_, y1, _, _) = row_rect(1);
        assert!(close(y0 + h, y1));
    }

    #[test]
    fn chip_sits_at_the_right_edge_and_reserves_space_for_the_field() {
        let (x, _, w, _) = chip_rect(70.0);
        assert!(close(x + w, WIDTH - PAD_X));
        assert!(close(
            field_width(70.0),
            WIDTH - FIELD_X - PAD_X - 70.0 - CHIP_GAP
        ));
        assert!(close(field_width(0.0), WIDTH - FIELD_X - PAD_X));
    }

    #[test]
    fn caret_scroll_follows_the_caret_both_ways() {
        assert!(close(scroll_for_caret(50.0, 0.0, 100.0), 0.0));
        assert!(close(scroll_for_caret(150.0, 0.0, 100.0), 50.0));
        assert!(close(scroll_for_caret(10.0, 40.0, 100.0), 10.0));
    }

    #[test]
    fn dpi_metrics_map_dips_to_whole_pixels_at_common_scales() {
        assert!(close(scale_for_dpi(144), 1.5));
        assert_eq!(to_px(ROW_H, 1.5), 69);
        assert_eq!(to_px(ROW_H, 1.0), 46);
        assert_eq!(to_px(ROW_H, 2.0), 92);
        assert!(close(scale_for_dpi(0), 1.0 / 96.0));
    }

    #[test]
    fn open_animation_runs_from_scaled_down_to_full() {
        assert!(close(open_alpha(0.0), 0.0));
        assert!(close(open_alpha(2.0), 1.0));
        assert!(close(open_scale(0.0), OPEN_SCALE_FROM));
        assert!(close(open_scale(1.0), 1.0));
    }
}
