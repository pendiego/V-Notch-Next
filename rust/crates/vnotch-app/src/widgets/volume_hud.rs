//! The compact volume HUD. A mouse wheel over the collapsed pill steps the volume of the media session shown,
//! and the pill grows into a level bar for a moment (C# `TryGetCompactVolumeWheelDelta`, `AdjustVolumeByScroll`,
//! `ApplyVolumeStep`, `QueueSessionVolumeWrite`, `ShowVolumeIndicator`, `HideVolumeIndicator` and
//! `UpdateVolumeIndicatorHud`).
//!
//! The session is read and written on a worker thread, as C#'s `_mediaVolumeWrites` queue does, so COM never
//! stalls the window. The worker answers through [`Done`], which the window thread drains in [`VolumeHud::tick`]
//! and before each wheel step. The HUD's numbers come from the core (`volume_hud_*`, `step_volume_wheel`).

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

#[cfg(not(windows))]
use platform_stub::{
    audio_mixer_create, audio_mixer_destroy, audio_mixer_snapshot, resolve_source_process_ids,
    set_session_volume, toggle_session_mute,
};
use vnotch_core::audio::mixer::AudioMixerSnapshot;
use vnotch_core::foundation::math::{
    VolumeHudOverscroll, VolumeHudTransitionInput, volume_hud_transition, volume_overscroll_spring,
};
use vnotch_core::platform::{VolumeWheelState, step_volume_wheel};
#[cfg(windows)]
use vnotch_rust::sys::m07::mixer_sessions::{
    audio_mixer_create, audio_mixer_destroy, audio_mixer_snapshot, set_session_volume,
    toggle_session_mute,
};
#[cfg(windows)]
use vnotch_rust::sys::m10::resolve_source_process_ids;

use crate::easing::{APPLE_OUT, Ease, Motion};
use crate::log;
use crate::ticks::now_ticks;

/// Volume change per wheel notch (C# `VolumeScrollStep`).
const SCROLL_STEP: f32 = 0.05;
/// The HUD hides this long after its last step (C# `_volumeIndicatorHideTimer`).
const HIDE_AFTER_MS: f64 = 1200.0;
/// Side of the speaker icon and size of the percentage (C# `Viewbox 17x17`, `FontSize 12`).
const ICON_SIZE: f32 = 17.0;
const LABEL_SIZE: f32 = 12.0;
/// The Slint HUD's one row (board `Part/VolumeHud`): side inset, the gap from the speaker to the bar, the gap from the
/// bar to the percentage, the percentage's right-aligned box and the bar's height, in DIPs.
const ROW_SIDE: f32 = 16.0;
const BAR_GAP: f32 = 9.0;
const LABEL_GAP: f32 = 6.0;
const LABEL_BOX: f32 = 30.0;
const BAR_HEIGHT: f32 = 4.0;
/// The bar follows the volume over this long (C# `_dur150`, `_easeAppleOut`).
const DISPLAY_MS: f64 = 150.0;
/// Overscroll pulse: it rises to its peak over the first stage, then springs back (C# `durPeak`, `durSettle`).
const PULSE_PEAK_MS: f64 = 85.0;
const PULSE_END_MS: f64 = 505.0;
/// The morph and the fade follow the storyboards' ease (C# `_easeExpOut6`).
const MORPH_EASE: Ease = Ease::ExpOut(6.0);
/// How long the wheel ignores input after a press on the collapsed pill, in 100 ns ticks (C#
/// `CompactVolumeClickSuppressMs`, 600 ms).
const CLICK_SUPPRESS_TICKS: i64 = 600 * 10_000;

/// One wheel notch's input: the raw delta, the window clock, the media session and whether the HUD may appear.
#[derive(Clone, Copy)]
pub struct Wheel<'a> {
    /// The raw `WM_MOUSEWHEEL` delta (`±120` per notch).
    pub raw: i32,
    /// The window clock, in milliseconds.
    pub now: f64,
    /// The source app id of the media session; its audio session is the one that changes.
    pub source: &'a str,
    /// Whether the HUD may appear (the guards of C# `ShowVolumeIndicator`).
    pub may_show: bool,
}

