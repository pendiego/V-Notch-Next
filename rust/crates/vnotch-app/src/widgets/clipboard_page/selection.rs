//! Card selection of the Clipboard page: clicks with Ctrl/Shift (`ClipboardSelectionModel.Select`),
//! keyboard steps of an extended-selection list box, and selection kept in card order.

/// Modifier keys held during a click or key press.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    /// Ctrl.
    pub control: bool,
    /// Shift.
    pub shift: bool,
    /// Any modifier, Alt included.
    pub any: bool,
}

/// Where a keyboard step moves the focused card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The card to the left.
    Prev,
    /// The card to the right.
    Next,
    /// The first card (Home).
    First,
    /// The last card (End).
    Last,
}

/// Selected items with the click anchor and the keyboard focus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection<T> {
    selected: Vec<T>,
    anchor: Option<T>,
    focus: Option<T>,
    modified: bool,
}

impl<T> Default for Selection<T> {
    fn default() -> Self {
        Self {
            selected: Vec::new(),
            anchor: None,
            focus: None,
            modified: false,
        }
    }
}

impl<T: Copy + PartialEq> Selection<T> {
    /// Whether `item` is selected.
    pub fn contains(&self, item: T) -> bool {
        self.selected.contains(&item)
    }

    /// How many items are selected.
    pub fn len(&self) -> usize {
        self.selected.len()
    }

    /// Whether nothing is selected.
    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    /// Whether the last click extended or kept a multiple selection; such a click does not copy.
    pub const fn modified(&self) -> bool {
        self.modified
    }

    /// The selected items in the order of `items` (`SelectedCards`).
    pub fn ordered(&self, items: &[T]) -> Vec<T> {
        items
            .iter()
            .copied()
            .filter(|item| self.selected.contains(item))
            .collect()
    }

