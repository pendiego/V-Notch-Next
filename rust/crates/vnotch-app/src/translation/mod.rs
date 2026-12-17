//! Translation window: text in, translated text out, through the on-device translation engine.
//!
//! The model keeps the input, the result and the running jobs. Keys and pointer events are in
//! `controls`, engine jobs and their events in `jobs`, what the window shows in `scene`, and the
//! Slint window itself in `session`.

pub(crate) mod bridge;
mod controls;
pub(crate) mod hardware;
mod jobs;
pub(crate) mod math;
pub(crate) mod model_status;
mod models;
mod scene;
mod session;
mod status;
pub(crate) mod wire;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

#[cfg(not(windows))]
use crate::settings_ui::HWND;
use bridge::TranslationEngine;
use vnotch_core::VnCoreError;
use vnotch_core::settings::model::NotchSettings;
use vnotch_core::settings::{NetworkPrivacyFlags, network_privacy_allows};
use vnotch_core::translation::{PromptKind, english_name, normalize_language};
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;

use crate::clipboard;
use crate::hub;
use crate::i18n::tr;
use crate::log;
use crate::mailbox::Mailbox;
use crate::slint_ui::runtime;

use bridge::Dirs;
use model_status::Model;
use models::ImportResult;
pub use models::ModelRequest;
use status::{Status, Tone, Transfer};

/// The source text of the `--fixture` states.
const FIXTURE_TEXT: &str = "The notch remembers where you left the cursor, so the next translation starts where you stopped.";
/// Its translation in the `ready` fixture.
const FIXTURE_RESULT: &str =
    "O notch lembra onde você deixou o cursor, então a próxima tradução começa onde você parou.";

/// A translation long enough to scroll, for the `long` fixture (the result card grows to its 260 DIP cap).
const FIXTURE_LONG: &str = "O notch lembra onde você deixou o cursor, então a próxima tradução começa onde você parou. Cada frase nova chega com o mesmo cuidado: o texto de origem fica guardado acima, o idioma de destino continua o mesmo e o resultado aparece logo abaixo, sem que a janela precise ser movida.\n\nQuando a tradução é longa, o cartão do resultado cresce com o texto até um limite e passa a rolar, com um esmaecido discreto nas bordas de cima e de baixo para mostrar que ainda há mais conteúdo. Ao copiar, o texto inteiro vai para a área de transferência, e a janela se fecha sozinha quando você clica fora dela.\n\nO tamanho da janela acompanha o conteúdo com uma animação curta, então nada salta de um estado para o outro.\n\nO resultado também aparece com um leve movimento: o texto sobe alguns pontos e ganha opacidade em uma única batida, e a posição de rolagem volta ao topo a cada nova tradução, para que a primeira linha esteja sempre à vista.";
/// Size of the translation panel in DIPs, with an empty result card.
const SIZE: (f32, f32) = (560.0, 372.0);
/// Transparent margin around the panel that holds its shadow, in DIPs (C# `PopupSurface` Margin 26).
const MARGIN: f32 = 26.0;
/// Distance of the panel's top edge from the top of the work area, in DIPs.
const TOP: f32 = 120.0;
/// `NetworkFeature.TranslationModels` in the core privacy policy.
const NETWORK_TRANSLATION_MODELS: i32 = 8;

/// Model requests from the settings page, posted to the window's mailbox when the window opens.
static PENDING_REQUESTS: Mutex<Vec<ModelRequest>> = Mutex::new(Vec::new());
/// Whether a catalog model download is running; the settings page shows Cancel meanwhile.
static DOWNLOAD_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether a catalog model download is running.
#[must_use]
pub fn download_active() -> bool {
    DOWNLOAD_ACTIVE.load(Ordering::Acquire)
}

/// Records whether a catalog model download is running.
pub(super) fn set_download_active(active: bool) {
    DOWNLOAD_ACTIVE.store(active, Ordering::Release);
}

/// Asks the translation window to run `request` on its model, opening the window when it is shut.
/// The settings page's model buttons run here, as the C# ones run on the Settings panel.
pub fn request_model(request: ModelRequest) {
    PENDING_REQUESTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(request);
    hub::request(hub::Window::Translation, None);
}

/// Whether the result is shown as the engine wrote it or with the punctuation formatter applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultFormat {
    Verbatim,
    Formatted,
}

/// A finished result: the text as the engine wrote it, and the text as shown.
struct Shown {
    raw: String,
    display: String,
}

/// The translation window's model.
pub struct Translation {
    dirs: Dirs,
    model: Model,
    configure_json: String,
    timeout_ms: u32,
    downloads_allowed: bool,
    source: String,
    target: String,
    format: ResultFormat,
    /// The text of the input box, kept in step with the window's text field.
    input: String,
    /// Counts replacements of the input by the model, so the window knows to take the new text.
    input_rev: u64,
    result: Option<Shown>,
    preview: Option<String>,
    /// Counts new results, so the window scrolls its result back to the top.
    result_rev: u64,
    status: Status,
    engine: Option<TranslationEngine>,
    active_job: Option<u64>,
    download_job: Option<u64>,
    download_milestone: usize,
    download_clock: Option<(Instant, u64)>,
    transfer: Transfer,
    importing: Option<String>,
    import_kind: PromptKind,
    imports: Option<Mailbox<ImportResult>>,
    requests: Option<Mailbox<ModelRequest>>,
    /// The window that owns file dialogs; `0` before the window exists.
    hwnd: isize,
    model_installed: bool,
}

