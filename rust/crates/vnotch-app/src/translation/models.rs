//! Model management in the translation window: the download and import card and the buttons under
//! it, importing a custom GGUF model, copying a catalog model in from a folder and removing a model.
//! The C# settings panel's model actions run here as well: the settings page asks through
//! [`super::request_model`] and the window runs the request on its own engine.

use std::fmt::Display;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;

use vnotch_core::security::integrity::compute_file_sha256_hex;
use vnotch_core::translation::{
    BuiltinModelProfile, LITE_MODEL_DIR, PromptKind, builtin_model_profile,
};
use vnotch_core::{TranslationError, VnCoreError};
#[cfg(windows)]
use vnotch_rust::sys::m11::runtime_dl::import_custom_gguf;

use crate::i18n::tr;
use crate::log;
use crate::settings_ui::{self, live};
use crate::window_kit::mailbox::Mailbox;

use super::Translation;
use super::math::format_bytes;
use super::model_status::VERIFIED_MARKER;
use super::scene::Card;
use super::status::Tone;

/// Catalog id C# selects once a custom model is removed (`TranslationModelProfile.QwenInstruct`).
const QWEN_INSTRUCT_ID: &str = "qwen3-4b-instruct-2507-q4km-v1";

/// What a button under the text boxes does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    /// Downloads the selected catalog model.
    Download,
    /// Cancels the running download.
    Cancel,
    /// Imports a GGUF file as a custom model.
    Import,
    /// Selects the prompt format the next import is made with.
    Format,
}

/// A model action the settings page asks the window to run on its model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelRequest {
    /// Downloads the selected catalog model, or cancels the running download (C# `TranslationDownload_Click`).
    Download,
    /// Copies a catalog model's files in from a folder the user picks (C# `TranslationImport_Click`).
    ImportFolder,
    /// Imports a GGUF file as a custom model with this prompt format (C# `TranslationCustomImport_Click`).
    ImportGguf(PromptKind),
    /// Removes the selected model's files (C# `TranslationRemove_Click`).
    Remove,
}

/// What a finished worker job leaves behind: the model to select, if any, and the status to show.
pub(super) struct Imported {
    /// Model to select; `None` keeps the selection.
    pub(super) select: Option<String>,
    /// i18n key of the status line.
    pub(super) status: &'static str,
}

/// The outcome of a worker job, sent from the worker thread to the window: an i18n key on failure.
pub(super) type ImportResult = Result<Imported, &'static str>;

/// The next prompt format in the order of the C# import combo box.
const fn next_kind(kind: PromptKind) -> PromptKind {
    match kind {
        PromptKind::General => PromptKind::TranslateGemma,
        PromptKind::TranslateGemma => PromptKind::Hunyuan,
        PromptKind::Hunyuan => PromptKind::General,
    }
}

fn kind_label(kind: PromptKind) -> String {
    match kind {
        PromptKind::General => tr("translation.category.general"),
        PromptKind::TranslateGemma => "TranslateGemma".to_owned(),
        PromptKind::Hunyuan => "Hunyuan".to_owned(),
    }
}

/// The key of the message for a failed import.
fn import_error_key(err: &VnCoreError) -> &'static str {
    match err {
        VnCoreError::InvalidArg(_)
        | VnCoreError::Translation(TranslationError::ModelInvalid(_)) => {
            "translation.customInvalid"
        }
        _ => "translation.modelIoFailed",
    }
}

/// The name of the file at `path`, empty when it has none.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

impl Translation {
    /// Whether a download or an import is running.
    pub(super) fn busy(&self) -> bool {
        self.download_job.is_some() || self.importing.is_some()
    }

    /// The buttons under the text boxes, left to right.
    pub(super) fn actions(&self) -> Vec<(Action, String)> {
        if self.download_job.is_some() {
            return vec![(Action::Cancel, tr("translation.cancel"))];
        }
        if self.importing.is_some() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.model.can_download() && !self.model_installed {
            out.push((Action::Download, tr("translation.download")));
        }
        out.push((Action::Import, tr("translation.customImport")));
        out.push((Action::Format, kind_label(self.import_kind)));
        out
    }

