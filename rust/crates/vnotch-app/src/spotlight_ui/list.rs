//! Selection and scroll position of the result list: which row is selected and which rows are on screen.
//!
//! Pure state with no window access, so the keyboard, wheel and pointer paths share one set of rules.

use std::ops::Range;

/// Result list state: `len` rows, `visible` of them on screen starting at `first`, one row selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct List {
    len: usize,
    selected: usize,
    first: usize,
    visible: usize,
}

impl List {
    /// An empty list that shows at most `visible` rows (at least one).
    #[must_use]
    pub const fn new(visible: usize) -> Self {
        Self {
            len: 0,
            selected: 0,
            first: 0,
            visible: if visible == 0 { 1 } else { visible },
        }
    }

    /// Number of rows.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether there are no rows.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The selected row, or `None` when the list is empty.
    #[must_use]
    pub const fn selected(&self) -> Option<usize> {
        if self.len == 0 {
            None
        } else {
            Some(self.selected)
        }
    }

    /// The rows on screen, as indices into the list.
    #[must_use]
    pub const fn range(&self) -> Range<usize> {
        let end = self.first + self.visible;
        let end = if end > self.len { self.len } else { end };
        self.first..end
    }

    /// Replaces the row count, keeping the selection and scroll inside the new list.
    pub fn set_len(&mut self, len: usize) {
        self.len = len;
        self.selected = self.selected.min(len.saturating_sub(1));
        self.clamp_first();
        self.ensure_visible();
    }

    /// Selects the first row and scrolls to the top (a new query).
    pub const fn reset(&mut self) {
        self.selected = 0;
        self.first = 0;
    }

    /// Selects row `index` (clamped) and scrolls it into view.
    pub fn select(&mut self, index: usize) {
        if self.len == 0 {
            return;
        }
        self.selected = index.min(self.len - 1);
        self.ensure_visible();
    }

    /// Moves the selection by `delta` rows, stopping at the first and last row.
    pub fn step(&mut self, delta: isize) {
        let target = self.selected.saturating_add_signed(delta);
        self.select(target);
    }

    /// Moves the selection by one screenful, stopping at the first and last row.
    pub fn page(&mut self, direction: isize) {
        let rows = isize::try_from(self.visible).unwrap_or(isize::MAX);
        self.step(direction.saturating_mul(rows));
    }

    /// Selects the first row.
    pub fn select_first(&mut self) {
        self.select(0);
    }

    /// Selects the last row.
    pub fn select_last(&mut self) {
        if self.len > 0 {
            self.select(self.len - 1);
        }
    }

    /// Scrolls the rows on screen by `delta` without moving the selection (mouse wheel), clamped to the list.
    pub fn scroll(&mut self, delta: isize) {
        self.first = self.first.saturating_add_signed(delta);
        self.clamp_first();
    }

    fn clamp_first(&mut self) {
        let max_first = self.len.saturating_sub(self.visible);
        self.first = self.first.min(max_first);
    }

    fn ensure_visible(&mut self) {
        if self.selected < self.first {
            self.first = self.selected;
        } else if self.selected >= self.first + self.visible {
            self.first = self.selected + 1 - self.visible;
        }
        self.clamp_first();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(len: usize, visible: usize) -> List {
        let mut l = List::new(visible);
        l.set_len(len);
        l
    }

    #[test]
    fn empty_list_has_no_selection_and_no_rows_on_screen() {
        let l = list(0, 8);
        assert_eq!(l.selected(), None);
        assert!(l.range().is_empty());
        assert!(l.is_empty());
    }

    #[test]
    fn step_stops_at_both_ends_without_wrapping() {
        let mut l = list(3, 8);
        l.step(-1);
        assert_eq!(l.selected(), Some(0));
        l.step(5);
        assert_eq!(l.selected(), Some(2));
    }

    #[test]
    fn selection_scrolls_the_window_to_keep_it_visible() {
        let mut l = list(20, 4);
        l.select(9);
        assert_eq!(l.range(), 6..10);
        l.step(-7);
        assert_eq!(l.selected(), Some(2));
        assert_eq!(l.range(), 2..6);
    }

    #[test]
    fn paging_moves_by_one_screen() {
        let mut l = list(20, 4);
        l.page(1);
        assert_eq!(l.selected(), Some(4));
        l.page(1);
        assert_eq!(l.selected(), Some(8));
        l.page(-1);
        assert_eq!(l.selected(), Some(4));
    }

    #[test]
    fn wheel_scrolls_without_moving_selection_and_is_clamped() {
        let mut l = list(20, 4);
        l.scroll(100);
        assert_eq!(l.range(), 16..20);
        assert_eq!(l.selected(), Some(0));
        l.scroll(-100);
        assert_eq!(l.range(), 0..4);
    }

    #[test]
    fn shrinking_the_list_keeps_selection_in_range() {
        let mut l = list(10, 4);
        l.select(9);
        l.set_len(3);
        assert_eq!(l.selected(), Some(2));
        assert_eq!(l.range(), 0..3);
    }

    #[test]
    fn home_and_end_jump_to_the_ends() {
        let mut l = list(12, 3);
        l.select_last();
        assert_eq!(l.selected(), Some(11));
        assert_eq!(l.range(), 9..12);
        l.select_first();
        assert_eq!(l.selected(), Some(0));
        assert_eq!(l.range(), 0..3);
    }

    #[test]
    fn reset_selects_first_row_at_top() {
        let mut l = list(12, 3);
        l.select(10);
        l.reset();
        assert_eq!(l.selected(), Some(0));
        assert_eq!(l.range(), 0..3);
    }
}