impl Translation {
    /// Builds the model from the current settings; no engine is started until `attach`.
    ///
    /// # Errors
    /// Returns a message when `LOCALAPPDATA` or the executable's folder is unavailable.
    pub fn new(settings: &NotchSettings) -> Result<Self, String> {
        let mut model = Self {
            dirs: Dirs::resolve()?,
            model: Model::from_settings(""),
            configure_json: String::new(),
            timeout_ms: 0,
            downloads_allowed: false,
            source: String::new(),
            target: String::new(),
            format: ResultFormat::Verbatim,
            input: String::new(),
            input_rev: 0,
            result: None,
            preview: None,
            result_rev: 0,
            status: Status::Idle,
            engine: None,
            active_job: None,
            download_job: None,
            download_milestone: 0,
            download_clock: None,
            transfer: Transfer::default(),
            importing: None,
            import_kind: PromptKind::General,
            imports: None,
            requests: None,
            hwnd: 0,
            model_installed: false,
        };
        model.apply_settings(settings);
        Ok(model)
    }

    /// Takes the model, languages, format, timeout, privacy and engine options from `settings`.
    fn apply_settings(&mut self, settings: &NotchSettings) {
        self.model = Model::from_settings(&settings.translation_model_id);
        self.configure_json = bridge::configure_json(settings, &self.model.engine_id);
        let seconds = settings.translation_timeout_seconds.clamp(15, 600);
        self.timeout_ms = u32::try_from(seconds).unwrap_or(90) * 1000;
        self.downloads_allowed = network_privacy_allows(
            NETWORK_TRANSLATION_MODELS,
            NetworkPrivacyFlags {
                enable_local_only_mode: settings.enable_local_only_mode,
                ..NetworkPrivacyFlags::default()
            },
        );
        normalize_language(Some(&settings.translation_source_language), true)
            .clone_into(&mut self.source);
        normalize_language(Some(&settings.translation_target_language), false)
            .clone_into(&mut self.target);
        self.format = if settings.format_translation_text {
            ResultFormat::Formatted
        } else {
            ResultFormat::Verbatim
        };
        if let Some(engine) = self.engine.as_ref()
            && let Err(e) = engine.configure(&self.configure_json)
        {
            log::error("TRANSLATION", &format!("translation options rejected: {e}"));
        }
        self.refresh_model_status();
    }

    /// Shows the window. `text` replaces the input; without it an empty input is prefilled from the clipboard.
    pub fn open(&mut self, text: Option<String>) {
        self.refresh_model_status();
        log::info(
            "TRANSLATION",
            &format!("window opened (model installed: {})", self.model_installed),
        );
        match text {
            Some(text) => {
                log::info(
                    "TRANSLATION",
                    &format!("input replaced with {} chars", text.chars().count()),
                );
                self.replace_input(&text);
            }
            None if self.input.is_empty() => self.prefill_from_clipboard(),
            None => {}
        }
        self.post_requests();
    }

