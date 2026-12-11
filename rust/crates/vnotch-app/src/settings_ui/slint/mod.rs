//! Settings window drawn with Slint (`ui/settings/*.slint`). [`session`] is the open window, [`model`]
//! what it shows, and [`snapshot`] renders a page to a PNG for `--snapshot-window settings`. The event
//! loop is shared with the other Slint windows: see [`crate::slint_ui`].

mod model;
mod session;
pub mod snapshot;

pub(crate) use session::close_for_shutdown;
#[cfg(windows)]
pub(crate) use session::msg_hook;
#[cfg(windows)]
pub use session::{refresh_soon, settings_changed, show};
