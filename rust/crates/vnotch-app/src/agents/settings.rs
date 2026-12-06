//! The Install and Remove actions of the coding-agent settings: they write or delete V-Notch's hook entries in Claude
//! Code's `settings.json` and Codex's `hooks.json`. They run only when the user presses the button.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use vnotch_core::agents::install::{Dialect, claude_dir, codex_dir, install_file, uninstall_file};

/// Writes the hook entries for Claude Code and Codex.
///
/// # Errors
/// Returns the failures of both targets, joined; the files that could not be written are left unchanged.
pub fn install() -> Result<(), String> {
    apply(true)
}

/// Deletes the hook entries this app wrote for Claude Code and Codex.
///
/// # Errors
/// Returns the failures of both targets, joined; the files that could not be written are left unchanged.
pub fn remove() -> Result<(), String> {
    apply(false)
}

fn apply(install: bool) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("cannot find this executable: {e}"))?
        .to_string_lossy()
        .into_owned();
    let stamp = unix_ms();
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let env = |key: &str| std::env::var(key).ok();
    let targets = [
        (Dialect::Claude, claude_dir(env, home.clone())),
        (Dialect::Codex, codex_dir(env, home)),
    ];
    let mut errors = Vec::new();
    for (dialect, dir) in targets {
        let Some(dir) = dir else {
            errors.push(format!("{}: no home directory", dialect.agent().label()));
            continue;
        };
        let path = dir.join(dialect.file_name());
        let result = if install {
            install_file(&path, dialect, &exe, stamp).map(|_| ())
        } else {
            uninstall_file(&path, stamp).map(|_| ())
        };
        if let Err(e) = result {
            errors.push(e);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
