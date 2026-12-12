//! `NumberFlow`: when a text changes, digits roll to their new values and other glyphs crossfade.
//!
//! Mirrors `NumberFlowText` in the C# app: a 500 ms `_easeUiOut` tween, with the digits of the two texts
//! paired by place value (aligned on the right), so `10:00` to `09:59` rolls every digit that changed.

use std::cell::RefCell;
use std::time::Instant;

#[derive(Default)]
struct State {
    current: String,
    previous: String,
    started: Option<Instant>,
}

/// The text of one flowing label; keeps its own flow state, so the owning widget can draw it with `&self`.
#[derive(Default)]
pub struct FlowText {
    state: RefCell<State>,
}
