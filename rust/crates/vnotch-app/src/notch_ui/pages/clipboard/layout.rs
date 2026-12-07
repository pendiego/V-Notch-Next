//! The pure parts of the Clipboard page's layout and wiring: how the category check boxes wrap, how the card menu fits
//! the notch, which button a numbered `ClipboardBridge.button` is, and the pixel order of a thumbnail.

use crate::widgets::clipboard_page::slint_api::{Button, Focus};

/// Width of a check box cell beyond its text: the box, its margins and the label's gap (`draw_groups`).
const CELL_EXTRA: f32 = 46.0;
/// Height of a check box row.
const CELL_HEIGHT: f32 = 38.0;
/// Widest line of check boxes (`MaxWidth="450"`).
const ROW_WIDTH: f32 = 450.0;
/// The content area of a panel: top and height (`panels::CONTENT`).
const CONTENT_TOP: f32 = 106.0;
const CONTENT_HEIGHT: f32 = 96.0;
const PAGE_CENTER: f32 = 310.0;
/// Width of one character of the 13 DIP bold label, as the old `ellipsize` assumed (0.56 of the size).
const CHAR_WIDTH: f32 = 13.0 * 0.56;

/// Where one check box goes, in page DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Cell {
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

/// Wraps check boxes for labels of `chars` characters into rows no wider than 450 DIPs, centres each block and puts the
/// rows in the middle of the panel's content area (`draw_groups`). The width of a label is estimated: Slint cannot be
/// asked before it draws.
pub(super) fn group_cells(chars: &[usize]) -> Vec<Cell> {
    let widths: Vec<f32> = chars
        .iter()
        .map(|n| *n as f32 * CHAR_WIDTH + CELL_EXTRA)
        .collect();
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut used = 0.0;
    for (index, width) in widths.iter().enumerate() {
        if rows.is_empty() || used + width > ROW_WIDTH {
            rows.push(Vec::new());
            used = 0.0;
        }
        used += width;
        if let Some(row) = rows.last_mut() {
            row.push(index);
        }
    }
    let block = rows
        .iter()
        .map(|row| row.iter().map(|i| widths[*i]).sum::<f32>())
        .fold(0.0, f32::max);
    let top = CONTENT_TOP + (CONTENT_HEIGHT - rows.len() as f32 * CELL_HEIGHT) / 2.0;
    let mut cells = Vec::with_capacity(widths.len());
    for (r, row) in rows.iter().enumerate() {
        let mut x = PAGE_CENTER - block / 2.0;
        for &index in row {
            cells.push(Cell {
                index,
                x,
                y: top + r as f32 * CELL_HEIGHT,
                width: widths[index],
            });
            x += widths[index];
        }
    }
    cells
}

/// Height of the card menu's rows and its top, for a menu of `items` commands and `separators` separators. The old
/// menu was a window that hung below the notch; inside the 302 DIP page, below the 36 DIP navigation row the shell
/// draws over the page, it must fit, so its rows shrink (to 20 DIPs at the least) when 34 DIPs each would not.
pub(super) fn menu_geometry(items: usize, separators: usize) -> (f32, f32) {
    const PAD: f32 = 5.0;
    const SEPARATOR: f32 = 11.0;
    const ROW: f32 = 34.0;
    const NAV_BOTTOM: f32 = 36.0;
    const ROOM: f32 = 302.0 - NAV_BOTTOM - 3.0;
    const CARD_TOP: f32 = 100.0;
    let fixed = 2.0 * PAD + separators as f32 * SEPARATOR;
    let row = if items == 0 {
        ROW
    } else {
        ((ROOM - fixed) / items as f32).clamp(20.0, ROW)
    };
    let height = fixed + items as f32 * row;
    (row, CARD_TOP.min(302.0 - height - 3.0).max(NAV_BOTTOM))
}

