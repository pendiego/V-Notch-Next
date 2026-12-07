//! Reusable pieces for popup windows (translation).
//!
//! - [`popup`]: a borderless, keyboard-focused `WS_POPUP` window drawn through a `DirectComposition`
//!   [`surface`]. A window owns a model implementing [`popup::Handler`] behind `Rc<RefCell<_>>`.
//! - [`text`] and [`input`]: DirectWrite layouts and single/multi-line text fields with caret,
//!   selection, hit testing and inline input-method composition ([`ime`]). Pure editing state
//!   lives in [`editor`].
//! - [`clipboard`]: plain-text clipboard access. [`mailbox`]: results from worker threads.
//!
//! Coordinates handed to models are DIPs; the surface applies the monitor scale.

#[cfg(windows)]
pub mod clipboard;
#[cfg(not(windows))]
/// Linux stand-in for the Win32 clipboard: nothing is readable or writable.
pub mod clipboard {
    /// The clipboard's text; always `None` on this platform.
    #[must_use]
    pub fn get_text() -> Option<String> {
        None
    }

    /// Replaces the clipboard's text; always rejected on this platform.
    #[must_use]
    pub fn set_text(_text: &str) -> bool {
        false
    }
}
pub mod editor;
#[cfg(windows)]
pub mod ime;
#[cfg(windows)]
pub mod input;
pub mod mailbox;
#[cfg(windows)]
pub mod popup;
#[cfg(windows)]
pub mod surface;
#[cfg(windows)]
pub mod text;
