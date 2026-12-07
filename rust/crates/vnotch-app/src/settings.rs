//! Locations of the shared settings and log files. Loading and saving live in `settings_ui`.

use std::path::PathBuf;

/// `%APPDATA%\V-Notch\settings.json`, shared with the legacy shell.
#[cfg(windows)]
#[must_use]
pub fn settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("V-Notch").join("settings.json"))
}

/// `$XDG_CONFIG_HOME/V-Notch/settings.json`, or under `~/.config` when unset.
#[cfg(not(windows))]
#[must_use]
pub fn settings_path() -> Option<PathBuf> {
    xdg_base("XDG_CONFIG_HOME", ".config").map(|dir| dir.join("V-Notch").join("settings.json"))
}

/// `%LOCALAPPDATA%\V-Notch`.
#[cfg(windows)]
#[must_use]
pub fn local_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|a| PathBuf::from(a).join("V-Notch"))
}

/// `$XDG_DATA_HOME/V-Notch`, or under `~/.local/share` when unset.
#[cfg(not(windows))]
#[must_use]
pub fn local_dir() -> Option<PathBuf> {
    xdg_base("XDG_DATA_HOME", ".local/share").map(|dir| dir.join("V-Notch"))
}

/// The XDG base directory `var`, which must be absolute, else `$HOME/fallback`.
#[cfg(not(windows))]
pub(crate) fn xdg_base(var: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(fallback)))
}
