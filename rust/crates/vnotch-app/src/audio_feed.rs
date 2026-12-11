//! Background workers for the Audio page.
//!
//! One thread owns every mixer call the page makes. It polls the mixer twice a second while the page
//! is visible (C# `AudioMixerView` polls every 500 ms) and applies user writes as they arrive; writes to
//! the same slider coalesce, so a drag sends only its latest value. A second thread, in a
//! single-threaded COM apartment as the shell expects, extracts application icons once per executable.
//! The UI thread reads `Arc` snapshots and never waits on either.

#[cfg(windows)]
use std::collections::HashMap;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
#[cfg(windows)]
use std::sync::{Mutex, MutexGuard, PoisonError};
#[cfg(windows)]
use std::thread::{self, Thread};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use vnotch_core::VnCoreError;
use vnotch_core::audio::mixer::AudioMixerSnapshot;
#[cfg(windows)]
use vnotch_core::audio::mixer::AudioSessionInfo;
#[cfg(windows)]
use vnotch_rust::sys::m07::mixer::{
    capture_mute_get, capture_mute_set, capture_volume_invalidate, capture_volume_set,
    set_default_endpoint, volume_endpoint_close, volume_endpoint_get, volume_endpoint_open,
    volume_endpoint_set_mute, volume_endpoint_set_volume,
};
#[cfg(windows)]
use vnotch_rust::sys::m07::mixer_sessions::{
    audio_mixer_create, audio_mixer_destroy, audio_mixer_snapshot, invalidate_session_cache,
    set_session_volume, toggle_session_mute,
};
#[cfg(windows)]
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx,
};

#[cfg(windows)]
use crate::app_icon;
use crate::app_icon::RgbaIcon;
#[cfg(windows)]
use crate::log;

#[cfg(windows)]
const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// A user change to the mixer.
#[derive(Debug, Clone, PartialEq)]
pub enum MixerWrite {
    /// Volume scalar in `0.0..=1.0` of the output, the input or one application (process `0` is the
    /// system sounds session).
    Volume(VolumeTarget, f32),
    /// Flips the mute of the output, the input or one application.
    Mute(VolumeTarget),
    /// Makes the render endpoint with this ID the default output.
    OutputDevice(String),
    /// Makes the capture endpoint with this ID the default input.
    InputDevice(String),
}

#[cfg(windows)]
impl MixerWrite {
    /// Whether `self` is a newer value for the same slider as `queued`, so the queued one can be dropped.
    fn supersedes(&self, queued: &Self) -> bool {
        matches!((self, queued), (Self::Volume(a, _), Self::Volume(b, _)) if a == b)
    }
}

/// The control a volume or mute change belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VolumeTarget {
    /// The default output (master volume).
    Output,
    /// The default input (capture volume).
    Input,
    /// One application, by process ID.
    Session(u32),
}

/// The mixer state at one poll, plus the endpoint mutes, which the core snapshot does not carry.
pub struct MixerView {
    /// Devices, sessions and volumes.
    pub snapshot: AudioMixerSnapshot,
    /// Whether the default output is muted.
    pub master_muted: bool,
    /// Whether the default input is muted.
    pub capture_muted: bool,
}

/// What the feed knows about an application icon.
#[derive(Clone)]
pub enum IconLookup {
    /// The executable has not been looked at yet.
    Pending,
    /// The executable has no icon.
    Missing,
    /// The decoded icon.
    Ready(Arc<RgbaIcon>),
}

#[cfg(windows)]
/// An icon store slot: asked of the icon thread, or extracted (`None` when the executable has none).
enum IconSlot {
    Requested,
    Done(Option<Arc<RgbaIcon>>),
}

#[cfg(windows)]
type IconMap = HashMap<String, IconSlot>;

#[cfg(windows)]
#[derive(Default)]
struct Shared {
    latest: Mutex<Option<Arc<MixerView>>>,
    writes: Mutex<Vec<MixerWrite>>,
    icons: Mutex<IconMap>,
    wanted: AtomicBool,
}

#[cfg(windows)]
/// Handle to the mixer worker: the latest state, the write queue and the icon store.
pub struct AudioFeed {
    shared: Arc<Shared>,
    worker: Thread,
}

