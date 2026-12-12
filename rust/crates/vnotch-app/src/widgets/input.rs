//! Keys and text input the notch forwards to a page that holds the keyboard, and the keyboard request a page raises.

/// A key the notch forwards to a page that holds the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// A printable character.
    Char(char),
    /// Enter or Return.
    Enter,
    /// Escape.
    Escape,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Ctrl+A.
    SelectAll,
    /// Ctrl+C.
    Copy,
    /// Ctrl+X.
    Cut,
    /// Up arrow (the notes editor moves between lines; other pages treat it as Left).
    Up,
    /// Down arrow (the notes editor moves between lines; other pages treat it as Right).
    Down,
}

/// Whether the notch should take keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardRequest {
    /// Make the notch the foreground window so it receives keys.
    Acquire,
    /// Return to the non-activating state.
    Release,
}

/// The value `x` has on a horizontal track that starts at `left` and is `width` DIPs wide, in `0..=1`.
#[must_use]
pub fn ratio_on_track(x: f32, left: f32, width: f32) -> f32 {
    ((x - left) / width).clamp(0.0, 1.0)
}