    /// Posts the requests the settings page queued to this window's mailbox; the window drains it on
    /// wake, once it is shown.
    fn post_requests(&self) {
        let Some(mailbox) = self.requests.as_ref() else {
            return;
        };
        let pending = std::mem::take(
            &mut *PENDING_REQUESTS
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for request in pending {
            mailbox.post(request);
        }
    }

    /// Loads what an offscreen render shows: the input and the model status. Nothing is translated or downloaded.
    pub fn prepare_snapshot(&mut self, text: Option<&str>) {
        self.refresh_model_status();
        if let Some(text) = text {
            self.replace_input(text);
        }
    }

    fn prefill_from_clipboard(&mut self) {
        let Some(text) = clipboard::get_text().filter(|text| !text.trim().is_empty()) else {
            return;
        };
        self.replace_input(&text);
        log::info("TRANSLATION", "input prefilled from clipboard");
    }

    fn replace_input(&mut self, text: &str) {
        self.cancel_translation();
        text.clone_into(&mut self.input);
        self.input_rev += 1;
        self.clear_result();
    }

    /// Re-reads whether the model's files are on disk. Metadata only; no hashing on the UI thread.
    fn refresh_model_status(&mut self) {
        self.model_installed = self.model.is_installed(&self.dirs.models_root);
    }

    /// Runs `use_engine` on the engine, or fails when `attach` has not created one.
    fn with_engine<T>(
        &self,
        use_engine: impl FnOnce(&TranslationEngine) -> Result<T, VnCoreError>,
    ) -> Result<T, VnCoreError> {
        match self.engine.as_ref() {
            Some(engine) => use_engine(engine),
            None => Err(VnCoreError::Failure(
                "translation engine is not attached".to_owned(),
            )),
        }
    }

    /// Cancels the running translation, if any. Its late events are then ignored.
    fn cancel_translation(&mut self) {
        let Some(job) = self.active_job.take() else {
            return;
        };
        if let Some(engine) = self.engine.as_ref() {
            engine.cancel(job);
        }
    }

    fn clear_result(&mut self) {
        self.result = None;
        self.preview = None;
        self.result_rev += 1;
        self.status = Status::Idle;
    }

    fn set_status(&mut self, text: String, tone: Tone) {
        self.status = Status::Text { text, tone };
    }

    /// The text the result area shows: the streaming preview while translating, else the result.
    fn shown_text(&self) -> Option<&str> {
        self.preview
            .as_deref()
            .or_else(|| self.result.as_ref().map(|shown| shown.display.as_str()))
    }

    /// The display name of a language code: "Detect automatically" for `auto`, else its English name.
    fn language_name(code: &str) -> String {
        if code == "auto" {
            tr("translation.autoDetect")
        } else {
            english_name(code).to_owned()
        }
    }

    /// Puts the model in one of the states the design board shows, for `--fixture ready|long|loading|error`: a source
    /// text (unless `keep_input`) translated to Portuguese, being translated, or timed out. Nothing is translated.
    fn apply_fixture(&mut self, name: &str, keep_input: bool) -> Result<(), String> {
        if !keep_input {
            self.replace_input(FIXTURE_TEXT);
        }
        "pt".clone_into(&mut self.target);
        match name {
            "ready" => {
                self.model_installed = true;
                self.result = Some(Shown {
                    raw: FIXTURE_RESULT.to_owned(),
                    display: FIXTURE_RESULT.to_owned(),
                });
            }
            "long" => {
                self.model_installed = true;
                self.result = Some(Shown {
                    raw: FIXTURE_LONG.to_owned(),
                    display: FIXTURE_LONG.to_owned(),
                });
            }
            "loading" => {
                self.active_job = Some(0);
                self.status = Status::Working {
                    since: Instant::now()
                        .checked_sub(std::time::Duration::from_secs(3))
                        .unwrap_or_else(Instant::now),
                };
            }
            "error" => self.set_status(tr("translation.timedOut"), Tone::Error),
            other => return Err(format!("unknown translation fixture '{other}'")),
        }
        Ok(())
    }

    fn status_line(&self) -> (String, Tone) {
        match &self.status {
            Status::Idle => self.idle_line(),
            Status::Working { since } => (
                tr("translation.workingElapsed")
                    .replace("{0}", &since.elapsed().as_secs().to_string()),
                Tone::Normal,
            ),
            Status::Text { text, tone } => (text.clone(), *tone),
        }
    }

    /// The window that owns file dialogs.
    fn hwnd(&self) -> HWND {
        self.hwnd as HWND
    }

    /// Whether a translation, download or import is running, so the window keeps polling while hidden.
    fn working(&self) -> bool {
        self.active_job.is_some() || self.busy()
    }

    fn idle_line(&self) -> (String, Tone) {
        if self.model_installed {
            return (tr("translation.modelReady"), Tone::Normal);
        }
        let missing = tr("translation.modelMissing");
        if self.model.can_download() {
            (format!("{missing} (Ctrl+D)"), Tone::Warning)
        } else {
            (missing, Tone::Warning)
        }
    }
}

impl Translation {
    /// Starts the engine and the mailboxes the worker threads post into; the window polls them.
    ///
    /// # Errors
    /// Returns a message when the engine cannot start or rejects its options.
    pub fn attach(&mut self) -> Result<(), String> {
        let engine = bridge::start(&self.dirs, &self.model.engine_id, std::ptr::null_mut())?;
        engine
            .configure(&self.configure_json)
            .map_err(|e| format!("translation options rejected: {e}"))?;
        self.engine = Some(engine);
        self.imports = Some(Mailbox::new(std::ptr::null_mut()));
        self.requests = Some(Mailbox::new(std::ptr::null_mut()));
        self.refresh_model_status();
        Ok(())
    }
}

/// Shows the translation window with `text` in its input, creating it on first use. Callable from
/// any thread: the window lives on the Slint thread.
pub fn show(settings: NotchSettings, text: Option<String>) {
    runtime::post(move || session::show(&settings, text));
}

/// Tells the window that the settings changed. Callable from any thread.
pub fn settings_changed() {
    runtime::post(session::settings_changed);
}

/// Closes the window and stops its engine at process exit. Runs on the Slint thread.
pub(crate) fn close_for_shutdown() {
    session::close_for_shutdown();
}

/// Renders the window offscreen to `path` at `scale` pixels per DIP, with `text` in its input.
///
/// # Errors
/// Returns a message when the model cannot be built or the image cannot be written.
pub fn write_snapshot(
    settings: &NotchSettings,
    path: &std::path::Path,
    scale: f32,
    (text, fixture): (Option<&str>, Option<&str>),
) -> Result<(), String> {
    let mut model = Translation::new(settings)?;
    model.attach()?;
    model.prepare_snapshot(text);
    if let Some(fixture) = fixture {
        model.apply_fixture(fixture, text.is_some())?;
    }
    session::write_snapshot(&model, path, scale)
}
