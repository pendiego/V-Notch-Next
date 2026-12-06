//! The JSON the translation engine speaks: its events, its translation output, and error codes.

use serde::Deserialize;
use vnotch_core::{TranslationError, VnCoreError};

/// One event from `TranslationEngine::drain_events_json`, tagged by `kind`.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Wire {
    /// The engine began running a job.
    Started {
        /// The job.
        job_id: u64,
    },
    /// Streaming partial output of a translation.
    Preview {
        /// The job.
        job_id: u64,
        /// The partial text so far.
        text: String,
    },
    /// A job finished; `output_json` is an `Output` for translations.
    Completed {
        /// The job.
        job_id: u64,
        /// The job's JSON payload.
        output_json: String,
    },
    /// A job failed with a localization key in `code`.
    Failed {
        /// The job.
        job_id: u64,
        /// Machine-readable code such as `translation.modelInvalid`.
        code: String,
        /// Diagnostic detail for the log.
        detail: String,
    },
    /// A job was cancelled.
    Cancelled {
        /// The job.
        job_id: u64,
    },
    /// Download progress of a model.
    Progress {
        /// The job.
        job_id: u64,
        /// Bytes received so far.
        downloaded_bytes: u64,
        /// Expected bytes; `0` when unknown.
        total_bytes: u64,
    },
    /// The engine changed state.
    StateChanged {
        /// The engine's state label.
        status: String,
    },
}

/// The payload of a completed translation.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    /// The translated text.
    pub translated_text: String,
    /// Whether numbers and other literal facts survived. Cached results always did.
    #[serde(default = "always")]
    pub literals_preserved: bool,
    /// Whether weekdays survived. Cached results always did.
    #[serde(default = "always")]
    pub weekdays_preserved: bool,
    /// Whether the CPU ran the job after a GPU failure.
    #[serde(default)]
    pub used_cpu_fallback: bool,
}

const fn always() -> bool {
    true
}

/// The localization key for a synchronous failure of `translate` or `download_model`.
#[must_use]
pub fn sync_error_key(err: &VnCoreError) -> &'static str {
    match err {
        VnCoreError::Translation(TranslationError::UnsupportedLanguage(_)) => {
            "translation.languageUnsupported"
        }
        VnCoreError::Translation(TranslationError::TextTooLong { .. }) => "translation.textTooLong",
        // Input preparation reports an unreadable input as a `translation.*` key.
        VnCoreError::Translation(TranslationError::ModelInvalid(code))
            if code.starts_with("translation.") =>
        {
            "translation.invalidSelection"
        }
        VnCoreError::Translation(TranslationError::RuntimeMissing(_)) => {
            "translation.runtimeMissing"
        }
        _ => "translation.failed",
    }
}
