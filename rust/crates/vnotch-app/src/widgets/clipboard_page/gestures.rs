//! Pointer gestures and keys of the Clipboard page: dragging the chip row to scroll it, dragging
//! cards out to other apps, hover, the wheel and keyboard shortcuts.

use vnotch_core::clipboard::model::EntryId;
use vnotch_core::clipboard::tray_ui::category_overscroll;

#[cfg(windows)]
use super::super::Shell;
use super::super::input::{Drag, Key, KeyboardRequest};
use super::actions::modifiers;
use super::field::Field;
use super::layout::{self, CARD_WHEEL, CHIP_WHEEL, Hit};
#[cfg(windows)]
use super::layout::DRAG_THRESHOLD;
use super::selection::Step;
use super::{ClipboardPage, Dialog, Focus, Panel};

/// A press on the chip row: once it moves it scrolls the row with an elastic edge
/// (`Category_PointerMove`); otherwise the release clicks the chip.
pub struct ChipDrag {
    start_x: f32,
    start_offset: f32,
    moved: bool,
}

impl Drag for ChipDrag {
    #[cfg(windows)]
    fn update(&mut self, shell: &Shell, x: f32, _y: f32) -> bool {
        let dx = x - self.start_x;
        if !self.moved && dx.abs() < DRAG_THRESHOLD {
            return false;
        }
        self.moved = true;
        shell.clipboard.drag_chips(self.start_offset - dx);
        true
    }

    fn clicked(&self) -> bool {
        !self.moved
    }
}

/// A press on a card: once it moves the selected cards are dragged out to other apps
/// (`Card_Move`); otherwise the release clicks the card.
pub struct CardDrag {
    id: EntryId,
    start: (f32, f32),
    moved: bool,
}

impl Drag for CardDrag {
    #[cfg(windows)]
    fn update(&mut self, shell: &Shell, x: f32, y: f32) -> bool {
        if self.moved {
            return false;
        }
        if (x - self.start.0).abs() < DRAG_THRESHOLD && (y - self.start.1).abs() < DRAG_THRESHOLD {
            return false;
        }
        self.moved = true;
        shell.clipboard.begin_drag_out(self.id);
        true
    }

    fn clicked(&self) -> bool {
        !self.moved
    }
}

impl ClipboardPage {
    /// The gesture a press at `(x, y)` starts, if it lands on the chip row or a card.
    #[must_use]
    pub fn press_drag(&self, x: f32, y: f32) -> Option<Box<dyn Drag>> {
        if self.menu_popup.borrow().is_open() {
            return None;
        }
        {
            let st = self.state.borrow();
            if st.dialog.is_some() || st.panel.is_some() {
                return None;
            }
        }
        match self.hit_at(x, y) {
            Some(Hit::Card(id)) => Some(Box::new(CardDrag {
                id,
                start: (x, y),
                moved: false,
            })),
            Some(Hit::Chip(_)) => Some(Box::new(ChipDrag {
                start_x: x,
                start_offset: self.state.borrow().chip_scroll.pos,
                moved: false,
            })),
            _ if layout::inside(layout::CHIP_ROW, x, y) => Some(Box::new(ChipDrag {
                start_x: x,
                start_offset: self.state.borrow().chip_scroll.pos,
                moved: false,
            })),
            _ => None,
        }
    }

    /// Scrolls the chip row to `requested`; past either end the row stretches elastically.
    pub(super) fn drag_chips(&self, requested: f32) {
        let mut st = self.state.borrow_mut();
        let scroll = &mut st.chip_scroll;
        let clamped = requested.clamp(0.0, scroll.max);
        scroll.jump(clamped);
        scroll.elastic = category_overscroll(f64::from(requested - clamped), false) as f32;
        scroll.last = Some(std::time::Instant::now());
    }

    /// Hover at `(x, y)`; returns whether the hovered item changed.
    pub fn hover(&self, x: f32, y: f32) -> bool {
        let hit = self.hit_at(x, y);
        let mut st = self.state.borrow_mut();
        if st.hover == hit {
            return false;
        }
        st.hover = hit;
        true
    }

    /// The pointer left the notch; returns whether something was hovered.
    pub fn leave(&self) -> bool {
        self.state.borrow_mut().hover.take().is_some()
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
        self.menu_popup.borrow().close();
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

    /// The notch lost focus: typing ends, and the keyboard goes back to the other apps.
    pub fn focus_lost(&self) {
        self.state.borrow_mut().focus = Focus::None;
    }

    /// Applies a key the notch forwarded; returns whether the page used it.
    pub fn key(&self, key: Key) -> bool {
        let focus = self.state.borrow().focus;
        if key == Key::Escape {
            return self.escape();
        }
        match focus {
            Focus::Search => self.search_key(key),
            Focus::Label => self.label_key(key),
            Focus::Pin => self.pin_key(key),
            Focus::Reset => self.reset_key(key),
            Focus::None => self.card_key(key),
        }
    }

    fn search_key(&self, key: Key) -> bool {
        let mut st = self.state.borrow_mut();
        let changed = match key {
            Key::Char(c) => st.query.push(c),
            Key::Backspace => st.query.pop(),
            _ => return true,
        };
        if changed {
            st.sel.clear();
            st.card_scroll.jump(0.0);
            st.search_due = Some(std::time::Instant::now() + super::SEARCH_DELAY);
        }
        true
    }

    fn edit(field: &mut Field, key: Key) -> bool {
        match key {
            Key::Char(c) => field.push(c),
            Key::Backspace => field.pop(),
            _ => false,
        }
    }

    fn label_key(&self, key: Key) -> bool {
        if key == Key::Enter {
            self.save_label();
            return true;
        }
        let mut st = self.state.borrow_mut();
        if let Some(Dialog::Label { name, error, .. }) = st.dialog.as_mut()
            && Self::edit(name, key)
        {
            *error = None;
        }
        true
    }

    fn pin_key(&self, key: Key) -> bool {
        if key == Key::Enter {
            self.submit_pin();
            return true;
        }
        let mut st = self.state.borrow_mut();
        if st.category != "Personal" || self.feed.is_unlocked() {
            st.focus = Focus::None;
            drop(st);
            return self.card_key(key);
        }
        Self::edit(&mut st.lock.pin, key);
        true
    }

    fn reset_key(&self, key: Key) -> bool {
        if key == Key::Enter {
            self.reset_personal();
            return true;
        }
        let mut st = self.state.borrow_mut();
        if let Some(Panel::Reset { confirm, .. }) = st.panel.as_mut() {
            Self::edit(confirm, key);
        }
        true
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

    /// Escape closes, in order, the menu, the label editor, the delete dialog, a panel, the
    /// approval prompt and the search text; otherwise it collapses the notch (`TryDismissOverlay`).
    pub(super) fn escape(&self) -> bool {
        if self.menu_popup.borrow().is_open() {
            self.menu_popup.borrow().close();
            return true;
        }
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
