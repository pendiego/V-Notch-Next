//! Bridge to the translation engine: where it keeps its files, how it starts, and the JSON it takes.

use std::path::{Path, PathBuf};

use serde_json::json;
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
pub use vnotch_rust::sys::m11::engine::TranslationEngine;
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(not(windows))]
use crate::settings_ui::HWND;
#[cfg(not(windows))]
use vnotch_core::VnCoreError;

use crate::settings::local_dir;

/// Directories the engine uses, as the C# `RustTranslationEngine` sets them up.
pub struct Dirs {
    /// Folder holding one subfolder per model: `%LOCALAPPDATA%\V-Notch\translation-models`.
    pub models_root: PathBuf,
    /// Folder with the optional native runtime DLLs: the folder of the executable.
    pub runtime_dir: PathBuf,
    /// Folder for the currency rate cache: `%LOCALAPPDATA%\V-Notch\currency-rates`.
    pub cache_dir: PathBuf,
}

impl Dirs {
    /// Resolves the directories from `%LOCALAPPDATA%` and the executable's folder.
    ///
    /// # Errors
    /// Returns a message when `LOCALAPPDATA` is unset or the executable's folder is unknown.
    pub fn resolve() -> Result<Self, String> {
        let local = local_dir().ok_or_else(|| "LOCALAPPDATA is not set".to_owned())?;
        let exe =
            std::env::current_exe().map_err(|e| format!("executable path unavailable: {e}"))?;
        let runtime_dir = exe
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "executable has no folder".to_owned())?;
        Ok(Self {
            models_root: local.join("translation-models"),
            runtime_dir,
            cache_dir: local.join("currency-rates"),
        })
    }
}

#[cfg(windows)]
/// Creates the engine, whose wakeups are posted to `hwnd` (`null` posts none).
///
/// # Errors
/// Returns a message when the engine cannot be created.
pub fn start(dirs: &Dirs, model_id: &str, hwnd: HWND) -> Result<TranslationEngine, String> {
    let config = json!({
        "modelsRoot": dirs.models_root.to_string_lossy(),
        "runtimeDir": dirs.runtime_dir.to_string_lossy(),
        "cacheDir": dirs.cache_dir.to_string_lossy(),
        "modelId": model_id,
        "targetHwnd": hwnd as isize,
    });
    TranslationEngine::create(&config.to_string())
        .map_err(|e| format!("translation engine failed to start: {e}"))
}

/// Linux: the translation engine is Windows-only, so it never starts here.
#[cfg(not(windows))]
pub fn start(_dirs: &Dirs, _model_id: &str, _hwnd: HWND) -> Result<TranslationEngine, String> {
    Err("the translation engine is unavailable on this platform".to_owned())
}

/// Linux stand-in for the Windows engine. It is never created here, so its methods are unreachable.
#[cfg(not(windows))]
pub enum TranslationEngine {}

/// What the engine answers to a translation request; never produced on Linux.
#[cfg(not(windows))]
pub struct TranslateSubmitOutcome {
    pub job_id: u64,
    pub cached_json: Option<String>,
}

#[cfg(not(windows))]
impl TranslationEngine {
    pub fn configure(&self, _options_json: &str) -> Result<(), VnCoreError> {
        match *self {}
    }
    pub fn translate(&self, _request_json: &str) -> Result<TranslateSubmitOutcome, VnCoreError> {
        match *self {}
    }
    pub fn download_model(&self, _model_id: &str) -> Result<u64, VnCoreError> {
        match *self {}
    }
    pub fn cancel(&self, _job_id: u64) {
        match *self {}
    }
    pub fn drain_events_json(&self, _max_events: usize) -> Result<Vec<u8>, VnCoreError> {
        match *self {}
    }
}

/// The options that come from settings, in the shape `TranslationEngine::configure` takes.
#[must_use]
pub fn configure_json(settings: &NotchSettings, model_id: &str) -> String {
    json!({
        "modelId": model_id,
        "contextSize": settings.translation_context_size,
        "batchSize": settings.translation_batch_size,
        "outputTokens": settings.translation_output_tokens,
        "temperaturePercent": settings.translation_temperature_percent,
        "topPPercent": settings.translation_top_p_percent,
        "topK": settings.translation_top_k,
        "modelIdleMinutes": settings.translation_model_idle_minutes,
        "threads": settings.translation_threads,
        "batchThreads": settings.translation_batch_threads,
        "gpuLayers": settings.translation_gpu_layers,
        "enableHumanizer": settings.enable_translation_humanizer,
        "cacheMinutes": settings.translation_cache_minutes,
        "cacheEntries": settings.translation_cache_entries,
        "timeoutSeconds": settings.translation_timeout_seconds,
    })
    .to_string()
}

/// The request body for `TranslationEngine::translate`.
#[must_use]
pub fn translate_request(text: &str, source: &str, target: &str) -> String {
    json!({ "text": text, "sourceLang": source, "targetLang": target }).to_string()
}
