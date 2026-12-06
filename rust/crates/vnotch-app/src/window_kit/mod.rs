//! Reusable pieces for popup windows (translation).
//!
//! - [`popup`]: a borderless, keyboard-focused `WS_POPUP` window drawn through a `DirectComposition`
//!   [`surface`]. A window owns a model implementing [`popup::Handler`] behind `Rc<RefCell<_>>`.
//! - [`text`] and [`input`]: DirectWrite layouts and single/multi-line text fields with caret,
//!   selection, hit testing and inline input-method composition ([`ime`]). Pure editing state
//!   lives in [`editor`].
//! - [`clipboard`]: plain-text clipboard access. [`mailbox`]: results from worker threads.
//!   [`offscreen`]: PNG render for snapshot checks.
//!
//! Coordinates handed to models are DIPs; the surface applies the monitor scale.

pub mod clipboard;
pub mod editor;
pub mod ime;
pub mod input;
pub mod mailbox;
pub mod offscreen;
pub mod popup;
pub mod surface;
pub mod text;
