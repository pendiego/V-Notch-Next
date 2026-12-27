//! On-device voice typing: whisper.cpp, or OpenVINO on an Intel NPU, transcribes the default microphone and the text
//! is typed into the focused window. The speech engine and model are downloaded on request into
//! `%LOCALAPPDATA%\V-Notch\speech`.

#[cfg(windows)]
mod backend;
mod follow;
#[cfg(windows)]
mod hardware;
#[cfg(windows)]
mod install;
mod live;
#[cfg(windows)]
mod mic;
#[cfg(windows)]
pub mod mic_test;
#[cfg(windows)]
pub(crate) mod openvino;
#[cfg(all(test, windows))]
mod smoke;
#[cfg(windows)]
mod ptt;
#[cfg(windows)]
pub use ptt::{hotkey_gesture as ptt_hotkey_gesture, press as push_to_talk};
#[cfg(windows)]
mod transcribe;
#[cfg(windows)]
mod typing;
#[cfg(windows)]
pub(crate) mod whisper_worker;
#[cfg(windows)]
pub(crate) use hardware::{PROBE_FLAG, run_probe};

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::mpsc;
#[cfg(windows)]
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
#[cfg(windows)]
use std::thread;
#[cfg(windows)]
use std::time::{Duration, Instant};

use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use vnotch_core::speech::{CUSTOM_MODEL_ID, Layout, SpeechModel};

use crate::banner::AppNotice;
#[cfg(windows)]
use crate::{i18n, log};

pub use follow::{FollowState, follow_heard, follow_start, follow_state, follow_stop};
pub use live::{Live, LivePhase, is_showing, live};
pub use vnotch_core::speech::InstallState;

/// Flags the shortcut and the settings set on a running dictation.
#[cfg(windows)]
#[derive(Default)]
struct Control {
    /// Ends the recording; what was said is transcribed and typed.
    stop: AtomicBool,
    /// Set with `stop` to throw the recording away instead (voice typing was switched off).
    discard: AtomicBool,
}

/// The microphone a dictation records from: its endpoint id (empty = the default one) and gain.
#[cfg(windows)]
struct Input {
    device_id: String,
    gain: f32,
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Output {
    Type,
    Copy,
    Both,
}

#[cfg(windows)]
fn output(settings: &NotchSettings) -> Output {
    match settings.speech_to_text_output.as_str() {
        "copy" => Output::Copy,
        "both" => Output::Both,
        _ => Output::Type,
    }
}

#[cfg(windows)]
enum Phase {
    Idle,
    /// Recording. `gesture` is the shortcut that started it, kept registered so the same keys stop it even when the
    /// settings change meanwhile.
    Listening {
        control: Arc<Control>,
        gesture: String,
    },
    Transcribing,
    /// The teleprompter is listening; dictation waits until it ends.
    Following {
        control: Arc<Control>,
    },
}

#[cfg(windows)]
static PHASE: Mutex<Phase> = Mutex::new(Phase::Idle);
/// Banner notices for the user, taken by the shell's banner tick.
#[cfg(windows)]
static NOTICES: Mutex<Vec<AppNotice>> = Mutex::new(Vec::new());

#[cfg(windows)]
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The folder layout under `%LOCALAPPDATA%\V-Notch`, or `None` when that folder is unknown.
#[cfg(windows)]
fn layout() -> Option<Layout> {
    crate::settings::local_dir().map(|dir| Layout::new(dir.join(vnotch_core::speech::DIR_NAME)))
}

#[cfg(windows)]
fn notify(title: &str, body: &str) {
    lock(&NOTICES).push(AppNotice {
        app_id: String::new(),
        app_name: vnotch_core::branding::DISPLAY_NAME.to_owned(),
        title: title.to_owned(),
        body: body.to_owned(),
        logo: None,
        action: None,
    });
    crate::notch::wake();
}

#[cfg(windows)]
fn selected(settings: &NotchSettings) -> &'static SpeechModel {
    vnotch_core::speech::model(&settings.speech_to_text_model)
}

#[cfg(windows)]
const CUSTOM_CACHE_FOR: Duration = Duration::from_secs(1);
/// Last custom model check: when, the path, and whether it is a readable ggml model.
#[cfg(windows)]
static CUSTOM_CACHE: Mutex<Option<(Instant, String, bool)>> = Mutex::new(None);

