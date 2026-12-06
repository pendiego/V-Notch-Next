//! Which translation model the settings select: the folder its files live in, the id the engine runs
//! it under, and whether it is installed.

use std::fs;
use std::path::Path;

use vnotch_core::translation::{LITE_MODEL_DIR, builtin_model_profile};

/// Engine id the bundled SMaLL-100 model is run under.
const LITE_ENGINE_ID: &str = "ct2-lite";
/// File the installer writes once every model file is in place.
pub(super) const VERIFIED_MARKER: &str = "verified.txt";

/// The model selected in settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// Folder under the models root and catalog id (`small100-int8-v1`, `translategemma-4b`, ...).
    pub store_id: String,
    /// Id the engine loads the model under (`ct2-lite` for the bundled model).
    pub engine_id: String,
}

impl Model {
    /// The model for the settings id. An empty id selects the bundled model, as the C#
    /// `TranslationModelCatalog.Find` does.
    #[must_use]
    pub fn from_settings(settings_id: &str) -> Self {
        let store_id = if settings_id.trim().is_empty() {
            LITE_MODEL_DIR
        } else {
            settings_id.trim()
        };
        let engine_id = if store_id == LITE_MODEL_DIR {
            LITE_ENGINE_ID
        } else {
            store_id
        };
        Self {
            store_id: store_id.to_owned(),
            engine_id: engine_id.to_owned(),
        }
    }

    /// Whether the engine can download this model.
    #[must_use]
    pub fn can_download(&self) -> bool {
        builtin_model_profile(&self.store_id).is_some()
    }

    /// Whether the model is installed under `models_root`.
    ///
    /// The marker must exist and, for catalogued models, every file must have its catalogued size.
    /// Only metadata is read; the engine verifies hashes when it loads the model.
    #[must_use]
    pub fn is_installed(&self, models_root: &Path) -> bool {
        let dir = models_root.join(&self.store_id);
        if !dir.join(VERIFIED_MARKER).is_file() {
            return false;
        }
        builtin_model_profile(&self.store_id).is_none_or(|profile| {
            profile.assets.iter().all(|asset| {
                fs::metadata(dir.join(asset.name)).is_ok_and(|meta| meta.len() == asset.size_bytes)
            })
        })
    }
}
