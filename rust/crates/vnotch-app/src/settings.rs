//! Locations of the shared settings and log files. Loading and saving live in `settings_ui`.

use std::path::PathBuf;

/// `%APPDATA%\V-Notch\settings.json`, shared with the legacy shell.
#[must_use]
pub fn settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("V-Notch").join("settings.json"))
}

/// `%LOCALAPPDATA%\V-Notch`.
#[must_use]
pub fn local_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|a| PathBuf::from(a).join("V-Notch"))
}
