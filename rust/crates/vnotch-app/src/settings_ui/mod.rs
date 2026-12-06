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
mod store;
mod textbuf;
mod translation_page;
mod ui;
mod value;
mod window;

pub(crate) use actions::SHELL_CLASS;
pub use actions::{open_url, pick_gguf_path, restart_application};
pub use ai_usage_page::{AiUsageSource, set_source as set_ai_source};
pub use schema::{ActionCx, Notice, Tone};
pub use slint::snapshot::run as snapshot_run;
pub(crate) use slint::{close_for_shutdown as close_slint_for_shutdown, msg_hook};
pub use window::{open, open_page, register_host};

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
