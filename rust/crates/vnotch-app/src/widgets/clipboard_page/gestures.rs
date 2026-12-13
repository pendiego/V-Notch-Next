//! Pointer gestures and keys of the Clipboard page: dragging the chip row to scroll it, dragging
//! cards out to other apps, hover, the wheel and keyboard shortcuts.

use vnotch_core::clipboard::model::EntryId;
use vnotch_core::clipboard::tray_ui::category_overscroll;

#[cfg(windows)]
use super::super::input::{Key, KeyboardRequest};
use super::actions::modifiers;
use super::layout::{self, CARD_WHEEL, CHIP_WHEEL};
use super::selection::Step;
use super::{ClipboardPage, Dialog, Focus, Panel};

impl ClipboardPage {
    /// Scrolls the chip row to `requested`; past either end the row stretches elastically.
    pub(super) fn drag_chips(&self, requested: f32) {
        let mut st = self.state.borrow_mut();
        let scroll = &mut st.chip_scroll;
        let clamped = requested.clamp(0.0, scroll.max);
        scroll.jump(clamped);
        scroll.elastic = category_overscroll(f64::from(requested - clamped), false) as f32;
        scroll.last = Some(std::time::Instant::now());
    }

    /// Scrolls what is under `(x, y)` by `steps` wheel notches (positive is up). Returns whether the
    /// wheel landed on the page.
    pub fn wheel(&self, x: f32, y: f32, steps: f32) -> bool {
        let mut st = self.state.borrow_mut();
        if st.dialog.is_some() {
            return true;
        }
        if let Some(Panel::Details { scroll, .. }) = st.panel.as_mut()
            && layout::inside(layout::ZONE, x, y)
        {
            *scroll = (*scroll - steps * 40.0).max(0.0);
            return true;
        }
        if layout::inside(layout::CHIP_ROW, x, y) {
            st.chip_scroll.nudge(-steps * CHIP_WHEEL);
            return true;
        }
        if layout::inside(layout::ZONE, x, y) && st.panel.is_none() {
            st.card_scroll.nudge(-steps * CARD_WHEEL);
            return true;
        }
        false
    }

    /// Card shortcuts (`Cards_KeyDown`, `Tray_PreviewKeyDown`): Ctrl+A, Enter and Ctrl+C, Delete,
    /// and list navigation with the arrows, Home and End.
    pub(super) fn card_key(&self, key: Key) -> bool {
        {
            let st = self.state.borrow();
            if st.dialog.is_some() {
                return key == Key::Enter && self.dialog_enter();
            }
        }
        match key {
            Key::SelectAll => self.select_all(),
            Key::Enter | Key::Copy => self.copy_ids(self.selected_ids()),
            Key::Delete => self.delete_selection(),
            Key::Left | Key::Up => self.step(Step::Prev),
            Key::Right | Key::Down => self.step(Step::Next),
            Key::Home => self.step(Step::First),
            Key::End => self.step(Step::Last),
            Key::Char(_) | Key::Backspace | Key::Escape | Key::Cut => return false,
        }
        true
    }

    fn dialog_enter(&self) -> bool {
        let label = matches!(self.state.borrow().dialog, Some(Dialog::Label { .. }));
        if label {
            self.save_label();
        }
        true
    }

    fn selected_ids(&self) -> Vec<EntryId> {
        let st = self.state.borrow();
        st.sel.ordered(&st.card_ids())
    }

    /// Moves the keyboard focus and scrolls it into view.
    fn step(&self, step: Step) {
        let mut st = self.state.borrow_mut();
        if st.panel.is_some() {
            return;
        }
        let ids = st.card_ids();
        let Some(target) = st.sel.step(&ids, step, modifiers()) else {
            return;
        };
        let Some(index) = ids.iter().position(|id| *id == target) else {
            return;
        };
        let left = layout::card_left(index, 0.0);
        let scroll = &mut st.card_scroll;
        if left - layout::CARD_LEFT < scroll.target {
            scroll.nudge(left - layout::CARD_LEFT - scroll.target);
        } else if left + layout::CARD_WIDTH + layout::CARD_LEFT > scroll.target + layout::PAGE_WIDTH
        {
            let over = left + layout::CARD_WIDTH + layout::CARD_LEFT - layout::PAGE_WIDTH;
            scroll.nudge(over - scroll.target);
        }
    }

    /// Escape closes, in order, the label editor, the delete dialog, a panel, the
    /// approval prompt and the search text; otherwise it collapses the notch (`TryDismissOverlay`).
    pub(super) fn escape(&self) -> bool {
        let mut st = self.state.borrow_mut();
        if st.dialog.is_some() {
            drop(st);
            self.dismiss_dialog();
            return true;
        }
        if st.panel.take().is_some() {
            if st.focus == Focus::Reset {
                st.focus = Focus::Pin;
            }
            return true;
        }
        if st.approvals.pop_front().is_some() {
            return true;
        }
        if !st.query.is_empty() {
            st.query.clear();
            st.sel.clear();
            st.search_due = Some(std::time::Instant::now());
            return true;
        }
        st.focus = Focus::None;
        drop(st);
        self.keyboard.set(Some(KeyboardRequest::Release));
        self.collapse.set(true);
        true
    }
}