/// The collapsed pill the HUD grows out of, and the settings that shape the transition.
#[derive(Clone, Copy)]
pub struct Pill {
    /// Width in DIPs.
    pub width: f64,
    /// Height in DIPs.
    pub height: f64,
    /// Corner radius in DIPs.
    pub radius: f64,
    /// Dynamic island mode: the HUD is a capsule.
    pub island: bool,
    /// Blur effects are on.
    pub blur: bool,
}

/// A request for the worker.
enum Job {
    /// Reads the volume of the session of `source`.
    Read { id: u64, source: String },
    /// Sets the session's volume to `volume`; `fallback` is the volume before the step.
    Write {
        id: u64,
        source: String,
        volume: f32,
        fallback: f32,
    },
    /// Toggles the mute of the session of `source`.
    ToggleMute { source: String },
}

impl Job {
    /// Whether `other` is the same kind of request, so the newer one replaces this one.
    fn same_kind(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Read { .. }, Self::Read { .. }) | (Self::Write { .. }, Self::Write { .. })
        )
    }
}

/// The worker's answer to a [`Job`].
#[derive(Clone, Debug)]
enum Done {
    /// The session's volume and mute state, or `None` when no audio session belongs to the source.
    Read {
        id: u64,
        source: String,
        session: Option<(f32, bool)>,
    },
    /// Whether the volume was written.
    Write {
        id: u64,
        source: String,
        ok: bool,
        fallback: f32,
    },
    /// Whether the mute was toggled.
    Mute { source: String, ok: bool },
}

/// The worker thread: its queue and the answers it has not yet been drained of.
struct Mixer {
    jobs: Sender<Job>,
    done: Arc<Mutex<Vec<Done>>>,
}

impl Mixer {
    /// Starts the worker, or `None` when the thread cannot be created.
    fn start() -> Option<Self> {
        let (jobs, inbox) = mpsc::channel();
        let done = Arc::new(Mutex::new(Vec::new()));
        let results = Arc::clone(&done);
        if let Err(e) = thread::Builder::new()
            .name("vn-volume".to_owned())
            .spawn(move || run(&inbox, &results))
        {
            log::error("VOLUME", &format!("mixer thread failed: {e}"));
            return None;
        }
        Some(Self { jobs, done })
    }
}

/// The worker loop. It runs the queued jobs in order, keeping only the newest of each kind.
fn run(inbox: &Receiver<Job>, done: &Mutex<Vec<Done>>) {
    let mut mixer = None;
    while let Ok(first) = inbox.recv() {
        let mut batch = vec![first];
        batch.extend(inbox.try_iter());
        for index in newest(&batch) {
            let result = perform(&mut mixer, &batch[index]);
            done.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(result);
        }
    }
    if let Some(handle) = mixer {
        audio_mixer_destroy(handle);
    }
}

/// The indices of the jobs that no later job of the same kind replaces.
fn newest(batch: &[Job]) -> Vec<usize> {
    (0..batch.len())
        .filter(|&i| !batch[i + 1..].iter().any(|later| batch[i].same_kind(later)))
        .collect()
}

/// Runs one job on the worker.
fn perform(mixer: &mut Option<i64>, job: &Job) -> Done {
    match job {
        Job::Read { id, source } => Done::Read {
            id: *id,
            source: source.clone(),
            session: read_session(mixer, source),
        },
        Job::Write {
            id,
            source,
            volume,
            fallback,
        } => Done::Write {
            id: *id,
            source: source.clone(),
            ok: write_session(mixer, source, *volume),
            fallback: *fallback,
        },
        Job::ToggleMute { source } => Done::Mute {
            source: source.clone(),
            ok: toggle_mute(source),
        },
    }
}

/// Linux stand-in for the Windows audio mixer and process lookups: no audio session is reachable, so the HUD stays idle.
#[cfg(not(windows))]
mod platform_stub {
    use vnotch_core::audio::mixer::AudioMixerSnapshot;

    pub fn audio_mixer_create(_queue: Option<()>) -> Result<i64, ()> {
        Err(())
    }

    pub fn audio_mixer_destroy(_handle: i64) -> bool {
        false
    }

    pub fn audio_mixer_snapshot(_handle: i64) -> Result<AudioMixerSnapshot, ()> {
        Err(())
    }

    pub fn set_session_volume(_process_id: u32, _scalar: f32) -> i32 {
        -1
    }

    pub fn toggle_session_mute(_process_id: u32) -> (bool, i32) {
        (false, -1)
    }