    /// The progress card for a running download or import.
    pub(super) fn card(&self) -> Option<Card> {
        if self.download_job.is_some() {
            let t = self.transfer;
            if t.downloaded == 0 {
                return Some(Card {
                    title: tr("translation.connecting"),
                    percent: None,
                    detail: String::new(),
                });
            }
            let size = tr("translation.downloadSize")
                .replace("{0}", &format_bytes(t.downloaded))
                .replace("{1}", &format_bytes(t.total));
            let detail = if t.bytes_per_second > 0 {
                let speed = tr("translation.downloadSpeed")
                    .replace("{0}", &format_bytes(t.bytes_per_second));
                format!("{size} · {speed}")
            } else {
                size
            };
            return Some(Card {
                title: tr("translation.downloadingTitle"),
                percent: Some(t.percent),
                detail,
            });
        }
        self.importing.as_ref().map(|file| Card {
            title: tr("translation.verifying"),
            percent: None,
            detail: file.clone(),
        })
    }

    /// Runs the button at `index` of [`Self::actions`].
    pub(super) fn press_button(&mut self, index: usize) {
        if let Some((action, _)) = self.actions().into_iter().nth(index) {
            self.run_action(action);
        }
    }

    /// Does what `action` names.
    pub(super) fn run_action(&mut self, action: Action) {
        match action {
            Action::Download => self.start_download(),
            Action::Cancel => self.cancel_download(),
            Action::Import => self.start_import(self.import_kind),
            Action::Format => self.import_kind = next_kind(self.import_kind),
        }
    }

    /// Runs one request from the settings page. A download request cancels a running download, as
    /// the C# download button does.
    pub(super) fn run_request(&mut self, request: ModelRequest) {
        match request {
            ModelRequest::Download if self.download_job.is_some() => self.cancel_download(),
            ModelRequest::Download => self.start_download(),
            ModelRequest::ImportFolder => self.start_folder_import(),
            ModelRequest::ImportGguf(kind) => self.start_import(kind),
            ModelRequest::Remove => self.remove_model(),
        }
    }

    /// Runs the requests the settings page queued, in the order they were asked.
    pub(super) fn run_requests(&mut self) {
        let pending = self.requests.as_ref().map_or_else(Vec::new, Mailbox::take);
        for request in pending {
            self.run_request(request);
        }
    }

    fn cancel_download(&mut self) {
        let Some(job) = self.download_job else {
            return;
        };
        if let Some(engine) = self.engine.as_ref() {
            engine.cancel(job);
        }
    }

    /// Asks for a `.gguf` file and imports it as a custom model with the prompt format `kind`.
    pub(super) fn start_import(&mut self, kind: PromptKind) {
        if self.busy() || self.imports.is_none() {
            return;
        }
        let picked = settings_ui::pick_gguf_path(
            self.hwnd(),
            &tr("translation.customImport"),
            "GGUF (*.gguf)",
            "*.gguf",
        );
        let path = match picked {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(err) => return self.pick_failed(&err),
        };
        let root = self.dirs.models_root.clone();
        self.spawn_job(file_name(&path), move || run_import(&path, &root, kind));
    }

    /// Asks for the first file of the catalog model and copies the model in from its folder, as C#
    /// `TranslationImport_Click` does.
    pub(super) fn start_folder_import(&mut self) {
        if self.busy() || self.imports.is_none() {
            return;
        }
        let Some(profile) = builtin_model_profile(&self.model.store_id) else {
            self.set_status(tr("translation.modelInvalid"), Tone::Error);
            return;
        };
        let Some(first) = profile.assets.first() else {
            return;
        };
        let picked = settings_ui::pick_gguf_path(
            self.hwnd(),
            &tr("translation.import"),
            profile.display_name,
            first.name,
        );
        let path = match picked {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(err) => return self.pick_failed(&err),
        };
        let root = self.dirs.models_root.clone();
        self.spawn_job(file_name(&path), move || {
            run_folder_import(&path, &root, profile)
        });
    }

