//! Translation window: text in, translated text out, through the on-device translation engine.
//!
//! The model keeps the input, the result and the running jobs. Keys and pointer events are in
//! `controls`, engine jobs and their events in `jobs`, and drawing in `view`.

pub(crate) mod bridge;
mod controls;
pub(crate) mod hardware;
mod jobs;
pub(crate) mod math;
pub(crate) mod model_status;
mod models;
mod status;
mod view;
pub(crate) mod wire;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use vnotch_core::VnCoreError;
use vnotch_core::settings::model::NotchSettings;
use vnotch_core::settings::{NetworkPrivacyFlags, network_privacy_allows};
use vnotch_core::translation::{PromptKind, english_name, normalize_language};
use vnotch_rust::sys::m11::engine::TranslationEngine;
use windows::core::Result as ComResult;
use windows_sys::Win32::Foundation::HWND;

use crate::draw::DrawCx;
use crate::hub;
use crate::i18n::tr;
use crate::log;
use crate::settings_ui::live;
use crate::window_kit::clipboard;
use crate::window_kit::editor::TextEditor;
use crate::window_kit::ime::Composition;
use crate::window_kit::mailbox::Mailbox;
use crate::window_kit::popup::{Event, Handler, Host, Placement, SizeDip, Spec};
use crate::window_kit::text::Layout;

use bridge::Dirs;
use math::scroll_to_show;
use model_status::Model;
use models::ImportResult;
pub use models::ModelRequest;
use status::{Status, Tone, Transfer};

const WIDTH: f32 = 560.0;
const HEIGHT: f32 = 372.0;

/// Size and placement of the translation window.
pub const SPEC: Spec = Spec {
    size: (WIDTH, HEIGHT),
    corner_radius: 22.0,
    placement: Placement {
        min_top: 120.0,
        top_fraction: 0.0,
    },
};

const CARET_TIMER: usize = 1;
/// Refreshes the elapsed time and checks the timeout while a translation runs.
const TICK_TIMER: usize = 2;
const TICK_MS: u32 = 1000;
const CARET_BLINK_MS: u32 = 500;
/// Result scroll per wheel notch, in DIPs.
const SCROLL_STEP: f32 = 24.0;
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
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent state flags for downloads, model status, caret, and drag"
)]
pub struct Translation {
    dirs: Dirs,
    model: Model,
    configure_json: String,
    timeout_ms: u32,
    downloads_allowed: bool,
    source: String,
    target: String,
    format: ResultFormat,
    input: TextEditor,
    composition: Option<Composition>,
    input_scroll: f32,
    result: Option<Shown>,
    preview: Option<String>,
    result_scroll: f32,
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
    hwnd: isize,
    model_installed: bool,
    caret_visible: bool,
    dragging: bool,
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
            input: TextEditor::new(),
            composition: None,
            input_scroll: 0.0,
            result: None,
            preview: None,
            result_scroll: 0.0,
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
            caret_visible: false,
            dragging: false,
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
        self.input.set_text(text);
        self.clear_result();
        self.follow_caret();
    }

    fn on_focus(&mut self, host: Host, focused: bool) {
        self.caret_visible = focused;
        if focused {
            host.set_timer(CARET_TIMER, CARET_BLINK_MS);
        } else {
            host.kill_timer(CARET_TIMER);
        }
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
        self.result_scroll = 0.0;
        self.status = Status::Idle;
    }

    fn set_status(&mut self, text: String, tone: Tone) {
        self.status = Status::Text { text, tone };
    }

    /// Scrolls the input so the caret is visible.
    fn follow_caret(&mut self) {
        let text = self.input.text();
        if text.is_empty() {
            self.input_scroll = 0.0;
            return;
        }
        let Ok(layout) = Layout::new(text, view::INPUT_FACE, Some(view::INPUT_INNER.2)) else {
            return;
        };
        let index = self.input.utf16_index(self.input.caret());
        let Ok((_, top, height)) = layout.caret(index) else {
            return;
        };
        self.input_scroll = scroll_to_show(
            self.input_scroll,
            (top, height),
            layout.height(),
            view::INPUT_INNER.3,
        );
    }

    fn result_content_height(&self) -> Option<f32> {
        let text = self.shown_text()?;
        Layout::new(text, view::result_face(text), Some(view::RESULT_INNER.2))
            .ok()
            .map(|layout| layout.height())
    }

    /// The text the result area shows: the streaming preview while translating, else the result.
    fn shown_text(&self) -> Option<&str> {
        self.preview
            .as_deref()
            .or_else(|| self.result.as_ref().map(|shown| shown.display.as_str()))
    }

    fn language_pair(&self) -> String {
        let source = if self.source == "auto" {
            tr("translation.autoDetect")
        } else {
            english_name(&self.source).to_owned()
        };
        format!("{source} → {}", english_name(&self.target))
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

    fn hwnd(&self) -> HWND {
        self.hwnd as HWND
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

impl Handler for Translation {
    fn attach(&mut self, hwnd: HWND) -> Result<(), String> {
        let engine = bridge::start(&self.dirs, &self.model.engine_id, hwnd)?;
        engine
            .configure(&self.configure_json)
            .map_err(|e| format!("translation options rejected: {e}"))?;
        self.engine = Some(engine);
        self.hwnd = hwnd as isize;
        self.imports = Some(Mailbox::new(hwnd));
        self.requests = Some(Mailbox::new(hwnd));
        self.refresh_model_status();
        Ok(())
    }

    fn paint(&mut self, cx: &DrawCx<'_>, size: SizeDip, host: Host) -> ComResult<()> {
        let title = tr("translation.title");
        let languages = self.language_pair();
        let (status, tone) = self.status_line();
        let card = self.card();
        let buttons: Vec<String> = self.actions().into_iter().map(|(_, label)| label).collect();
        let frame = view::Frame {
            size,
            title: &title,
            languages: &languages,
            input: &self.input,
            composition: self.composition.as_ref(),
            placeholder: view::PLACEHOLDER_TEXT,
            caret_visible: self.caret_visible,
            input_scroll: self.input_scroll,
            result: self.shown_text(),
            result_scroll: self.result_scroll,
            status: &status,
            tone,
            card: card.as_ref(),
            buttons: &buttons,
        };
        let caret = view::paint(cx, &frame)?;
        host.set_ime_caret(caret);
        Ok(())
    }

    fn event(&mut self, host: Host, event: Event) {
        match event {
            Event::Key { key, mods } => self.on_key(host, key, mods),
            Event::Char(c) => self.on_char(c),
            Event::Text(text) => self.insert_text(&text),
            Event::Composition(composition) => self.composition = composition,
            Event::Mouse { kind, x, y, mods } => self.on_mouse(kind, (x, y), mods.shift),
            Event::Wheel { lines } => self.scroll_result(-lines * SCROLL_STEP),
            Event::Timer(CARET_TIMER) => self.caret_visible = !self.caret_visible,
            Event::Timer(TICK_TIMER) => self.on_tick(host),
            Event::Timer(_) | Event::Leave => {}
            Event::Wake => self.drain(host),
            Event::Focus(focused) => self.on_focus(host, focused),
            Event::Settings => self.apply_settings(&live::current()),
        }
    }
}