    pub fn resolve_source_process_ids(_source_app_id: &str) -> Vec<u32> {
        Vec::new()
    }
}

/// The volume and mute state of the audio session of `source`.
fn read_session(mixer: &mut Option<i64>, source: &str) -> Option<(f32, bool)> {
    let pids = resolve_source_process_ids(source);
    if pids.is_empty() {
        return None;
    }
    let snapshot = mixer_snapshot(mixer)?;
    pids.iter().find_map(|pid| {
        snapshot
            .sessions
            .iter()
            .find(|s| s.process_id == *pid)
            .map(|s| (s.volume.clamp(0.0, 1.0), s.is_muted))
    })
}

/// Sets the volume of the audio session of `source`, and un-mutes it when it is muted and the volume is
/// raised above zero (C# `TrySetVolume`). Returns whether a session took the write.
fn write_session(mixer: &mut Option<i64>, source: &str, volume: f32) -> bool {
    let pids = resolve_source_process_ids(source);
    let Some(pid) = pids
        .iter()
        .copied()
        .find(|&pid| set_session_volume(pid, volume) >= 0)
    else {
        return false;
    };
    if volume > 0.001 && mixer_snapshot(mixer).is_some_and(|s| session_muted(&s, pid)) {
        let _ = toggle_session_mute(pid);
    }
    true
}

/// Toggles the mute of the audio session of `source` (C# `TryToggleMute`). Returns whether a session took it.
fn toggle_mute(source: &str) -> bool {
    resolve_source_process_ids(source)
        .iter()
        .any(|&pid| toggle_session_mute(pid).1 >= 0)
}

/// Whether the session of process `pid` is muted.
fn session_muted(snapshot: &AudioMixerSnapshot, pid: u32) -> bool {
    snapshot
        .sessions
        .iter()
        .any(|s| s.process_id == pid && s.is_muted)
}

/// A snapshot of the mixer, creating the worker's mixer on first use and dropping it when it fails.
fn mixer_snapshot(mixer: &mut Option<i64>) -> Option<AudioMixerSnapshot> {
    let handle = if let Some(handle) = *mixer {
        handle
    } else {
        let handle = audio_mixer_create(None).ok()?;
        *mixer = Some(handle);
        handle
    };
    if let Ok(snapshot) = audio_mixer_snapshot(handle) {
        return Some(snapshot);
    }
    audio_mixer_destroy(handle);
    *mixer = None;
    None
}

/// Which read of the session the window waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Baseline {
    /// No read is pending.
    Idle,
    /// A wheel step waits for the volume before it applies (C# `_volumeBaselinePending`).
    Step,
    /// A failed write asks for the session's volume again (C# `SyncVolumeFromActiveSession`).
    Sync,
}

/// The compact volume HUD and its wheel state, owned by the shell and driven by the window thread.
pub struct VolumeHud {
    mixer: OnceCell<Option<Mixer>>,
    next_id: Cell<u64>,
    wheel: Cell<VolumeWheelState>,
    /// The volume the HUD and the wheel work from, in `0..=1` (C# `_currentVolume`).
    volume: Cell<f32>,
    /// The volume was read from the session since the HUD last hid (C# `_volumeSynced`).
    synced: Cell<bool>,
    source: RefCell<String>,
    muted: Cell<bool>,
    baseline: Cell<Baseline>,
    baseline_id: Cell<u64>,
    pending_step: Cell<i32>,
    pending_show: Cell<bool>,
    write_id: Cell<u64>,
    /// The HUD is up (C# `_isVolumeIndicatorActive`).
    shown: Cell<bool>,
    hide_at: Cell<f64>,
    /// `0` at rest in the pill, `1` once grown into the HUD.
    morph: RefCell<Motion>,
    /// The content's opacity.
    fade: RefCell<Motion>,
    /// The volume the bar shows, which follows the volume over [`DISPLAY_MS`].
    display: RefCell<Motion>,
    /// The overscroll pulse: when it started and the deformation it pushes with.
    overscroll: Cell<Option<(f64, VolumeHudOverscroll)>>,
}

impl Default for VolumeHud {
    fn default() -> Self {
        Self::new()
    }
}