    fn pick_failed(&mut self, err: &str) {
        log::error("TRANSLATION", &format!("file dialog failed: {err}"));
        self.set_status(tr("translation.customInvalid"), Tone::Error);
    }

    /// Runs `job` on a worker thread; its outcome reaches the window through the import mailbox.
    fn spawn_job(&mut self, name: String, job: impl FnOnce() -> ImportResult + Send + 'static) {
        let Some(mailbox) = self.imports.clone() else {
            return;
        };
        let spawned = thread::Builder::new()
            .name("vnotch-translation-import".to_owned())
            .spawn(move || mailbox.post(job()));
        match spawned {
            Ok(_) => {
                log::info("TRANSLATION", &format!("importing {name}"));
                self.importing = Some(name);
            }
            Err(err) => {
                log::error("TRANSLATION", &format!("import thread not started: {err}"));
                self.set_status(tr("translation.modelIoFailed"), Tone::Error);
            }
        }
    }

    /// Removes the selected model's files. A custom model is also dropped, and the selection moves to
    /// the Qwen catalog model as C# `TranslationRemove_Click` does.
    fn remove_model(&mut self) {
        if self.busy() {
            return;
        }
        let id = self.model.store_id.clone();
        let custom = !self.model.can_download() && id != LITE_MODEL_DIR;
        match remove_model_files(&self.dirs.models_root, &id, custom) {
            Ok(()) => {
                log::info("TRANSLATION", &format!("model {id} removed"));
                if custom {
                    self.select_model(QWEN_INSTRUCT_ID);
                }
                self.set_status(tr("translation.modelMissing"), Tone::Warning);
            }
            Err(key) => self.set_status(tr(key), Tone::Error),
        }
        self.refresh_model_status();
    }

    /// Applies the outcomes the worker jobs finished with.
    pub(super) fn take_imports(&mut self) {
        let Some(mailbox) = self.imports.as_ref() else {
            return;
        };
        for result in mailbox.take() {
            self.importing = None;
            match result {
                Ok(done) => {
                    if let Some(id) = done.select {
                        self.select_model(&id);
                    }
                    self.set_status(tr(done.status), Tone::Normal);
                }
                Err(key) => self.set_status(tr(key), Tone::Error),
            }
        }
    }

    /// Makes `id` the translation model, as C# selects a model in the list.
    fn select_model(&mut self, id: &str) {
        let mut next = (*live::current()).clone();
        id.clone_into(&mut next.translation_model_id);
        let (next, _) = live::preview(&next);
        if let Err(err) = live::apply() {
            log::error("TRANSLATION", &format!("model choice not saved: {err}"));
        }
        self.apply_settings(&next);
    }
}

/// Linux: the custom-model importer is Windows-only, so no GGUF file can be imported here.
#[cfg(not(windows))]
struct CustomModelProfile {
    model_id: String,
}

#[cfg(not(windows))]
fn import_custom_gguf(
    _source_path: &Path,
    _models_root: &Path,
    _prompt_kind: PromptKind,
) -> Result<CustomModelProfile, VnCoreError> {
    Err(VnCoreError::Failure(
        "custom model import is unavailable on this platform".to_owned(),
    ))
}

/// Imports a GGUF file as a custom model.
fn run_import(path: &Path, root: &Path, kind: PromptKind) -> ImportResult {
    import_custom_gguf(path, root, kind)
        .map(|profile| {
            log::info(
                "TRANSLATION",
                &format!("custom model {} imported", profile.model_id),
            );
            Imported {
                select: Some(profile.model_id),
                status: "translation.modelReady",
            }
        })
        .map_err(|err| {
            log::error("TRANSLATION", &format!("custom model import failed: {err}"));
            import_error_key(&err)
        })
}