    /// Selects nothing.
    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.focus = None;
        self.modified = false;
    }

    /// Forgets items no longer in `items`.
    pub fn retain(&mut self, items: &[T]) {
        self.selected.retain(|item| items.contains(item));
        self.anchor = self.anchor.filter(|a| items.contains(a));
        self.focus = self.focus.filter(|f| items.contains(f));
    }

    /// Selects every item.
    pub fn select_all(&mut self, items: &[T]) {
        self.selected = items.to_vec();
        self.focus = self.focus.or_else(|| items.first().copied());
    }

    /// Selects only `item`, which becomes anchor and focus.
    pub fn set_single(&mut self, item: T) {
        self.selected = vec![item];
        self.anchor = Some(item);
        self.focus = Some(item);
    }

    /// Applies a click on `item` (`ClipboardSelectionModel.Select`): a plain click on an unselected
    /// item selects it alone and keeps a multiple selection otherwise; Shift adds the range from
    /// the anchor; Ctrl toggles the item.
    pub fn click(&mut self, items: &[T], item: T, mods: Mods) {
        self.focus = Some(item);
        if !mods.shift && !mods.control {
            let already = self.contains(item);
            self.modified = mods.any || self.selected.len() > 1;
            if !already {
                self.set_single(item);
                return;
            }
        }
        self.modified = mods.any || self.selected.len() > 1;
        let position = |x: T| items.iter().position(|i| *i == x);
        if mods.shift && self.anchor.is_some() {
            if let (Some(a), Some(b)) = (self.anchor.and_then(position), position(item)) {
                for &x in &items[a.min(b)..=a.max(b)] {
                    if !self.selected.contains(&x) {
                        self.selected.push(x);
                    }
                }
            }
        } else if mods.control {
            if let Some(at) = self.selected.iter().position(|s| *s == item) {
                self.selected.remove(at);
            } else {
                self.selected.push(item);
            }
        } else if !self.contains(item) {
            self.selected = vec![item];
        }
        self.anchor = Some(item);
    }

    /// Moves the keyboard focus (an extended-selection list box): a plain step selects the new
    /// item alone, Shift selects the range from the anchor, Ctrl only moves the focus. Returns the
    /// newly focused item.
    pub fn step(&mut self, items: &[T], step: Step, mods: Mods) -> Option<T> {
        let last = items.len().checked_sub(1)?;
        let current = self.focus.and_then(|f| items.iter().position(|i| *i == f));
        let index = match (step, current) {
            (Step::First, _) | (Step::Prev | Step::Next, None) => 0,
            (Step::Last, _) => last,
            (Step::Prev, Some(i)) => i.saturating_sub(1),
            (Step::Next, Some(i)) => (i + 1).min(last),
        };
        let target = items[index];
        self.focus = Some(target);
        if mods.control && !mods.shift {
            return Some(target);
        }
        if mods.shift {
            let anchor = self
                .anchor
                .and_then(|a| items.iter().position(|i| *i == a))
                .unwrap_or(index);
            self.selected = items[anchor.min(index)..=anchor.max(index)].to_vec();
            self.anchor = Some(items[anchor]);
        } else {
            self.set_single(target);
        }
        Some(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEMS: [u8; 5] = [10, 11, 12, 13, 14];
    const NONE: Mods = Mods {
        control: false,
        shift: false,
        any: false,
    };
    const CTRL: Mods = Mods {
        control: true,
        shift: false,
        any: true,
    };
    const SHIFT: Mods = Mods {
        control: false,
        shift: true,
        any: true,
    };

    #[test]
    fn plain_click_selects_one_and_keeps_a_multiple_selection() {
        let mut s = Selection::default();
        s.click(&ITEMS, 11, NONE);
        assert_eq!(s.ordered(&ITEMS), [11]);
        assert!(!s.modified());
        s.click(&ITEMS, 13, CTRL);
        assert_eq!(s.ordered(&ITEMS), [11, 13]);
        s.click(&ITEMS, 13, NONE);
        assert_eq!(
            s.ordered(&ITEMS),
            [11, 13],
            "clicking a selected card keeps the group"
        );
        assert!(s.modified(), "a click inside a group does not copy");
        s.click(&ITEMS, 10, NONE);
        assert_eq!(s.ordered(&ITEMS), [10]);
    }

    #[test]
    fn shift_adds_the_range_from_the_anchor_and_ctrl_toggles() {
        let mut s = Selection::default();
        s.click(&ITEMS, 13, NONE);
        s.click(&ITEMS, 11, SHIFT);
        assert_eq!(s.ordered(&ITEMS), [11, 12, 13]);
        s.click(&ITEMS, 12, CTRL);
        assert_eq!(s.ordered(&ITEMS), [11, 13]);
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn ordered_follows_card_order_not_click_order() {
        let mut s = Selection::default();
        s.click(&ITEMS, 14, NONE);
        s.click(&ITEMS, 10, CTRL);
        assert_eq!(s.ordered(&ITEMS), [10, 14]);
    }

    #[test]
    fn keyboard_steps_move_extend_and_clamp() {
        let mut s = Selection::default();
        assert_eq!(s.step(&ITEMS, Step::Next, NONE), Some(10));
        assert_eq!(s.step(&ITEMS, Step::Prev, NONE), Some(10));
        s.step(&ITEMS, Step::Next, NONE);
        s.step(&ITEMS, Step::Next, SHIFT);
        s.step(&ITEMS, Step::Next, SHIFT);
        assert_eq!(s.ordered(&ITEMS), [11, 12, 13]);
        s.step(&ITEMS, Step::Last, CTRL);
        assert_eq!(s.focus, Some(14));
        assert_eq!(s.ordered(&ITEMS), [11, 12, 13], "Ctrl moves the focus only");
        assert_eq!(s.step(&ITEMS, Step::Next, NONE), Some(14));
        assert_eq!(s.ordered(&ITEMS), [14]);
        assert_eq!(s.step(&[], Step::Next, NONE), None);
    }

    #[test]
    fn retain_drops_vanished_items() {
        let mut s = Selection::default();
        s.select_all(&ITEMS);
        s.retain(&[10, 14]);
        assert_eq!(s.ordered(&ITEMS), [10, 14]);
        s.clear();
        assert!(s.is_empty());
    }
}