impl VolumeHud {
    /// A HUD at rest, before any session has been read.
    #[must_use]
    pub fn new() -> Self {
        Self {
            mixer: OnceCell::new(),
            next_id: Cell::new(0),
            wheel: Cell::new(VolumeWheelState::default()),
            volume: Cell::new(0.0),
            synced: Cell::new(false),
            source: RefCell::new(String::new()),
            muted: Cell::new(false),
            baseline: Cell::new(Baseline::Idle),
            baseline_id: Cell::new(0),
            pending_step: Cell::new(0),
            pending_show: Cell::new(false),
            write_id: Cell::new(0),
            shown: Cell::new(false),
            hide_at: Cell::new(0.0),
            morph: RefCell::new(Motion::at(0.0)),
            fade: RefCell::new(Motion::at(0.0)),
            display: RefCell::new(Motion::at(0.0)),
            overscroll: Cell::new(None),
        }
    }

    /// One wheel notch over the collapsed pill (C# `TryGetCompactVolumeWheelDelta`, then
    /// `AdjustVolumeByScroll`). Returns whether the HUD changed and needs a frame.
    #[must_use]
    pub fn wheel(&self, w: Wheel<'_>) -> bool {
        self.note_source(w.source);
        if !self.shown.get() {
            self.synced.set(false);
        }
        self.drain(w.now);
        let Some(delta) = self.scroll_delta(w.raw) else {
            return false;
        };
        if self.synced.get() {
            return self.apply_step(Wheel { raw: delta, ..w });
        }
        if self.baseline.get() == Baseline::Idle {
            self.pending_step.set(delta);
            self.pending_show.set(w.may_show);
            self.request_read(Baseline::Step, w.source);
        }
        false
    }

    /// Advances the HUD: applies what the worker finished, hides the HUD when its time is up and drops a spent
    /// overscroll pulse. Returns whether the worker answered, so the window repaints.
    pub fn tick(&self, now: f64) -> bool {
        let answered = self.drain(now);
        if self.shown.get() && now >= self.hide_at.get() {
            self.hide(now);
        }
        if self
            .overscroll
            .get()
            .is_some_and(|(start, _)| now - start >= PULSE_END_MS)
        {
            self.overscroll.set(None);
        }
        answered
    }

    /// Shows the HUD at `volume` (`0..=1`) without a session, for the offscreen snapshot only.
    pub fn show_sample(&self, now: f64, volume: f32) {
        self.volume.set(volume);
        *self.display.borrow_mut() = Motion::at(f64::from(volume));
        self.show(now, true);
    }

    /// Takes the HUD down at once, without its exit morph (C# `DismissVolumeIndicatorImmediate`).
    pub fn dismiss(&self) {
        self.shown.set(false);
        self.synced.set(false);
        *self.morph.borrow_mut() = Motion::at(0.0);
        *self.fade.borrow_mut() = Motion::at(0.0);
    }

    /// A press on the collapsed pill ends the wheel's gesture and ignores the wheel for a moment (C#
    /// `SuppressCompactVolumeWheelForClick`). `now_utc` is on the clock of [`now_ticks`].
    pub fn suppress_wheel(&self, now_utc: i64) {
        let mut state = self.wheel.get();
        state.suppress_until_utc_ticks = now_utc + CLICK_SUPPRESS_TICKS;
        self.wheel.set(state);
        self.reset_intent();
    }

    /// Reads the session's volume for the Media page's bar, unless a read is already pending (C#
    /// `SyncVolumeFromActiveSession`).
    pub fn page_sync(&self, source: &str) {
        self.note_source(source);
        if self.baseline.get() == Baseline::Idle {
            self.request_read(Baseline::Sync, source);
        }
    }

    /// Sets the session's volume to `volume` (`0..=1`) from the Media page's bar. A read still pending is dropped so
    /// it cannot undo the drag (C# `SetVolumeFromMousePosition`).
    pub fn page_drag(&self, source: &str, volume: f32) {
        self.note_source(source);
        self.baseline.set(Baseline::Idle);
        let prior = self.volume.replace(volume);
        if volume > 0.001 {
            self.muted.set(false);
        }
        *self.display.borrow_mut() = Motion::at(f64::from(volume));
        self.queue_write(volume, prior, source);
    }