/// Copies the catalog model `profile` in from the folder of `file`, checking each file's size and
/// SHA-256 before it takes its name (C# `ImportPinnedAssetsAsync`).
fn run_folder_import(
    file: &Path,
    root: &Path,
    profile: &'static BuiltinModelProfile,
) -> ImportResult {
    let source = file.parent().ok_or("translation.modelInvalid")?;
    let sized = profile.assets.iter().all(|asset| {
        fs::metadata(source.join(asset.name))
            .is_ok_and(|meta| meta.is_file() && meta.len() == asset.size_bytes)
    });
    if !sized {
        return Err("translation.modelInvalid");
    }
    let target = root.join(profile.id);
    fs::create_dir_all(&target).map_err(|e| failed("create model folder", &e))?;
    ignore_missing(fs::remove_file(target.join(VERIFIED_MARKER)))?;
    for asset in profile.assets {
        install_asset(
            &source.join(asset.name),
            &target.join(asset.name),
            asset.sha256_hex,
        )?;
    }
    fs::write(target.join(VERIFIED_MARKER), profile.revision)
        .map_err(|e| failed("write model marker", &e))?;
    log::info(
        "TRANSLATION",
        &format!("model {} imported from a folder", profile.id),
    );
    Ok(Imported {
        select: None,
        status: "translation.modelReady",
    })
}

/// Copies `source` to `destination` through a `.install.part` file, and renames it into place once its
/// SHA-256 matches `sha256`.
fn install_asset(source: &Path, destination: &Path, sha256: &str) -> Result<(), &'static str> {
    let staged = PathBuf::from(format!("{}.install.part", destination.display()));
    fs::copy(source, &staged).map_err(|e| failed("copy model file", &e))?;
    let digest = compute_file_sha256_hex(&staged).map_err(|e| {
        let _ = fs::remove_file(&staged);
        failed("hash model file", &e)
    })?;
    if !digest.eq_ignore_ascii_case(sha256) {
        let _ = fs::remove_file(&staged);
        return Err("translation.modelInvalid");
    }
    fs::rename(&staged, destination).map_err(|e| failed("rename model file", &e))
}

/// Deletes model `id` under `root`: a custom model's folder, or a catalog model's marker and files.
fn remove_model_files(root: &Path, id: &str, custom: bool) -> Result<(), &'static str> {
    let dir = root.join(id);
    if custom {
        return ignore_missing(fs::remove_dir_all(&dir));
    }
    let profile = builtin_model_profile(id).ok_or("translation.modelInvalid")?;
    ignore_missing(fs::remove_file(dir.join(VERIFIED_MARKER)))?;
    for asset in profile.assets {
        for name in [
            asset.name.to_owned(),
            format!("{}.part", asset.name),
            format!("{}.install.part", asset.name),
        ] {
            ignore_missing(fs::remove_file(dir.join(name)))?;
        }
    }
    Ok(())
}

/// `Ok` for a path that is already gone; any other failure is logged and reported.
fn ignore_missing(result: io::Result<()>) -> Result<(), &'static str> {
    match result {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(failed("remove model file", &err)),
        _ => Ok(()),
    }
}

/// Logs a failed file operation and returns the message key shown for it.
fn failed(context: &str, err: &dyn Display) -> &'static str {
    log::error("TRANSLATION", &format!("{context} failed: {err}"));
    "translation.modelIoFailed"
}

#[cfg(test)]
mod tests {
    use super::next_kind;
    use vnotch_core::translation::PromptKind;

    #[test]
    fn prompt_formats_cycle_through_all_three() {
        let mut kind = PromptKind::General;
        let mut seen = Vec::new();
        for _ in 0..3 {
            kind = next_kind(kind);
            seen.push(kind);
        }
        assert_eq!(
            seen,
            [
                PromptKind::TranslateGemma,
                PromptKind::Hunyuan,
                PromptKind::General
            ]
        );
    }
}