/// The button a numbered `ClipboardBridge.button` press stands for.
pub(super) fn button_for(code: i32) -> Option<Button> {
    Some(match code {
        0 => Button::ConfirmCancel,
        1 => Button::ConfirmYes,
        2 => Button::LabelCancel,
        3 => Button::LabelSave,
        4 => Button::DetailReveal,
        5 => Button::DetailCopy,
        6 => Button::DetailClose,
        7 => Button::Approve,
        8 => Button::Skip,
        9 => Button::Unlock,
        10 => Button::PinBack,
        11 => Button::ForgotPin,
        12 => Button::ResetConfirm,
        _ => return None,
    })
}

/// The field a numbered focus stands for (`ClipboardBridge.focus`).
pub(super) const fn focus_from(index: i32) -> Focus {
    match index {
        1 => Focus::Search,
        2 => Focus::Label,
        3 => Focus::Pin,
        4 => Focus::Reset,
        _ => Focus::None,
    }
}

/// The number `ClipboardBridge.focus` uses for `focus`.
pub(super) const fn focus_index(focus: Focus) -> i32 {
    match focus {
        Focus::None => 0,
        Focus::Search => 1,
        Focus::Label => 2,
        Focus::Pin => 3,
        Focus::Reset => 4,
    }
}

/// Premultiplied BGRA pixels as RGBA, which is what Slint images take.
pub(super) fn bgra_to_rgba(pixels: &[u8]) -> Vec<u8> {
    let mut out = pixels.to_vec();
    for px in out.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_groups_share_one_centred_row() {
        let cells = group_cells(&[4, 6, 5]);
        assert_eq!(cells.len(), 3);
        assert!(
            cells
                .iter()
                .all(|c| (c.y - cells[0].y).abs() < f32::EPSILON)
        );
        let left = cells[0].x;
        let right = cells[2].x + cells[2].width;
        assert!((f32::midpoint(left, right) - PAGE_CENTER).abs() < 0.01);
        // One row is centred in the 96 DIP content area.
        assert!((cells[0].y - (CONTENT_TOP + (CONTENT_HEIGHT - CELL_HEIGHT) / 2.0)).abs() < 0.01);
    }

    #[test]
    fn many_groups_wrap_before_450_dips() {
        let cells = group_cells(&[10; 12]);
        let mut rows: Vec<Vec<&Cell>> = Vec::new();
        for c in &cells {
            match rows.last_mut() {
                Some(row) if (row[0].y - c.y).abs() < f32::EPSILON => row.push(c),
                _ => rows.push(vec![c]),
            }
        }
        assert!(rows.len() > 1);
        for row in rows {
            assert!(row.iter().map(|c| c.width).sum::<f32>() <= ROW_WIDTH);
        }
    }

    #[test]
    fn no_groups_lay_out_nothing() {
        assert_eq!(group_cells(&[]), Vec::<Cell>::new());
    }

    #[test]
    fn a_short_menu_keeps_the_old_row_height_beside_the_card() {
        let (row, top) = menu_geometry(3, 1);
        assert!((row - 34.0).abs() < f32::EPSILON);
        assert!((top - 100.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_long_menu_shrinks_its_rows_to_fit_the_notch() {
        for (items, seps) in [(9, 2), (10, 2), (6, 2)] {
            let (row, top) = menu_geometry(items, seps);
            let height = 10.0 + seps as f32 * 11.0 + items as f32 * row;
            assert!(
                top >= 36.0 && top + height <= 302.0,
                "{items} rows: {top}+{height}"
            );
            assert!(row >= 20.0);
        }
        assert!(menu_geometry(9, 2).0 < 34.0);
    }

    #[test]
    fn every_numbered_button_maps_and_others_do_not() {
        for code in 0..=12 {
            assert!(button_for(code).is_some(), "button {code}");
        }
        assert!(button_for(13).is_none() && button_for(-1).is_none());
    }

    #[test]
    fn focus_numbers_round_trip() {
        for focus in [
            Focus::None,
            Focus::Search,
            Focus::Label,
            Focus::Pin,
            Focus::Reset,
        ] {
            assert_eq!(focus_from(focus_index(focus)), focus);
        }
    }

    #[test]
    fn thumbnail_pixels_swap_red_and_blue() {
        assert_eq!(
            bgra_to_rgba(&[1, 2, 3, 4, 5, 6, 7, 8]),
            [3, 2, 1, 4, 7, 6, 5, 8]
        );
    }
}