    /// One wheel notch over the Media page's bar steps the volume (C# `VolumeBar_MouseWheel`). Returns whether the
    /// volume changed. Until the session has been read, the step waits for the read.
    #[must_use]
    pub fn page_wheel(&self, source: &str, raw: i32) -> bool {
        self.note_source(source);
        if !self.synced.get() {
            if self.baseline.get() == Baseline::Idle {
                self.pending_step.set(raw);
                self.pending_show.set(false);
                self.request_read(Baseline::Step, source);
            }
            return false;
        }
        let prior = self.volume.get();
        let next = (prior + raw as f32 / 120.0 * SCROLL_STEP).clamp(0.0, 1.0);
        self.volume.set(next);
        *self.display.borrow_mut() = Motion::at(f64::from(next));
        self.queue_write(next, prior, source);
        true
    }

    /// Toggles the mute of the session of `source`; every press toggles (C# `TryToggleCurrentSessionMute`).
    pub fn page_mute(&self, source: &str) {
        self.note_source(source);
        self.send(Job::ToggleMute {
            source: source.to_owned(),
        });
    }

    /// The session's volume and mute state as the Media page's bar shows them.
    #[must_use]
    pub fn page_level(&self) -> (f32, bool) {
        (self.volume.get(), self.muted.get())
    }

    /// Whether the HUD is up or still morphing at `now`.
    #[must_use]
    pub fn visible(&self, now: f64) -> bool {
        self.shown.get() || !self.morph.borrow().done(now)
    }

    /// Whether the HUD needs frames at `now`: it is visible, its bar or pulse moves, or a read is pending.
    #[must_use]
    pub fn busy(&self, now: f64) -> bool {
        self.visible(now)
            || !self.fade.borrow().done(now)
            || !self.display.borrow().done(now)
            || self.overscroll.get().is_some()
            || self.baseline.get() != Baseline::Idle
    }

    /// The pill grown into the HUD at `now`: `(width, height, radius)` in DIPs. `None` when the HUD is gone.
    #[must_use]
    pub fn outline(&self, now: f64, pill: Pill) -> Option<(f64, f64, f64)> {
        if !self.visible(now) {
            return None;
        }
        let target = volume_hud_transition(&VolumeHudTransitionInput {
            entering: true,
            island_mode: pill.island,
            enable_blur: pill.blur,
            collapsed_width: pill.width,
            collapsed_height: pill.height,
            collapsed_radius: pill.radius,
        });
        let p = self.morph.borrow().value(now).clamp(0.0, 1.0);
        Some((
            lerp(pill.width, target.target_width, p),
            lerp(pill.height, target.target_height, p),
            lerp(pill.radius, target.target_corner_radius, p),
        ))
    }

    /// Steps the volume by `delta` notches of [`SCROLL_STEP`] (C# `ApplyVolumeStep`). Returns that the HUD needs
    /// a frame.
    fn apply_step(&self, w: Wheel<'_>) -> bool {
        let step = w.raw as f32 / 120.0 * SCROLL_STEP;
        let prior = self.volume.get();
        let next = (prior + step).clamp(0.0, 1.0);
        self.volume.set(next);
        self.display
            .borrow_mut()
            .retarget(w.now, f64::from(next), (DISPLAY_MS, APPLE_OUT));
        self.show(w.now, w.may_show);
        let edge = f64::from(prior) + f64::from(step);
        if edge > 1.0001 || edge < -0.0001 {
            self.pulse_from(w.now, f64::from(prior), f64::from(step));
        }
        self.queue_write(next, prior, w.source);
        true
    }

    /// Starts the overscroll pulse for a step that pushes past `0%` or `100%` (C# `PlayVolumeOverscrollSpring`).
    fn pulse_from(&self, now: f64, volume: f64, step: f64) {
        let over = volume_overscroll_spring(volume, step);
        if over.translate_x.abs() >= 0.01 {
            self.overscroll.set(Some((now, over)));
        }
    }

    /// The overscroll pulse's scale and horizontal shift at `now`; the identity when none runs.
    fn pulse(&self, now: f64) -> (f64, f64) {
        match self.overscroll.get() {
            Some((start, over)) => {
                let elapsed = now - start;
                (
                    two_stage(over.scale_x, 1.0, elapsed),
                    two_stage(over.translate_x, 0.0, elapsed),
                )
            }
            None => (1.0, 0.0),
        }
    }

