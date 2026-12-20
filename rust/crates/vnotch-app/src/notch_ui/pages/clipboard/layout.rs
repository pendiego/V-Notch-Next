//! The pure parts of the Clipboard page's layout and wiring: how the category check boxes wrap, how the card menu fits
//! the notch, which button a numbered `ClipboardBridge.button` is, and the pixel order of a thumbnail.

use crate::widgets::clipboard_page::slint_api::{Button, Focus};

/// Width of a check box cell beyond its text: the box, the label's gap and the cell's right margin (`clip_groups`).
const CELL_EXTRA: f32 = 46.0;
/// The gap between two cells of a row.
const CELL_GAP: f32 = 4.0;
/// Where the rows start and the widest a row may be (the sheet's 16 DIP padding on a 596 DIP panel at x 12).
const LEFT: f32 = 28.0;
/// Height of a check box row.
const CELL_HEIGHT: f32 = 38.0;
const ROW_WIDTH: f32 = 564.0;
/// The content area of a panel: top and height (`panels::CONTENT`).
const CONTENT_TOP: f32 = 132.0;
/// Width of one character of the 12.5 DIP label (about half its size in Segoe UI).
const CHAR_WIDTH: f32 = 12.5 * 0.52;

/// Where one check box goes, in page DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Cell {
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

/// Wraps check boxes for labels of `chars` characters into rows no wider than the sheet allows, left aligned from its
/// padding and top aligned in the panel's content area (`clip_groups`). The width of a label is estimated: Slint cannot
/// be asked before it draws.
pub(super) fn group_cells(chars: &[usize]) -> Vec<Cell> {
    let mut cells = Vec::with_capacity(chars.len());
    let (mut x, mut row) = (0.0, 0_u32);
    for (index, n) in chars.iter().enumerate() {
        let width =
            *n as f32 * CHAR_WIDTH * crate::theme::look().text_scale + CELL_EXTRA;
        if x > 0.0 && x + width > ROW_WIDTH {
            x = 0.0;
            row += 1;
        }
        cells.push(Cell {
            index,
            x: LEFT + x,
            y: CONTENT_TOP + row as f32 * CELL_HEIGHT,
            width,
        });
        x += width + CELL_GAP;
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
    const CARD_TOP: f32 = 126.0;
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
    fn a_few_groups_share_one_left_aligned_row() {
        let cells = group_cells(&[4, 6, 5]);
        assert_eq!(cells.len(), 3);
        assert!(
            cells
                .iter()
                .all(|c| (c.y - CONTENT_TOP).abs() < f32::EPSILON)
        );
        assert!((cells[0].x - LEFT).abs() < f32::EPSILON);
        assert!((cells[1].x - (cells[0].x + cells[0].width + CELL_GAP)).abs() < 0.01);
    }

    #[test]
    fn many_groups_wrap_before_the_sheet_edge() {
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
            let last = row[row.len() - 1];
            assert!(last.x + last.width - LEFT <= ROW_WIDTH);
            assert!((row[0].x - LEFT).abs() < f32::EPSILON);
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
        assert!((top - 126.0).abs() < f32::EPSILON);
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