#[cfg(windows)]
fn guard<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(windows)]
/// Queues `write`, replacing a queued value of the same slider. The replaced value is removed and
/// the new one appended, so a later write never runs before one the user made earlier (a device
/// switch queued between two drags of the output slider still runs before the second value).
fn enqueue(queue: &mut Vec<MixerWrite>, write: MixerWrite) {
    queue.retain(|queued| !write.supersedes(queued));
    queue.push(write);
}

#[cfg(windows)]
impl AudioFeed {
    /// Starts the worker threads; they stay idle until a caller asks for a snapshot.
    #[must_use]
    pub fn start() -> Self {
        let shared = Arc::new(Shared::default());
        let (icon_tx, icon_rx) = mpsc::channel();
        let icon_shared = Arc::clone(&shared);
        thread::spawn(move || run_icons(&icon_shared, &icon_rx));
        let worker_shared = Arc::clone(&shared);
        let worker = thread::spawn(move || run(&worker_shared, &icon_tx))
            .thread()
            .clone();
        Self { shared, worker }
    }

    /// The newest mixer state, or `None` until the first poll succeeds. Calling this keeps polling alive.
    #[must_use]
    pub fn latest(&self) -> Option<Arc<MixerView>> {
        if !self.shared.wanted.swap(true, Ordering::Relaxed) {
            self.worker.unpark();
        }
        guard(&self.shared.latest).clone()
    }

    /// The newest mixer state without asking for more polls.
    #[must_use]
    pub fn peek(&self) -> Option<Arc<MixerView>> {
        guard(&self.shared.latest).clone()
    }

    /// Queues a change; the worker applies it as soon as it wakes.
    pub fn write(&self, write: MixerWrite) {
        enqueue(&mut guard(&self.shared.writes), write);
        self.worker.unpark();
    }

    /// The icon of `exe_path`: `Pending` until the icon thread has looked at the executable, then
    /// `Ready` or `Missing` for an executable with no icon.
    #[must_use]
    pub fn icon(&self, exe_path: &str) -> IconLookup {
        match guard(&self.shared.icons).get(exe_path) {
            None | Some(IconSlot::Requested) => IconLookup::Pending,
            Some(IconSlot::Done(None)) => IconLookup::Missing,
            Some(IconSlot::Done(Some(icon))) => IconLookup::Ready(Arc::clone(icon)),
        }
    }

    /// Polls and extracts icons on the calling thread; used by the offscreen snapshot tool, which draws
    /// a single frame.
    pub fn refresh_now(&self) {
        let mut worker = Worker::default();
        if let Some(view) = worker.poll(&self.shared) {
            for exe in session_exes(&view.snapshot.sessions) {
                let icon = app_icon::extract(exe).map(Arc::new);
                guard(&self.shared.icons).insert(exe.to_owned(), IconSlot::Done(icon));
            }
        }
    }
}

#[cfg(windows)]
fn session_exes(sessions: &[AudioSessionInfo]) -> impl Iterator<Item = &str> {
    sessions.iter().filter_map(|s| s.exe_path.as_deref())
}

#[cfg(windows)]
fn run(shared: &Shared, icons: &Sender<String>) {
    // SAFETY: joins the multithreaded apartment for this thread's whole life, so the mixer's COM
    // objects kept between polls stay valid; it is never uninitialised.
    let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED.cast_unsigned()) };
    if hr < 0 {
        log::error("AUDIO", &format!("COM init failed hr={hr:#x}"));
    }
    let mut worker = Worker::default();
    loop {
        worker.apply_writes(shared);
        if shared.wanted.load(Ordering::Relaxed) && worker.poll_due() {
            shared.wanted.store(false, Ordering::Relaxed);
            if let Some(view) = worker.poll(shared) {
                request_icons(shared, icons, &view.snapshot.sessions);
            }
        }
        if shared.wanted.load(Ordering::Relaxed) {
            thread::park_timeout(worker.until_poll());
        } else {
            // `latest` and `write` unpark the thread, so it sleeps until one of them does.
            thread::park();
        }
    }
}

#[cfg(windows)]
/// Asks the icon thread for every executable not seen before and forgets executables whose sessions
/// are gone, so the store holds only the icons on screen.
fn request_icons(shared: &Shared, icons: &Sender<String>, sessions: &[AudioSessionInfo]) {
    let mut store = guard(&shared.icons);
    store.retain(|exe, _| session_exes(sessions).any(|live| live == exe));
    for exe in session_exes(sessions) {
        if !store.contains_key(exe) && icons.send(exe.to_owned()).is_ok() {
            store.insert(exe.to_owned(), IconSlot::Requested);
        }
    }
}