    /// Raises the HUD if `may_show`, and restarts its hide timer (C# `ShowVolumeIndicator`).
    fn show(&self, now: f64, may_show: bool) {
        if !may_show {
            return;
        }
        if !self.shown.get() {
            self.shown.set(true);
            let (morph_ms, fade_ms) = timings();
            self.morph
                .borrow_mut()
                .retarget(now, 1.0, (morph_ms, MORPH_EASE));
            self.fade
                .borrow_mut()
                .retarget(now, 1.0, (fade_ms, MORPH_EASE));
        }
        self.hide_at.set(now + HIDE_AFTER_MS);
    }

    /// Takes the HUD down with its exit morph, and forgets the wheel's gesture (C# `HideVolumeIndicator`).
    fn hide(&self, now: f64) {
        if !self.shown.replace(false) {
            return;
        }
        self.synced.set(false);
        self.reset_intent();
        let (morph_ms, fade_ms) = timings();
        self.morph
            .borrow_mut()
            .retarget(now, 0.0, (morph_ms, MORPH_EASE));
        self.fade
            .borrow_mut()
            .retarget(now, 0.0, (fade_ms, MORPH_EASE));
    }

    /// Applies the worker's answers that have arrived (C# `_mediaVolumeWrites` callbacks). Returns whether there
    /// were any.
    fn drain(&self, now: f64) -> bool {
        let Some(Some(mixer)) = self.mixer.get() else {
            return false;
        };
        let batch = std::mem::take(&mut *mixer.done.lock().unwrap_or_else(PoisonError::into_inner));
        let answered = !batch.is_empty();
        for done in batch {
            self.finish(done, now);
        }
        answered
    }

    fn finish(&self, done: Done, now: f64) {
        match done {
            Done::Read {
                id,
                source,
                session,
            } => self.read_done(id, session, now, &source),
            Done::Write {
                id,
                source,
                ok,
                fallback,
            } => {
                if !ok && id == self.write_id.get() {
                    self.revert(fallback, &source);
                }
            }
            Done::Mute { source, ok } => {
                if ok {
                    self.request_read(Baseline::Sync, &source);
                }
            }
        }
    }

    /// A read of the session finished: a wheel step waiting for it applies now.
    fn read_done(&self, id: u64, session: Option<(f32, bool)>, now: f64, source: &str) {
        if id != self.baseline_id.get() {
            return;
        }
        let purpose = self.baseline.replace(Baseline::Idle);
        if purpose == Baseline::Idle {
            return;
        }
        match session {
            Some(session) => self.adopt(session, purpose, now, source),
            None if purpose == Baseline::Step => {
                self.synced.set(false);
                self.reset_intent();
                log::info("VOLUME", "No audio session found for wheel volume control.");
            }
            None => {}
        }
    }

    /// Takes the session's volume; a wheel step that waited for it applies now.
    fn adopt(&self, session: (f32, bool), purpose: Baseline, now: f64, source: &str) {
        let (volume, muted) = session;
        self.volume.set(volume);
        self.muted.set(muted);
        self.synced.set(true);
        *self.display.borrow_mut() = Motion::at(f64::from(volume));
        if purpose == Baseline::Step {
            self.apply_step(Wheel {
                raw: self.pending_step.get(),
                now,
                source,
                may_show: self.pending_show.get(),
            });
        }
    }

    /// A write failed: the volume goes back to what it was, the HUD drops at once, and the session is read again.
    fn revert(&self, fallback: f32, source: &str) {
        self.volume.set(fallback);
        *self.display.borrow_mut() = Motion::at(f64::from(fallback));
        self.dismiss();
        log::info(
            "VOLUME",
            "Session volume write failed; refreshing audio state.",
        );
        self.request_read(Baseline::Sync, source);
    }

    /// Advances the wheel state machine by one raw delta. Returns the volume delta to apply, if the wheel
    /// accepted one (C# `TryGetCompactVolumeWheelDelta`).
    fn scroll_delta(&self, raw: i32) -> Option<i32> {
        if raw == 0 {
            return None;
        }
        let mut state = self.wheel.get();
        let out = step_volume_wheel(&mut state, raw, now_ticks(), self.shown.get());
        self.wheel.set(state);
        if out.suppressed {
            self.reset_intent();
            return None;
        }
        out.accepted.then_some(out.volume_delta)
    }

