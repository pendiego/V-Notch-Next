//! Pointer drags and keyboard events, routed by [`Shell`](super::Shell) to the page under the pointer.
//!
//! A page answers a press with a [`Drag`] when the press starts a continuous gesture (a slider, a
//! scroll thumb). The shell keeps that drag until the button comes up and sends it every move. A press
//! that starts no drag stays a click, handled on release. Keys reach a page only while the page holds
//! the keyboard, which it asks for with a [`KeyboardRequest`].

#[cfg(windows)]
use super::Shell;

/// A continuous pointer gesture that a page started on press.
pub trait Drag {
    #[cfg(windows)]
    /// The pointer moved to `(x, y)` (DIPs from the notch's top-left) with the button held.
    /// Returns whether the screen needs a redraw.
    fn update(&mut self, shell: &Shell, x: f32, y: f32) -> bool;

    /// Whether the gesture never moved far enough to be a drag; the release is then a click.
    fn clicked(&self) -> bool {
        false
    }
}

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

/// Joins the UTF-16 units `WM_CHAR` delivers one by one: a high surrogate waits in `pending` for
/// its low half, so characters outside the BMP (emoji) arrive whole. Returns the completed
/// character, if any.
#[must_use]
pub fn join_utf16(pending: &mut Option<u16>, unit: u16) -> Option<char> {
    match unit {
        0xD800..=0xDBFF => {
            *pending = Some(unit);
            None
        }
        0xDC00..=0xDFFF => pending
            .take()
            .and_then(|high| char::decode_utf16([high, unit]).next()?.ok()),
        _ => {
            *pending = None;
            char::from_u32(u32::from(unit))
        }
    }
}
