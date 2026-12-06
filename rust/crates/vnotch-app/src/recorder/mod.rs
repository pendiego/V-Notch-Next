//! Screen recording of one monitor to an MP4 file.
//!
//! A worker thread captures the display with Windows.Graphics.Capture, reads each frame back to memory and
//! writes H.264 through a Media Foundation sink writer, with AAC system audio when the setting asks for it.
//! Start and stop return at once; the worker finalizes the file before it ends. The collapsed notch shows the
//! elapsed time while the recording runs, and a failure reaches the banner through [`take_notices`].

mod audio;
mod capture;
mod d3d;
mod encoder;
mod policy;
mod session;
#[cfg(test)]
mod smoke;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use vnotch_core::settings::model::NotchSettings;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Profile, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

use crate::banner::AppNotice;
use crate::{i18n, log};

pub use capture::monitors;
pub use policy::format_elapsed;

/// The worker of the recording in progress, or of the last one until it is joined.
struct Running {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// The recording's worker; `None` until the first recording starts.
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
/// When the worker began recording, while it runs (including the finalize after a stop).
static STARTED: Mutex<Option<Instant>> = Mutex::new(None);
/// Banner notices for the user, taken by the shell's banner tick.
static NOTICES: Mutex<Vec<AppNotice>> = Mutex::new(Vec::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a recording is running or still finalizing its file.
#[must_use]
pub fn is_recording() -> bool {
    lock(&STARTED).is_some()
}

/// How long the current recording has run, or `None` when none runs.
#[must_use]
pub fn elapsed() -> Option<std::time::Duration> {
    lock(&STARTED).map(|started| started.elapsed())
}

/// Starts a recording when none runs, otherwise stops it (the hotkey and the tray command).
pub fn toggle(cfg: &NotchSettings) {
    if busy() {
        stop();
    } else if let Err(reason) = start(cfg) {
        log::error("RECORDER", &reason);
        notify(&i18n::tr("recording.error.start"), &reason);
    }
}

/// Starts a recording with the settings `cfg`.
///
/// # Errors
/// Returns why the recording could not start: another recording is still finalizing, the folder cannot be
/// created, or the worker thread cannot start.
pub fn start(cfg: &NotchSettings) -> Result<(), String> {
    let mut running = lock(&RUNNING);
    if let Some(previous) = running.take() {
        if !previous.thread.is_finished() {
            *running = Some(previous);
            return Err("a recording is still being saved".to_owned());
        }
        let _ = previous.thread.join();
    }
    let job = job(cfg)?;
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let thread = thread::Builder::new()
        .name("recorder".to_owned())
        .spawn(move || work(&job, &worker_stop))
        .map_err(|e| format!("recorder thread: {e}"))?;
    *running = Some(Running { stop, thread });
    Ok(())
}

/// Asks the recording to end. The file is finalized on the worker before it stops; this returns at once.
pub fn stop() {
    if let Some(running) = lock(&RUNNING).as_ref() {
        running.stop.store(true, Ordering::Release);
    }
}

/// Stops any recording and waits until its file is finalized. Called once when the app shuts down.
pub fn shutdown() {
    stop();
    let taken = lock(&RUNNING).take();
    if let Some(running) = taken {
        let _ = running.thread.join();
    }
}

/// The notices recording raised since the last call, for the banner.
#[must_use]
pub fn take_notices() -> Vec<AppNotice> {
    std::mem::take(&mut *lock(&NOTICES))
}

/// The monitor choices of the Recording setting: the primary display first, then the others in order.
#[must_use]
pub fn monitor_choices() -> Vec<(String, String)> {
    let mut all = monitors();
    all.sort_by_key(|m| !m.primary);
    all.iter()
        .map(|m| (m.device.clone(), format!("{} × {}", m.width, m.height)))
        .collect()
}

/// Whether a worker thread is recording or finalizing.
fn busy() -> bool {
    lock(&RUNNING)
        .as_ref()
        .is_some_and(|r| !r.thread.is_finished())
}

/// The worker body: records until stopped or failed, then reports the outcome as a banner notice.
fn work(job: &session::Job, stop: &AtomicBool) {
    *lock(&STARTED) = Some(Instant::now());
    log::info("RECORDER", &format!("recording to {}", job.path.display()));
    match session::run(job, stop) {
        Ok(notes) => {
            for note in notes {
                log::error("RECORDER", &note);
                notify(&i18n::tr("recording.notice.title"), &note);
            }
            log::info("RECORDER", &format!("saved {}", job.path.display()));
            notify(
                &i18n::tr("recording.saved.title"),
                &job.path.display().to_string(),
            );
        }
        Err(reason) => {
            log::error("RECORDER", &format!("stopped: {reason}"));
            notify(&i18n::tr("recording.error.stopped"), &reason);
        }
    }
    *lock(&STARTED) = None;
}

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

/// The file a recording started now writes, and the settings it uses.
fn job(cfg: &NotchSettings) -> Result<session::Job, String> {
    let dir = policy::resolve_dir(&cfg.recording_dir, &profile_dir()?);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let now = local_now();
    let path = dir.join(policy::file_name(
        (now.wYear, now.wMonth, now.wDay),
        (now.wHour, now.wMinute, now.wSecond),
    ));
    Ok(session::Job {
        path,
        monitor: cfg.recording_monitor.clone(),
        fps: policy::fps_from_setting(cfg.recording_fps),
        quality: policy::Quality::parse(&cfg.recording_quality),
        sound: cfg.recording_sound,
    })
}

/// The user's profile folder, as the shell reports it.
fn profile_dir() -> Result<PathBuf, String> {
    // SAFETY: asks the shell for the profile folder; the returned buffer is freed below on every path.
    let raw = unsafe { SHGetKnownFolderPath(&FOLDERID_Profile, KNOWN_FOLDER_FLAG(0), None) }
        .map_err(|e| format!("profile folder: {e}"))?;
    // SAFETY: `raw` is a NUL-terminated string the shell allocated, valid until freed just below.
    let text = unsafe { raw.to_string() };
    // SAFETY: frees the buffer `SHGetKnownFolderPath` allocated, exactly once.
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    text.map(PathBuf::from)
        .map_err(|e| format!("profile folder: {e}"))
}

/// The local wall-clock time, for the file name.
fn local_now() -> SYSTEMTIME {
    let mut now = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    // SAFETY: writes the local time into the live local.
    unsafe { GetLocalTime(&raw mut now) };
    now
}