    fn note_source(&self, source: &str) {
        let mut current = self.source.borrow_mut();
        if current.as_str() != source {
            source.clone_into(&mut current);
            self.synced.set(false);
        }
    }

    /// Forgets the wheel's gesture and any pending read (C# `ResetCompactVolumeWheelIntent`).
    fn reset_intent(&self) {
        self.baseline.set(Baseline::Idle);
        let mut state = self.wheel.get();
        state.accumulator = 0.0;
        state.last_wheel_utc_ticks = 0;
        state.is_wheel_active = false;
        self.wheel.set(state);
    }

    /// Queues a write of `volume` to the session, remembering `fallback` for a failure (C#
    /// `QueueSessionVolumeWrite`).
    fn queue_write(&self, volume: f32, fallback: f32, source: &str) {
        let id = self.fresh_id();
        self.write_id.set(id);
        self.send(Job::Write {
            id,
            source: source.to_owned(),
            volume,
            fallback,
        });
    }

    /// Queues a read of the session for `purpose`, cancelling any read still pending.
    fn request_read(&self, purpose: Baseline, source: &str) {
        let id = self.fresh_id();
        self.baseline_id.set(id);
        self.baseline.set(purpose);
        self.send(Job::Read {
            id,
            source: source.to_owned(),
        });
    }

    /// A request id no earlier one has.
    fn fresh_id(&self) -> u64 {
        let id = self.next_id.get() + 1;
        self.next_id.set(id);
        id
    }

    /// Hands `job` to the worker, starting it on first use.
    fn send(&self, job: Job) {
        if let Some(mixer) = self.mixer.get_or_init(Mixer::start) {
            let _ = mixer.jobs.send(job);
        }
    }
}

/// The level bar of the Slint HUD, in DIPs relative to the pill: its box and the filled share of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudBar {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
    /// The level shown, `0..=1` of the width (`0` while muted).
    pub level: f32,
}

/// The HUD of one frame as the Slint notch paints it, in DIPs relative to the pill's top-left corner.
#[derive(Debug, Clone, PartialEq)]
pub struct HudScene {
    /// Content opacity.
    pub alpha: f32,
    /// Overscroll pulse: horizontal scale about `origin_x` (`0..=1` of the width).
    pub pulse_scale: f64,
    /// Pivot of the pulse, `0..=1` of the pill's width.
    pub origin_x: f64,
    /// Speaker icon: left, top and side.
    pub icon: (f32, f32, f32),
    /// The percentage as shown, its right edge and the middle of its row, and its font size.
    pub label: (String, f32, f32, f32),
    /// The level bar.
    pub bar: HudBar,
}

impl VolumeHud {
    /// The HUD to paint at `now` in a pill `size` DIPs wide and tall; `None` while it is invisible.
    #[must_use]
    pub fn scene(&self, now: f64, size: (f32, f32)) -> Option<HudScene> {
        let alpha = self.fade.borrow().value(now).clamp(0.0, 1.0) as f32;
        if alpha <= 0.0 {
            return None;
        }
        let (pulse_scale, pulse_x) = self.pulse(now);
        let origin_x = self.overscroll.get().map_or(0.5, |(_, over)| over.origin_x);
        let volume = self.display.borrow().value(now).clamp(0.0, 1.0) as f32;
        let muted = self.muted.get();
        let mid = size.1 / 2.0;
        let left = ROW_SIDE + pulse_x as f32;
        let right = size.0 - ROW_SIDE + pulse_x as f32;
        let bar_left = left + ICON_SIZE + BAR_GAP;
        Some(HudScene {
            alpha,
            pulse_scale,
            origin_x,
            icon: (left, mid - ICON_SIZE / 2.0, ICON_SIZE),
            label: (percent_text(volume, muted), right, mid, LABEL_SIZE),
            bar: HudBar {
                x: bar_left,
                y: mid - BAR_HEIGHT / 2.0,
                w: (right - LABEL_BOX - LABEL_GAP - bar_left).max(1.0),
                h: BAR_HEIGHT,
                level: if muted { 0.0 } else { volume },
            },
        })
    }
}

/// The percentage the HUD shows; a muted session shows `0%`.
fn percent_text(volume: f32, muted: bool) -> String {
    let effective = if muted { 0.0 } else { f64::from(volume) };
    format!("{}%", (effective * 100.0).round().clamp(0.0, 100.0) as i32)
}

