//! The pin of the open notch's status row. While it is on, the notch stays expanded: the pointer leaving it and a
//! press on its body do not collapse it, until the pin is pressed again. The state is not saved, so a restart
//! starts unpinned.

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the notch is pinned open.
static PINNED: AtomicBool = AtomicBool::new(false);

/// Whether the notch is pinned open.
#[must_use]
pub fn pinned() -> bool {
    PINNED.load(Ordering::Acquire)
}

/// Flips the pin and returns the new state.
pub fn toggle() -> bool {
    let next = !pinned();
    PINNED.store(next, Ordering::Release);
    next
}

/// Whether the notch must stay open: pinned, or the teleprompter is scrolling.
#[must_use]
pub fn held_open() -> bool {
    pinned() || crate::notch_ui::pages::prompter::rolling()
}
