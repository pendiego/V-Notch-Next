//! Native settings window: the C# `SettingsWindow` pages over the shared `settings.json`, drawn by Slint
//! (the `slint` module).
//!
//! - [`open`] shows the window from any thread (the tray menu and the notch's settings button).
//! - [`live`] holds the settings every window reads and the edit session of the open window:
//!   edits are previewed on the running notch at once and written by Apply/Save, as in C#.
//! - [`register_host`] must run on the UI thread once, before the message loop.

pub mod live;

mod actions;
mod ai_usage_page;
mod devices;
#[cfg(test)]
mod consistency;
mod edit;
mod glass;
mod hotkey;
mod keys;
mod pages;
mod recording;
mod rowtext;
mod schema;
mod search;
mod slint;
mod speech_page;
mod store;
mod textbuf;
mod translation_page;
mod ui;
mod value;
#[cfg(windows)]
mod window;

#[cfg(windows)]
pub(crate) use windows_sys::Win32::Foundation::HWND;
#[cfg(not(windows))]
pub(crate) type HWND = *mut core::ffi::c_void;
#[cfg(windows)]
pub use actions::{open_url, restart_application};
pub use actions::pick_gguf_path;
pub use ai_usage_page::{AiUsageSource, set_source as set_ai_source};
pub(crate) use pages::liquid_pill;
pub use schema::{ActionCx, Notice};
#[cfg(windows)]
pub use schema::Tone;
#[cfg(windows)]
pub use slint::snapshot::run as snapshot_run;
pub(crate) use slint::close_for_shutdown as close_slint_for_shutdown;
#[cfg(windows)]
pub(crate) use slint::msg_hook;
pub use window::{open, open_page, request_repaint};
#[cfg(windows)]
pub use window::register_host;
#[cfg(windows)]
pub(crate) use window::HOST_CLASS;

/// `key` translated with `{0}`, `{1}`… replaced by `args`, as C# `Loc.Get(key, args)`.
#[must_use]
pub fn tr_fmt(key: &str, args: &[&str]) -> String {
    let mut out = crate::i18n::tr(key);
    for (i, arg) in args.iter().enumerate() {
        out = out.replace(&format!("{{{i}}}"), arg);
    }
    out
}

/// Whether `key` has a translation (the localization service returns the key itself otherwise).
#[must_use]
pub fn has_tr(key: &str) -> bool {
    crate::i18n::tr(key) != key
}

/// Linux stand-in for the Win32 host window: there is no host window to open yet, so the window
/// entry points report failure and the hardware tier stays unknown.
#[cfg(not(windows))]
mod window {
    pub fn open() -> bool {
        false
    }

    pub fn open_page(_id: &str) -> bool {
        false
    }

    pub fn register_host() -> Result<(), String> {
        Err("the settings window is not available on this platform".to_owned())
    }

    pub fn request_repaint() {}

    pub(super) fn recommended_tier() -> i32 {
        -1
    }

    pub(super) fn detect_recommended_tier() {}
}