/// Whether `path` names a file whose first bytes are the whisper.cpp ggml model magic. Cached for about a second.
#[must_use]
#[cfg(windows)]
pub fn custom_model_ok(path: &str) -> bool {
    let mut cache = lock(&CUSTOM_CACHE);
    if let Some((at, cached, ok)) = cache.as_ref()
        && cached == path
        && at.elapsed() < CUSTOM_CACHE_FOR
    {
        return *ok;
    }
    let ok = !path.trim().is_empty() && {
        use std::io::Read;
        std::fs::File::open(path)
            .and_then(|mut file| {
                let mut header = [0_u8; 4];
                file.read_exact(&mut header).map(|()| header)
            })
            .is_ok_and(|header| vnotch_core::speech::is_ggml_model(&header))
    };
    *cache = Some((Instant::now(), path.to_owned(), ok));
    ok
}

/// Where the speech engine for a user-provided model file stands.
#[must_use]
#[cfg(windows)]
pub fn custom_engine_state() -> InstallState {
    install::engine_state(backend::ggml())
}

/// Bytes the speech engine for a user-provided model file takes on disk.
#[must_use]
#[cfg(windows)]
pub fn custom_engine_bytes() -> u64 {
    backend::ggml().engine().asset.size_bytes
}

/// Runs the one-time engine detection ahead of the first dictation, which would otherwise lose the start of the speech.
#[cfg(windows)]
pub fn warm_backend() {
    backend::detect();
}

/// Where the selected model's files stand. Cheap: the disk check is cached for about a second.
#[must_use]
#[cfg(windows)]
pub fn install_state(settings: &NotchSettings) -> InstallState {
    if settings.speech_to_text_model == CUSTOM_MODEL_ID {
        if custom_model_ok(&settings.speech_to_text_custom_model) {
            custom_engine_state()
        } else {
            InstallState::Missing
        }
    } else {
        install::state(selected(settings))
    }
}

/// Where model `id`'s files stand, whichever model is selected.
#[must_use]
#[cfg(windows)]
pub fn model_state(id: &str) -> InstallState {
    install::state(vnotch_core::speech::model(id))
}

/// Points the selection at an installed model when the stored one is missing but another model is on disk.
#[cfg(windows)]
pub fn reconcile_model(settings: &mut NotchSettings) {
    if install_state(settings) == InstallState::Installed {
        return;
    }
    if let Some(model) = vnotch_core::speech::MODELS
        .iter()
        .find(|m| matches!(model_state(m.id), InstallState::Installed))
    {
        model.id.clone_into(&mut settings.speech_to_text_model);
        return;
    }
    if !settings.speech_to_text_custom_model.trim().is_empty()
        && custom_model_ok(&settings.speech_to_text_custom_model)
        && custom_engine_state() == InstallState::Installed
    {
        CUSTOM_MODEL_ID.clone_into(&mut settings.speech_to_text_model);
    }
}

#[must_use]
#[cfg(windows)]
pub fn model_size(id: &str) -> u64 {
    let model = vnotch_core::speech::model(id);
    let preferred = backend::detect();
    let backend = layout()
        .and_then(|l| install::installed_backend(&l, model, preferred))
        .unwrap_or(preferred);
    vnotch_core::speech::model_bytes(model, backend)
}

#[cfg(windows)]
fn install_guards(settings: &NotchSettings) -> Result<(), &'static str> {
    if settings.enable_local_only_mode {
        return Err("speech.install.localOnly");
    }
    if !vc_runtime_present() {
        return Err("speech.install.vcRuntime");
    }
    if !matches!(*lock(&PHASE), Phase::Idle) {
        return Err("speech.install.busy");
    }
    Ok(())
}

/// Starts downloading and installing the speech engine (when missing) and model `id` in the background.
///
/// # Errors
/// Returns the i18n key of the reason: local-only mode blocks downloads, the Microsoft Visual C++ runtime the engine
/// needs is missing, or a download or dictation is running.
#[cfg(windows)]
pub fn start_install_model(settings: &NotchSettings, id: &str) -> Result<(), &'static str> {
    install_guards(settings)?;
    install::start(install::Target::Model(vnotch_core::speech::model(id)))
}

/// Starts downloading the speech engine for a user-provided model file in the background.
///
/// # Errors
/// Returns the i18n key of the reason: local-only mode blocks downloads, the Microsoft Visual C++ runtime the engine
/// needs is missing, or a download or dictation is running.
#[cfg(windows)]
pub fn start_install_engine(settings: &NotchSettings) -> Result<(), &'static str> {
    install_guards(settings)?;
    install::start(install::Target::Engine(backend::ggml()))
}