#[cfg(windows)]
fn run_icons(shared: &Shared, requests: &Receiver<String>) {
    // SAFETY: the shell's image factory is apartment-threaded; this thread stays in its STA for life.
    let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED.cast_unsigned()) };
    if hr < 0 {
        log::error("AUDIO", &format!("icon thread COM init failed hr={hr:#x}"));
    }
    for exe in requests {
        let icon = app_icon::extract(&exe).map(Arc::new);
        let mut store = guard(&shared.icons);
        if let Some(slot) = store.get_mut(&exe) {
            *slot = IconSlot::Done(icon);
        }
    }
}

#[cfg(windows)]
fn hr_text(hr: i32) -> String {
    format!("hr={hr:#x}")
}

#[cfg(windows)]
fn hr_result(hr: i32) -> Result<(), String> {
    if hr < 0 { Err(hr_text(hr)) } else { Ok(()) }
}

#[cfg(windows)]
fn core_error((e, hr): (VnCoreError, i32)) -> String {
    format!("{e:?} hr={hr:#x}")
}

#[cfg(windows)]
/// Mixer handles the worker keeps between polls.
#[derive(Default)]
struct Worker {
    mixer: Option<i64>,
    endpoint: Option<i64>,
    /// The default output the cached endpoint belongs to.
    endpoint_device: Option<String>,
    last_poll: Option<Instant>,
}

#[cfg(windows)]
impl Drop for Worker {
    fn drop(&mut self) {
        self.drop_endpoint();
        if let Some(mixer) = self.mixer.take() {
            audio_mixer_destroy(mixer);
        }
    }
}

#[cfg(windows)]
impl Worker {
    fn poll_due(&self) -> bool {
        self.last_poll.is_none_or(|t| t.elapsed() >= POLL_INTERVAL)
    }

    fn until_poll(&self) -> Duration {
        self.last_poll.map_or(Duration::ZERO, |t| {
            POLL_INTERVAL.saturating_sub(t.elapsed())
        })
    }

    fn mixer(&mut self) -> Option<i64> {
        if self.mixer.is_none() {
            match audio_mixer_create(None) {
                Ok(handle) => self.mixer = Some(handle),
                Err(e) => log::error("AUDIO", &format!("mixer unavailable: {e:?}")),
            }
        }
        self.mixer
    }

    fn endpoint(&mut self) -> Result<i64, String> {
        if let Some(handle) = self.endpoint {
            return Ok(handle);
        }
        let handle = volume_endpoint_open().map_err(core_error)?;
        self.endpoint = Some(handle);
        Ok(handle)
    }

    fn drop_endpoint(&mut self) {
        if let Some(handle) = self.endpoint.take() {
            volume_endpoint_close(handle);
        }
    }

    fn apply_writes(&mut self, shared: &Shared) {
        let writes = std::mem::take(&mut *guard(&shared.writes));
        for write in writes {
            let reselect = matches!(
                write,
                MixerWrite::OutputDevice(_) | MixerWrite::InputDevice(_)
            );
            if let Err(e) = self.apply(&write) {
                log::error("AUDIO", &format!("{write:?} failed: {e}"));
                self.drop_endpoint();
            }
            if reselect {
                self.last_poll = None;
                shared.wanted.store(true, Ordering::Relaxed);
            }
        }
    }

    fn apply(&mut self, write: &MixerWrite) -> Result<(), String> {
        match write {
            MixerWrite::Volume(VolumeTarget::Output, volume) => {
                let handle = self.endpoint()?;
                volume_endpoint_set_volume(handle, *volume).map_err(core_error)
            }
            MixerWrite::Volume(VolumeTarget::Input, volume) => {
                capture_volume_set(*volume).map_err(hr_text)
            }
            MixerWrite::Volume(VolumeTarget::Session(pid), volume) => {
                hr_result(set_session_volume(*pid, *volume))
            }
            MixerWrite::Mute(VolumeTarget::Output) => {
                let handle = self.endpoint()?;
                let (_, muted) = volume_endpoint_get(handle).map_err(core_error)?;
                volume_endpoint_set_mute(handle, !muted).map_err(core_error)
            }
            MixerWrite::Mute(VolumeTarget::Input) => {
                let muted = capture_mute_get().map_err(hr_text)?;
                capture_mute_set(!muted).map_err(hr_text)
            }
            MixerWrite::Mute(VolumeTarget::Session(pid)) => hr_result(toggle_session_mute(*pid).1),
            MixerWrite::OutputDevice(id) => self.set_default(id, false),
            MixerWrite::InputDevice(id) => self.set_default(id, true),
        }
    }

