//! Pure safe domain core for V-Notch (`#![forbid(unsafe_code)]`).
//!
//! Contains all OS-independent algorithms, state machines, parsers, and
//! narrow boundary seam traits implemented by `vnotch-ffi` and test fakes.

#![forbid(unsafe_code)]

pub mod agents;
pub mod ai_usage;
pub mod audio;
/// The user-visible product name.
pub mod branding;
pub mod breaks;
pub mod calendar;
pub mod civil;
pub mod clipboard;
pub mod error;
pub mod foundation;
pub mod glass;
pub mod i18n;
pub mod imaging;
pub mod json_store;
pub mod localsend;
pub mod log;
pub mod lyrics;
pub mod media;
pub mod meeting;
pub mod notes;
pub mod notify;
pub mod perf;
pub mod pill_status;
pub mod platform;
pub mod power;
pub mod privacy;
pub mod prompter;
pub mod reminders;
pub mod seam;
pub mod security;
pub mod settings;
pub mod setup;
pub mod speech;
pub mod spotlight;
pub mod updater;

pub use error::VnCoreError;
