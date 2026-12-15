//! On-device voice typing: whisper.cpp transcribes the default microphone and the text is typed into the focused
//! window. The speech engine and model are downloaded on request into `%LOCALAPPDATA%\V-Notch\speech`.

#[cfg(windows)]
mod install;
#[cfg(windows)]
mod mic;
#[cfg(all(test, windows))]
mod smoke;
#[cfg(windows)]
mod transcribe;
#[cfg(windows)]
mod typing;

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

/// Where the speech model files stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallState {
    /// Nothing, or only part of the files, is installed.
    Missing,
    /// The files are downloading; `done` of `total` bytes so far.
    Downloading {
        /// Bytes fetched so far.
        done: u64,
        /// Bytes the whole download takes.
        total: u64,
    },
    /// Engine and model are installed and verified.
    Installed,
    /// The last install failed; the text is the i18n key of the reason.
    Failed(&'static str),
}

/// What the dictation worker is doing.
#[cfg(windows)]
enum Phase {
    Idle,
    /// Recording; setting the flag ends the recording.
    Listening(Arc<AtomicBool>),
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

/// The model the settings select.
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

/// Starts downloading and installing the speech engine (when missing) and the selected model in the background.
///
/// # Errors
/// Returns the i18n key of the reason: local-only mode blocks downloads, the Microsoft Visual C++ runtime the engine
/// needs is missing, or a download or dictation is running.
#[cfg(windows)]
pub fn start_install(settings: &NotchSettings) -> Result<(), &'static str> {
    if settings.enable_local_only_mode {
        return Err("speech.install.localOnly");
    }
    if !vc_runtime_present() {
        return Err("speech.install.vcRuntime");
    }
    if !matches!(*lock(&PHASE), Phase::Idle) {
        return Err("speech.install.busy");
    }
    install::start(selected(settings))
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

/// Deletes the selected model, and the engine with it once no model is left.
///
/// # Errors
/// Returns the i18n key of the reason: dictation or a download is running, or the files could not be deleted.
#[cfg(windows)]
pub fn remove(settings: &NotchSettings) -> Result<(), &'static str> {
    let phase = lock(&PHASE);
    if !matches!(*phase, Phase::Idle) {
        return Err("speech.install.busy");
    }
    install::remove(selected(settings))
}

/// Whether the microphone is being recorded.
#[must_use]
#[cfg(windows)]
pub fn is_listening() -> bool {
    matches!(*lock(&PHASE), Phase::Listening(_))
}

/// The voice-typing shortcut: starts recording, or stops it and types what was said. Presses while the
/// transcription runs are ignored.
#[cfg(windows)]
pub fn toggle(settings: &NotchSettings) {
    let mut phase = lock(&PHASE);
    match &*phase {
        Phase::Transcribing => {}
        Phase::Listening(stop) => stop.store(true, Ordering::Release),
        Phase::Idle => {
            if let Some(stop) = listen(settings) {
                *phase = Phase::Listening(stop);
            }
        }
    }
}

/// Starts a dictation with the settings' model and language, telling the user how it went. Returns the flag that
/// ends the recording, or `None` when nothing started.
#[cfg(windows)]
fn listen(settings: &NotchSettings) -> Option<Arc<AtomicBool>> {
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
    match start_session(options) {
        Ok(stop) => {
            notify(
                &i18n::tr("speech.listening.title"),
                &i18n::tr("speech.listening.body"),
            );
            Some(stop)
        }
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

/// The shortcut text to register: the settings' one when voice typing is on and installed, else empty.
#[must_use]
#[cfg(windows)]
pub fn hotkey_gesture(settings: &NotchSettings) -> String {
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

/// Spawns the dictation worker and waits until the microphone is open. Returns the flag that ends the recording.
#[cfg(windows)]
fn start_session(options: transcribe::Options) -> Result<Arc<AtomicBool>, String> {
    let layout = layout().ok_or("no local app data directory")?;
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    thread::Builder::new()
        .name("speech".to_owned())
        .spawn(move || session(&layout, &options, &worker_stop, &ready_tx))
        .map_err(|e| format!("speech thread: {e}"))?;
    ready_rx
        .recv()
        .map_err(|_| "the speech thread ended before it started".to_owned())??;
    Ok(stop)
}

/// The dictation worker: records until stopped, transcribes, then types the text.
#[cfg(windows)]
fn session(
    layout: &Layout,
    options: &transcribe::Options,
    stop: &AtomicBool,
    ready: &mpsc::SyncSender<Result<(), String>>,
) {
    let capture = match mic::Capture::open() {
        Ok(capture) => capture,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    let recorded = capture.record(stop);
    *lock(&PHASE) = Phase::Transcribing;
    let outcome = match recorded {
        Ok((samples, rate)) => {
            notify(&i18n::tr("speech.transcribing"), "");
            transcribe::run(layout, &samples, rate, options)
        }
        Err(reason) => {
            log::error("SPEECH", &format!("recording failed: {reason}"));
            Err("speech.error.mic")
        }
    };
    deliver(outcome);
    *lock(&PHASE) = Phase::Idle;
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
mod stub {
    use super::{AppNotice, InstallState, NotchSettings};

    /// Voice typing needs Windows.
    #[must_use]
    pub const fn install_state(_settings: &NotchSettings) -> InstallState {
        InstallState::Missing
    }

    /// Voice typing needs Windows.
    ///
    /// # Errors
    /// Always fails on this platform.
    pub const fn start_install(_settings: &NotchSettings) -> Result<(), &'static str> {
        Err("speech.install.failed")
    }

    /// Nothing runs on this platform.
    pub const fn cancel_install() {}

    /// Nothing is installed on this platform.
    ///
    /// # Errors
    /// Always fails on this platform.
    pub const fn remove(_settings: &NotchSettings) -> Result<(), &'static str> {
        Err("speech.remove.failed")
    }

    /// Never listening on this platform.
    #[must_use]
    pub const fn is_listening() -> bool {
        false
    }

    /// No shortcut action on this platform.
    pub const fn toggle(_settings: &NotchSettings) {}

    /// No shortcut on this platform.
    #[must_use]
    pub const fn hotkey_gesture(_settings: &NotchSettings) -> String {
        String::new()
    }

    /// No notices on this platform.
    #[must_use]
    pub const fn take_notices() -> Vec<AppNotice> {
        Vec::new()
    }
}

#[cfg(not(windows))]
pub use stub::{
    cancel_install, hotkey_gesture, install_state, is_listening, remove, start_install,
    take_notices, toggle,
};