/// Whether the 64-bit Microsoft Visual C++ runtime DLLs whisper.cpp links against are in System32.
#[cfg(windows)]
fn vc_runtime_present() -> bool {
    const DLLS: [&str; 4] = [
        "msvcp140.dll",
        "vcruntime140.dll",
        "vcruntime140_1.dll",
        "vcomp140.dll",
    ];
    let Some(root) = std::env::var_os("SystemRoot") else {
        return true;
    };
    let system32 = std::path::Path::new(&root).join("System32");
    DLLS.iter().all(|dll| system32.join(dll).is_file())
}

/// Asks a running install to stop; its partial files are removed.
#[cfg(windows)]
pub fn cancel_install() {
    install::cancel();
}

/// Deletes model `id` only, and the engine with it once no model is left.
///
/// # Errors
/// Returns the i18n key of the reason: dictation or a download is running, or the files could not be deleted.
#[cfg(windows)]
pub fn remove(id: &str, keep_engine: bool) -> Result<(), &'static str> {
    let phase = lock(&PHASE);
    if !matches!(*phase, Phase::Idle) {
        return Err("speech.install.busy");
    }
    install::remove(vnotch_core::speech::model(id), keep_engine)
}

#[must_use]
#[cfg(windows)]
pub fn is_listening() -> bool {
    matches!(*lock(&PHASE), Phase::Listening { .. })
}

/// The voice-typing shortcut: starts recording, or stops it and types what was said. Presses while the
/// transcription runs are ignored.
#[cfg(windows)]
pub fn toggle(settings: &NotchSettings) {
    let mut phase = lock(&PHASE);
    match &*phase {
        Phase::Transcribing | Phase::Following { .. } => {}
        Phase::Listening { control, .. } => control.stop.store(true, Ordering::Release),
        Phase::Idle => {
            if let Some(control) = listen(settings) {
                *phase = Phase::Listening {
                    control,
                    gesture: settings.speech_to_text_hotkey.clone(),
                };
            }
        }
    }
}

/// Starts a dictation with the settings' model and language, telling the user how it went. Returns the flag that
/// ends the recording, or `None` when nothing started.
#[cfg(windows)]
fn listen(settings: &NotchSettings) -> Option<Arc<Control>> {
    if !settings.speech_to_text_enabled || install_state(settings) != InstallState::Installed {
        notify(
            &i18n::tr("speech.error.title"),
            &i18n::tr("speech.error.notInstalled"),
        );
        return None;
    }
    let Some(layout) = layout() else {
        notify(
            &i18n::tr("speech.error.title"),
            &i18n::tr("speech.error.notInstalled"),
        );
        return None;
    };
    let options = options(&layout, settings);
    let input = Input {
        device_id: settings.speech_to_text_microphone.clone(),
        gain: settings.speech_to_text_input_gain as f32,
    };
    match start_session(options, input, output(settings)) {
        Ok(control) => Some(control),
        Err(reason) => {
            log::error("SPEECH", &format!("microphone not started: {reason}"));
            notify(
                &i18n::tr("speech.error.title"),
                &i18n::tr("speech.error.mic"),
            );
            None
        }
    }
}

/// Ends the recording in progress; what was said is transcribed and typed (the pill's stop button).
#[cfg(windows)]
pub fn stop() {
    if let Phase::Listening { control, .. } = &*lock(&PHASE) {
        control.stop.store(true, Ordering::Release);
    }
}

/// Throws the recording in progress away (the pill's cancel button, and voice typing switched off).
#[cfg(windows)]
pub fn cancel() {
    if let Phase::Listening { control, .. } = &*lock(&PHASE) {
        control.discard.store(true, Ordering::Release);
        control.stop.store(true, Ordering::Release);
    }
}

/// Follows a settings change: switching voice typing off throws away a recording in progress.
#[cfg(windows)]
pub fn apply_settings(settings: &NotchSettings) {
    if !settings.speech_to_text_enabled {
        cancel();
        follow_stop();
    }
}

/// The shortcut text to register: while a dictation records, the shortcut that started it (so it can always be
/// stopped); otherwise the settings' one when voice typing is on and its model installed, else empty.
#[must_use]
#[cfg(windows)]
pub fn hotkey_gesture(settings: &NotchSettings) -> String {
    if let Phase::Listening { gesture, .. } = &*lock(&PHASE) {
        return gesture.clone();
    }
    if settings.speech_to_text_enabled && install_state(settings) == InstallState::Installed {
        settings.speech_to_text_hotkey.clone()
    } else {
        String::new()
    }
}

/// The notices voice typing raised since the last call, for the banner.
#[must_use]
#[cfg(windows)]
pub fn take_notices() -> Vec<AppNotice> {
    std::mem::take(&mut *lock(&NOTICES))
}

