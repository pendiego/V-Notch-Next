//! On-device voice typing: whisper.cpp, or OpenVINO on an Intel NPU, transcribes the default microphone and the text
//! is typed into the focused window. The speech engine and model are downloaded on request into
//! `%LOCALAPPDATA%\V-Notch\speech`.

#[cfg(windows)]
mod backend;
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
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::mpsc;
#[cfg(windows)]
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
#[cfg(windows)]
use std::thread;

use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use vnotch_core::speech::{Layout, SpeechModel};

use crate::banner::AppNotice;
#[cfg(windows)]
use crate::{i18n, log};

pub use live::{Live, LivePhase, is_live, live};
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
enum Phase {
    Idle,
    /// Recording. `gesture` is the shortcut that started it, kept registered so the same keys stop it even when the
    /// settings change meanwhile.
    Listening {
        control: Arc<Control>,
        gesture: String,
    },
    Transcribing,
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
}

#[cfg(windows)]
fn selected(settings: &NotchSettings) -> &'static SpeechModel {
    vnotch_core::speech::model(&settings.speech_to_text_model)
}

/// Where the selected model's files stand. Cheap: the disk check is cached for about a second.
#[must_use]
#[cfg(windows)]
pub fn install_state(settings: &NotchSettings) -> InstallState {
    install::state(selected(settings))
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
    if matches!(model_state(&settings.speech_to_text_model), InstallState::Installed) {
        return;
    }
    let Some(model) = vnotch_core::speech::MODELS
        .iter()
        .find(|m| matches!(model_state(m.id), InstallState::Installed))
    else {
        return;
    };
    model.id.clone_into(&mut settings.speech_to_text_model);
}

/// Bytes model `id` takes on disk for the detected backend (what installing it downloads, engine apart).
#[must_use]
#[cfg(windows)]
pub fn model_size(id: &str) -> u64 {
    vnotch_core::speech::model_bytes(vnotch_core::speech::model(id), backend::detect())
}

/// Starts downloading and installing the speech engine (when missing) and model `id` in the background.
///
/// # Errors
/// Returns the i18n key of the reason: local-only mode blocks downloads, the Microsoft Visual C++ runtime the engine
/// needs is missing, or a download or dictation is running.
#[cfg(windows)]
pub fn start_install_model(settings: &NotchSettings, id: &str) -> Result<(), &'static str> {
    if settings.enable_local_only_mode {
        return Err("speech.install.localOnly");
    }
    if !vc_runtime_present() {
        return Err("speech.install.vcRuntime");
    }
    if !matches!(*lock(&PHASE), Phase::Idle) {
        return Err("speech.install.busy");
    }
    install::start(vnotch_core::speech::model(id))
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
pub fn remove(id: &str) -> Result<(), &'static str> {
    let phase = lock(&PHASE);
    if !matches!(*phase, Phase::Idle) {
        return Err("speech.install.busy");
    }
    install::remove(vnotch_core::speech::model(id))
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
        Phase::Transcribing => {}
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
    let options = transcribe::Options {
        model: selected(settings),
        language: settings.speech_to_text_language.clone(),
    };
    let input = Input {
        device_id: settings.speech_to_text_microphone.clone(),
        gain: settings.speech_to_text_input_gain as f32,
    };
    match start_session(options, input) {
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

/// Spawns the dictation worker and waits until the microphone is open. Returns the flags that end the recording.
#[cfg(windows)]
fn start_session(options: transcribe::Options, input: Input) -> Result<Arc<Control>, String> {
    let layout = layout().ok_or("no local app data directory")?;
    let control = Arc::new(Control::default());
    let worker_control = Arc::clone(&control);
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    thread::Builder::new()
        .name("speech".to_owned())
        .spawn(move || session(&layout, &options, &input, &worker_control, &ready_tx))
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
    let recorded = capture.record(&control.stop, |samples, from| {
        let levels = meter.feed(&samples[from..]);
        live::update(levels, pending.partial(samples, rate));
    });
    if control.discard.load(Ordering::Acquire) {
        log::info("SPEECH", "recording discarded");
    } else {
        *lock(&PHASE) = Phase::Transcribing;
        live::transcribing();
        deliver(transcribe_recording(layout, pending, options, recorded));
    }
    live::end();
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

/// Types the transcript, or tells the user why there is none. A window that refuses the keys gets the text on the
/// clipboard instead, so the dictation is not lost.
#[cfg(windows)]
fn deliver(outcome: Result<String, &'static str>) {
    match outcome {
        Ok(text) if text.is_empty() => notify(&i18n::tr("speech.noSpeech"), ""),
        Ok(text) => {
            log::info(
                "SPEECH",
                &format!("typing {} characters", text.chars().count()),
            );
            if !typing::type_text(&text) {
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
            }
        }
        Err(key) => notify(&i18n::tr("speech.error.title"), &i18n::tr(key)),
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

    pub const fn cancel_install() {}

    /// Nothing is installed on this platform.
    ///
    /// # Errors
    /// Always fails on this platform.
    pub const fn remove(_id: &str) -> Result<(), &'static str> {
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
    pub const fn take_notices() -> Vec<AppNotice> {
        Vec::new()
    }
}

#[cfg(not(windows))]
pub use stub::{
    apply_settings, cancel, cancel_install, hotkey_gesture, install_state, is_listening,
    model_size, model_state, reconcile_model, remove, start_install_model, stop, take_notices,
    toggle,
};