    fn set_default(&mut self, id: &str, capture: bool) -> Result<(), String> {
        let wide: Vec<u16> = id.encode_utf16().collect();
        let (console, multimedia, communications) = set_default_endpoint(&wide);
        self.drop_endpoint();
        invalidate_session_cache();
        if capture {
            capture_volume_invalidate();
        }
        hr_result(console.min(multimedia).min(communications))
    }

    /// Keeps the cached output endpoint on the current default device: Windows (or another app) may
    /// have switched it since the endpoint was opened.
    fn follow_default_output(&mut self, snapshot: &AudioMixerSnapshot) {
        let current = snapshot.output.iter().find(|d| d.is_default).map(|d| &d.id);
        if current != self.endpoint_device.as_ref() {
            self.drop_endpoint();
            self.endpoint_device = current.cloned();
        }
    }

    fn master_muted(&mut self) -> bool {
        let Ok(handle) = self.endpoint() else {
            return false;
        };
        if let Ok((_, muted)) = volume_endpoint_get(handle) {
            muted
        } else {
            self.drop_endpoint();
            false
        }
    }

    /// Takes a snapshot and publishes it; returns it, or `None` when the mixer failed.
    fn poll(&mut self, shared: &Shared) -> Option<Arc<MixerView>> {
        self.last_poll = Some(Instant::now());
        let mixer = self.mixer()?;
        match audio_mixer_snapshot(mixer) {
            Ok(snapshot) => {
                self.follow_default_output(&snapshot);
                let view = Arc::new(MixerView {
                    master_muted: self.master_muted(),
                    capture_muted: capture_mute_get().unwrap_or(false),
                    snapshot,
                });
                *guard(&shared.latest) = Some(Arc::clone(&view));
                Some(view)
            }
            Err(e) => {
                log::error("AUDIO", &format!("snapshot failed: {}", core_error(e)));
                None
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_newer_slider_value_replaces_the_queued_one_and_keeps_order() {
        let mut queue = Vec::new();
        enqueue(&mut queue, MixerWrite::Volume(VolumeTarget::Output, 0.3));
        enqueue(&mut queue, MixerWrite::OutputDevice("b".to_owned()));
        enqueue(&mut queue, MixerWrite::Volume(VolumeTarget::Output, 0.5));
        enqueue(
            &mut queue,
            MixerWrite::Volume(VolumeTarget::Session(7), 0.1),
        );
        enqueue(&mut queue, MixerWrite::Mute(VolumeTarget::Input));
        enqueue(&mut queue, MixerWrite::Mute(VolumeTarget::Input));
        assert_eq!(
            queue,
            vec![
                MixerWrite::OutputDevice("b".to_owned()),
                MixerWrite::Volume(VolumeTarget::Output, 0.5),
                MixerWrite::Volume(VolumeTarget::Session(7), 0.1),
                MixerWrite::Mute(VolumeTarget::Input),
                MixerWrite::Mute(VolumeTarget::Input),
            ]
        );
    }
}

/// The Windows mixer is unavailable here: no volume state is ever reported.
#[cfg(not(windows))]
pub struct AudioFeed;

#[cfg(not(windows))]
impl AudioFeed {
    /// No mixer backend on this platform.
    #[must_use]
    pub fn start() -> Self {
        Self
    }

    /// Always `None`: no mixer state exists on this platform.
    #[must_use]
    pub fn latest(&self) -> Option<Arc<MixerView>> {
        None
    }

    /// Always `None`, as for [`Self::latest`].
    #[must_use]
    pub fn peek(&self) -> Option<Arc<MixerView>> {
        None
    }

    /// Dropped: there is no mixer to apply it to.
    pub fn write(&self, _write: MixerWrite) {}

    /// `Missing`: no icon source exists on this platform.
    #[must_use]
    pub fn icon(&self, _exe_path: &str) -> IconLookup {
        IconLookup::Missing
    }

    /// No mixer to poll on this platform.
    pub fn refresh_now(&self) {}
}