/// The morph and fade durations of the core's HUD transition, in milliseconds.
fn timings() -> (f64, f64) {
    let t = volume_hud_transition(&VolumeHudTransitionInput {
        entering: true,
        island_mode: false,
        enable_blur: false,
        collapsed_width: 0.0,
        collapsed_height: 0.0,
        collapsed_radius: 0.0,
    });
    (
        f64::from(t.morph_duration_ms),
        f64::from(t.fade_duration_ms),
    )
}

/// C# `MakeTwoStageSpringPulse`: rises from `rest` to `peak`, then springs back to `rest`.
fn two_stage(peak: f64, rest: f64, elapsed: f64) -> f64 {
    if elapsed < PULSE_PEAK_MS {
        rest + (peak - rest) * APPLE_OUT.apply(elapsed / PULSE_PEAK_MS)
    } else if elapsed < PULSE_END_MS {
        let t = (elapsed - PULSE_PEAK_MS) / (PULSE_END_MS - PULSE_PEAK_MS);
        peak + (rest - peak) * Ease::Spring.apply(t)
    } else {
        rest
    }
}

/// Linear interpolation from `from` to `to` by `t`.
fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * t
}

#[cfg(test)]
mod scene_tests {
    use super::*;

    #[test]
    fn the_scene_is_empty_until_the_hud_fades_in_and_then_shows_the_bar() {
        let hud = VolumeHud::new();
        assert!(hud.scene(0.0, (200.0, 60.0)).is_none());
        hud.show_sample(0.0, 0.5);
        let scene = hud.scene(5_000.0, (200.0, 60.0)).expect("faded in");
        assert_eq!(scene.label.0, "50%");
        assert!((scene.bar.level - 0.5).abs() < 1e-3);
        assert!((scene.pulse_scale - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn the_speaker_bar_and_percentage_sit_in_one_row_without_overlap() {
        let hud = VolumeHud::new();
        hud.show_sample(0.0, 0.0);
        let scene = hud.scene(5_000.0, (144.0, 60.0)).expect("faded in");
        assert!(scene.bar.x >= scene.icon.0 + scene.icon.2);
        assert!(scene.bar.x + scene.bar.w <= scene.label.1 - LABEL_BOX);
        assert!((scene.bar.y + scene.bar.h / 2.0 - scene.label.2).abs() < 1e-3);
    }

    #[test]
    fn worker_replies_carry_the_job_source() {
        let mut mixer = None;
        match perform(
            &mut mixer,
            &Job::Read {
                id: 7,
                source: "spotify.exe".to_owned(),
            },
        ) {
            Done::Read { id, source, .. } => {
                assert_eq!((id, source.as_str()), (7, "spotify.exe"));
            }
            other => panic!("expected read, got {other:?}"),
        }
        match perform(
            &mut mixer,
            &Job::Write {
                id: 8,
                source: "spotify.exe".to_owned(),
                volume: 0.5,
                fallback: 0.4,
            },
        ) {
            Done::Write { id, source, .. } => {
                assert_eq!((id, source.as_str()), (8, "spotify.exe"));
            }
            other => panic!("expected write, got {other:?}"),
        }
        match perform(
            &mut mixer,
            &Job::ToggleMute {
                source: "spotify.exe".to_owned(),
            },
        ) {
            Done::Mute { source, .. } => assert_eq!(source, "spotify.exe"),
            other => panic!("expected mute, got {other:?}"),
        }
    }

    #[test]
    fn a_changed_source_or_a_hidden_hud_forgets_the_synced_volume() {
        let hud = VolumeHud::new();
        hud.note_source("spotify.exe");
        hud.synced.set(true);
        hud.note_source("spotify.exe");
        assert!(hud.synced.get());
        hud.note_source("chrome.exe");
        assert!(!hud.synced.get());

        hud.note_source("spotify.exe");
        hud.synced.set(true);
        hud.volume.set(0.5);
        assert!(!hud.shown.get());
        let stepped = hud.wheel(Wheel {
            raw: 120,
            now: 1.0,
            source: "spotify.exe",
            may_show: true,
        });
        assert!(!stepped, "the first step waits for a fresh read");
        assert_eq!(hud.baseline.get(), Baseline::Step);
        assert!((hud.volume.get() - 0.5).abs() < f32::EPSILON);
    }
}
