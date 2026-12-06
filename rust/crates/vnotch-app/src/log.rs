//! Process-wide runtime log backed by the core's asynchronous writer.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use vnotch_core::log::runtime_log::{LogLevel, RuntimeLogEngine};

static ENGINE: OnceLock<RuntimeLogEngine> = OnceLock::new();

/// Opens a fresh log session at `path`. Logging stays a no-op if this fails.
pub fn init(path: &Path) {
    if let Ok(engine) = RuntimeLogEngine::create(path, LogLevel::Info, true) {
        let _ = ENGINE.set(engine);
    }
}

/// Writes an informational line.
pub fn info(category: &str, message: &str) {
    if let Some(engine) = ENGINE.get() {
        let _ = engine.write(LogLevel::Info, category, message);
    }
}

/// Writes an error line.
pub fn error(category: &str, message: &str) {
    if let Some(engine) = ENGINE.get() {
        let _ = engine.write(LogLevel::Error, category, message);
    }
}

/// Removes the log file, its `.old` rotation and `crash_path` (with its `.old`) on the writer
/// thread; without a running writer the session log under `%LOCALAPPDATA%\V-Notch` is deleted directly.
///
/// # Errors
/// Returns the writer's failure message.
pub fn clear(crash_path: Option<&Path>) -> Result<(), String> {
    if let Some(engine) = ENGINE.get() {
        return engine.clear(crash_path).map_err(|e| e.to_string());
    }
    let session = crate::settings::local_dir().map(|dir| dir.join("vnotch-rs.log"));
    for path in session.iter().map(PathBuf::as_path).chain(crash_path) {
        let mut old = path.as_os_str().to_owned();
        old.push(".old");
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(PathBuf::from(old));
    }
    Ok(())
}

/// Flushes pending lines before exit.
pub fn shutdown() {
    if let Some(engine) = ENGINE.get() {
        let _ = engine.shutdown(2000);
    }
}