#[cfg(windows)]
fn options(layout: &Layout, settings: &NotchSettings) -> transcribe::Options {
    if settings.speech_to_text_model == CUSTOM_MODEL_ID {
        let path = std::path::PathBuf::from(&settings.speech_to_text_custom_model);
        let model_bytes = std::fs::metadata(&path).map_or(0, |meta| meta.len());
        return transcribe::Options {
            backend: backend::ggml(),
            model_path: path,
            model_bytes,
            language: settings.speech_to_text_language.clone(),
        };
    }
    let model = selected(settings);
    let preferred = backend::detect();
    let backend = install::installed_backend(layout, model, preferred).unwrap_or(preferred);
    let model_path = if backend.uses_ggml() {
        layout.model_path(model)
    } else {
        layout.ov_model_dir(model)
    };
    transcribe::Options {
        backend,
        model_path,
        model_bytes: model.asset.size_bytes,
        language: settings.speech_to_text_language.clone(),
    }
}

/// Spawns the dictation worker and waits until the microphone is open. Returns the flags that end the recording.
#[cfg(windows)]
fn start_session(
    options: transcribe::Options,
    input: Input,
    output: Output,
) -> Result<Arc<Control>, String> {
    let layout = layout().ok_or("no local app data directory")?;
    let control = Arc::new(Control::default());
    let worker_control = Arc::clone(&control);
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    thread::Builder::new()
        .name("speech".to_owned())
        .spawn(move || session(&layout, &options, &input, &worker_control, &ready_tx, output))
        .map_err(|e| format!("speech thread: {e}"))?;
    ready_rx
        .recv()
        .map_err(|_| "the speech thread ended before it started".to_owned())??;
    Ok(control)
}

/// The dictation worker: records until stopped, transcribes, then types the text. Afterwards the shortcut is
/// registered again from the current settings, which may have changed while it recorded.
#[cfg(windows)]
fn session(
    layout: &Layout,
    options: &transcribe::Options,
    input: &Input,
    control: &Control,
    ready: &mpsc::SyncSender<Result<(), String>>,
    output: Output,
) {
    // The engine starts loading now, so it is ready by the time the user stops talking.
    let mut pending = transcribe::prepare(layout, options);
    let capture = match mic::Capture::open(&input.device_id, input.gain) {
        Ok(capture) => capture,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let rate = capture.rate();
    let mut meter = live::Meter::new();
    live::begin();
    let _ = ready.send(Ok(()));
    let recorded = capture.record(&control.stop, vnotch_core::speech::MAX_RECORDING_SECS, |samples, from| {
        let levels = meter.feed(&samples[from..]);
        live::update(levels, pending.partial(samples, rate));
    });
    if control.discard.load(Ordering::Acquire) {
        log::info("SPEECH", "recording discarded");
        live::end();
    } else {
        *lock(&PHASE) = Phase::Transcribing;
        live::transcribing();
        if !deliver(transcribe_recording(layout, pending, options, recorded), output) {
            live::end();
        }
    }
    *lock(&PHASE) = Phase::Idle;
    crate::settings_ui::live::refresh_subscribers();
}

#[cfg(windows)]
fn transcribe_recording(
    layout: &Layout,
    pending: transcribe::Pending,
    options: &transcribe::Options,
    recorded: Result<(Vec<f32>, u32), String>,
) -> Result<String, &'static str> {
    match recorded {
        Ok((samples, rate)) => {
            transcribe::finish(layout, pending, &samples, rate, options)
        }
        Err(reason) => {
            log::error("SPEECH", &format!("recording failed: {reason}"));
            Err("speech.error.mic")
        }
    }
}

/// Sends the transcript where `output` says, or tells the user why there is none. A window that refuses the keys
/// gets the text on the clipboard instead, so the dictation is not lost. Returns whether it left a `Done` state
/// showing the transcript and its Copy button.
#[cfg(windows)]
fn deliver(outcome: Result<String, &'static str>, output: Output) -> bool {
    match outcome {
        Ok(text) if text.is_empty() => {
            notify(&i18n::tr("speech.noSpeech"), "");
            false
        }
        Ok(text) => {
            log::info(
                "SPEECH",
                &format!("delivering {} characters ({output:?})", text.chars().count()),
            );
            if output == Output::Copy {
                if crate::clipboard::set_text(&text) {
                    live::done(text, true);
                    return true;
                }
                notify(
                    &i18n::tr("speech.error.title"),
                    &i18n::tr("speech.error.copy"),
                );
                return false;
            }
            let copied = if typing::type_text(&text) {
                output == Output::Both && crate::clipboard::set_text(&text)
            } else {
                log::error("SPEECH", "the focused window did not take the typed text");
                let copied = crate::clipboard::set_text(&text);
                notify(
                    &i18n::tr("speech.error.title"),
                    &i18n::tr(if copied {
                        "speech.error.typingCopied"
                    } else {
                        "speech.error.typing"
                    }),
                );
                copied
            };
            live::done(text, copied);
            true
        }
        Err(key) => {
            notify(&i18n::tr("speech.error.title"), &i18n::tr(key));
            false
        }
    }
}

/// Whether the pill or strip is showing the finished transcript with its Copy button.
#[must_use]
#[cfg(windows)]
pub fn transcript_done() -> bool {
    live().is_some_and(|l| l.phase == LivePhase::Done)
}

/// Copies the finished transcript to the clipboard and shows the check on the notch.
#[cfg(windows)]
pub fn copy_transcript() {
    let Some(text) = live::transcript() else {
        return;
    };
    if crate::clipboard::set_text(&text) {
        live::mark_copied();
    } else {
        notify(
            &i18n::tr("speech.error.title"),
            &i18n::tr("speech.error.copy"),
        );
    }
}

/// Hides the finished transcript from the notch early (the copy button's cross).
#[cfg(windows)]
pub fn dismiss_transcript() {
    if transcript_done() {
        live::end();
    }
}

#[cfg(not(windows))]
pub mod mic_test {
    /// Microphone tests need Windows.
    ///
    /// # Errors
    /// Always fails on this platform.
    pub const fn start(_device_id: &str) -> Result<(), &'static str> {
        Err("speech.error.mic")
    }

    pub const fn stop() {}

    #[must_use]
    pub const fn is_running() -> bool {
        false
    }

    #[must_use]
    pub const fn level(_gain: f64) -> Option<f32> {
        None
    }
}

#[cfg(not(windows))]
mod stub {
    use super::{AppNotice, InstallState, NotchSettings};

    #[must_use]
    pub const fn install_state(_settings: &NotchSettings) -> InstallState {
        InstallState::Missing
    }

    #[must_use]
    pub const fn model_state(_id: &str) -> InstallState {
        InstallState::Missing
    }

    #[must_use]
    pub const fn custom_model_ok(_path: &str) -> bool {
        false
    }

    #[must_use]
    pub const fn custom_engine_state() -> InstallState {
        InstallState::Missing
    }

    #[must_use]
    pub const fn custom_engine_bytes() -> u64 {
        0
    }

    pub const fn reconcile_model(_settings: &mut NotchSettings) {}

    /// The model's catalog size.
    #[must_use]
    pub fn model_size(id: &str) -> u64 {
        vnotch_core::speech::model(id).asset.size_bytes
    }

    /// Voice typing needs Windows.
    ///
    /// # Errors
    /// Always fails on this platform.
    pub const fn start_install_model(_settings: &NotchSettings, _id: &str) -> Result<(), &'static str> {
        Err("speech.install.failed")
    }

    /// Voice typing needs Windows.
    ///
    /// # Errors
    /// Always fails on this platform.
    pub const fn start_install_engine(_settings: &NotchSettings) -> Result<(), &'static str> {
        Err("speech.install.failed")
    }

    pub const fn cancel_install() {}

    /// Nothing is installed on this platform.
    ///
    /// # Errors
    /// Always fails on this platform.
    pub const fn remove(_id: &str, _keep_engine: bool) -> Result<(), &'static str> {
        Err("speech.remove.failed")
    }

    #[must_use]
    pub const fn is_listening() -> bool {
        false
    }

    pub const fn toggle(_settings: &NotchSettings) {}

    pub const fn stop() {}

    pub const fn cancel() {}

    pub const fn apply_settings(_settings: &NotchSettings) {}

    #[must_use]
    pub const fn hotkey_gesture(_settings: &NotchSettings) -> String {
        String::new()
    }

    #[must_use]
    pub const fn transcript_done() -> bool {
        false
    }

    pub const fn copy_transcript() {}

    pub const fn dismiss_transcript() {}

    #[must_use]
    pub const fn take_notices() -> Vec<AppNotice> {
        Vec::new()
    }
}

#[cfg(not(windows))]
pub use stub::{
    apply_settings, cancel, cancel_install, copy_transcript, custom_engine_bytes,
    custom_engine_state, custom_model_ok, dismiss_transcript, hotkey_gesture, install_state,
    is_listening, model_size, model_state, reconcile_model, remove, start_install_engine,
    start_install_model, stop, take_notices, toggle, transcript_done,
};
