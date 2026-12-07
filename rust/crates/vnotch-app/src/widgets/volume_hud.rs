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

use vnotch_core::audio::mixer::AudioMixerSnapshot;
use vnotch_core::foundation::math::{
    VolumeHudLayout, VolumeHudOverscroll, VolumeHudPaletteInput, VolumeHudStateInput,
    VolumeHudTransitionInput, volume_hud_palette, volume_hud_state, volume_hud_transition,
    volume_overscroll_spring,
};
use vnotch_core::platform::{VolumeWheelState, step_volume_wheel};
#[cfg(windows)]
use vnotch_rust::sys::m07::mixer_sessions::{
    audio_mixer_create, audio_mixer_destroy, audio_mixer_snapshot, set_session_volume,
    toggle_session_mute,
};
#[cfg(windows)]
use vnotch_rust::sys::m10::resolve_source_process_ids;
#[cfg(not(windows))]
use platform_stub::{
    audio_mixer_create, audio_mixer_destroy, audio_mixer_snapshot, resolve_source_process_ids,
    set_session_volume, toggle_session_mute,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

use crate::draw::{Color, FitText, Weight};
#[cfg(windows)]
use crate::draw::{Anchor};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::easing::{APPLE_OUT, Ease, Motion};
use crate::theme;
use crate::ticks::now_ticks;
use crate::{log};
#[cfg(windows)]
use crate::{icon_data};

/// Volume change per wheel notch (C# `VolumeScrollStep`).
const SCROLL_STEP: f32 = 0.05;
/// The HUD hides this long after its last step (C# `_volumeIndicatorHideTimer`).
const HIDE_AFTER_MS: f64 = 1200.0;
/// Tick segments of the level bar (C# `VolumeHudTickCount`).
const TICKS: usize = 40;
/// [`TICKS`] as the core's signed count.
const TICK_COUNT: i32 = 40;
/// Inset of the HUD content from the pill's edges (C# container margin `14,6`).
const INSET_X: f32 = 14.0;
const INSET_Y: f32 = 6.0;
/// The label row, the gap above the tick row and the tick row (C# grid rows `20`, `3` and `14`).
const LABEL_ROW: f32 = 20.0;
const TICK_GAP: f32 = 3.0;
const TICK_ROW: f32 = 14.0;
const GRID_HEIGHT: f32 = LABEL_ROW + TICK_GAP + TICK_ROW;
/// Side of the speaker icon and size of the percentage (C# `Viewbox 17x17`, `FontSize 12`).
const ICON_SIZE: f32 = 17.0;
const LABEL_SIZE: f32 = 12.0;
/// Size of one tick (C# tick `Border`).
const TICK_WIDTH: f32 = 2.4;
const TICK_HEIGHT: f32 = 9.2;
/// The bar follows the volume over this long (C# `_dur150`, `_easeAppleOut`).
const DISPLAY_MS: f64 = 150.0;
/// Overscroll pulse: it rises to its peak over the first stage, then springs back (C# `durPeak`, `durSettle`).
const PULSE_PEAK_MS: f64 = 85.0;
const PULSE_END_MS: f64 = 505.0;
/// Smallest left offset of the percentage (the core's `MinLeftX` in C# `UpdateVolumeIndicatorHud`).
const LABEL_MIN_X: f64 = 30.0;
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
#[derive(Clone, Copy)]
enum Done {
    /// The session's volume and mute state, or `None` when no audio session belongs to the source.
    Read {
        id: u64,
        session: Option<(f32, bool)>,
    },
    /// Whether the volume was written.
    Write { id: u64, ok: bool, fallback: f32 },
    /// Whether the mute was toggled.
    Mute { ok: bool },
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
            session: read_session(mixer, source),
        },
        Job::Write {
            id,
            source,
            volume,
            fallback,
        } => Done::Write {
            id: *id,
            ok: write_session(mixer, source, *volume),
            fallback: *fallback,
        },
        Job::ToggleMute { source } => Done::Mute {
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
#[derive(Clone, Copy, PartialEq, Eq)]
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
        self.drain(w.now, w.source);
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
    pub fn tick(&self, now: f64, source: &str) -> bool {
        let answered = self.drain(now, source);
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
        if self.baseline.get() == Baseline::Idle {
            self.request_read(Baseline::Sync, source);
        }
    }

    /// Sets the session's volume to `volume` (`0..=1`) from the Media page's bar. A read still pending is dropped so
    /// it cannot undo the drag (C# `SetVolumeFromMousePosition`).
    pub fn page_drag(&self, source: &str, volume: f32) {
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

    /// Draws the HUD inside `area` (window pixels) at `now`: the speaker, the percentage and the level bar.
    ///
    /// # Errors
    /// Returns the failing Direct2D or `DirectWrite` call.
    #[cfg(windows)]
    pub fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, now: f64) -> Result<()> {
        let alpha = self.fade.borrow().value(now).clamp(0.0, 1.0) as f32;
        if alpha <= 0.0 {
            return Ok(());
        }
        let board = Board {
            left: area.left,
            top: area.top,
            scale: cx.scale,
        };
        let (pulse_scale, pulse_x) = self.pulse(now);
        let origin = self.overscroll.get().map_or(0.5, |(_, over)| over.origin_x);
        let width = (area.right - area.left) / cx.scale;
        let height = (area.bottom - area.top) / cx.scale;
        let frame = Frame {
            board,
            width,
            height,
            dx: pulse_x as f32,
            volume: self.display.borrow().value(now).clamp(0.0, 1.0) as f32,
            muted: self.muted.get(),
        };
        let faded = cx.faded(alpha);
        let center = board.at(width * origin as f32, height / 2.0);
        faded.scaled(pulse_scale as f32, center, || {
            Self::draw_content(&faded, frame)
        })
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
    fn drain(&self, now: f64, source: &str) -> bool {
        let Some(Some(mixer)) = self.mixer.get() else {
            return false;
        };
        let batch = std::mem::take(&mut *mixer.done.lock().unwrap_or_else(PoisonError::into_inner));
        let answered = !batch.is_empty();
        let ctx = Wheel {
            raw: 0,
            now,
            source,
            may_show: false,
        };
        for done in batch {
            self.finish(done, ctx);
        }
        answered
    }

    /// Handles one answer of the worker.
    fn finish(&self, done: Done, ctx: Wheel<'_>) {
        match done {
            Done::Read { id, session } => self.read_done(id, session, ctx),
            Done::Write { id, ok, fallback } => {
                if !ok && id == self.write_id.get() {
                    self.revert(fallback, ctx.source);
                }
            }
            Done::Mute { ok } => {
                if ok {
                    self.request_read(Baseline::Sync, ctx.source);
                }
            }
        }
    }

    /// A read of the session finished: a wheel step waiting for it applies now.
    fn read_done(&self, id: u64, session: Option<(f32, bool)>, ctx: Wheel<'_>) {
        if id != self.baseline_id.get() {
            return;
        }
        let purpose = self.baseline.replace(Baseline::Idle);
        if purpose == Baseline::Idle {
            return;
        }
        match session {
            Some(session) => self.adopt(session, purpose, ctx),
            None if purpose == Baseline::Step => {
                self.synced.set(false);
                self.reset_intent();
                log::info("VOLUME", "No audio session found for wheel volume control.");
            }
            None => {}
        }
    }

    /// Takes the session's volume; a wheel step that waited for it applies now.
    fn adopt(&self, session: (f32, bool), purpose: Baseline, ctx: Wheel<'_>) {
        let (volume, muted) = session;
        self.volume.set(volume);
        self.muted.set(muted);
        self.synced.set(true);
        *self.display.borrow_mut() = Motion::at(f64::from(volume));
        if purpose == Baseline::Step {
            self.apply_step(Wheel {
                raw: self.pending_step.get(),
                now: ctx.now,
                source: ctx.source,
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

    /// The HUD's content: the speaker, the percentage and the level bar, in DIPs relative to the pill.
    #[cfg(windows)]
    fn draw_content(cx: &DrawCx<'_>, f: Frame) -> Result<()> {
        let text = percent_text(f.volume, f.muted);
        let measured = cx.text_width(&label(&text, cx.scale))? / cx.scale;
        let Some(layout) = layout(f.volume, f.muted, f.track(), measured) else {
            return Ok(());
        };
        let row = f.label_y();
        cx.icon(
            icon_data::AUDIO_OUTPUT,
            f.board
                .rect((f.left(), row - ICON_SIZE / 2.0), (ICON_SIZE, ICON_SIZE)),
            Color::WHITE,
        )?;
        cx.text_anchored(
            &label(&text, cx.scale),
            f.board.at(f.left() + layout.label_offset_x as f32, row),
            Anchor::Left,
        )?;
        let (argb, scale) = palette(layout.active_ticks);
        draw_ticks(cx, f, &argb, &scale)
    }
}

/// One lit or dimmed tick of the level bar, in DIPs relative to the pill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudTick {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
    /// Fill, `0xAARRGGBB`.
    pub argb: u32,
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
    /// The percentage as shown, its left edge and the middle of its row, and its font size.
    pub label: (String, f32, f32, f32),
    /// The level bar's ticks.
    pub ticks: Vec<HudTick>,
}

/// The width of a bold percentage of [`LABEL_SIZE`] in DIPs, estimated from the digit count: the Slint notch has no text
/// measurer, and the core only needs it to keep the percentage clear of the speaker.
fn label_width(text: &str) -> f32 {
    let digits = text.chars().filter(char::is_ascii_digit).count() as f32;
    LABEL_SIZE * (digits * 0.58 + 0.86)
}

impl VolumeHud {
    /// The HUD to paint at `now` in a pill `size` DIPs wide and tall; `None` while it is invisible.
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "the frame's numbers read best in one sequence"
    )]
    pub fn scene(&self, now: f64, size: (f32, f32)) -> Option<HudScene> {
        let alpha = self.fade.borrow().value(now).clamp(0.0, 1.0) as f32;
        if alpha <= 0.0 {
            return None;
        }
        let (pulse_scale, pulse_x) = self.pulse(now);
        let origin_x = self.overscroll.get().map_or(0.5, |(_, over)| over.origin_x);
        let f = Frame {
            board: Board {
                left: 0.0,
                top: 0.0,
                scale: 1.0,
            },
            width: size.0,
            height: size.1,
            dx: pulse_x as f32,
            volume: self.display.borrow().value(now).clamp(0.0, 1.0) as f32,
            muted: self.muted.get(),
        };
        let text = percent_text(f.volume, f.muted);
        let hud = layout(f.volume, f.muted, f.track(), label_width(&text))?;
        let row = f.label_y();
        let (argb, scale) = palette(hud.active_ticks);
        let pitch = f.track() / TICK_COUNT as f32;
        let ticks = argb
            .iter()
            .zip(scale.iter())
            .enumerate()
            .map(|(i, (argb, sy))| {
                let h = TICK_HEIGHT * *sy as f32;
                HudTick {
                    x: f.left() + (i as f32 + 0.5) * pitch - TICK_WIDTH / 2.0,
                    y: f.tick_y() - h / 2.0,
                    w: TICK_WIDTH,
                    h,
                    argb: *argb,
                }
            })
            .collect();
        Some(HudScene {
            alpha,
            pulse_scale,
            origin_x,
            icon: (f.left(), row - ICON_SIZE / 2.0, ICON_SIZE),
            label: (text, f.left() + hud.label_offset_x as f32, row, LABEL_SIZE),
            ticks,
        })
    }
}

/// One frame of the HUD: where it is drawn, the window's scale and the content it shows.
#[derive(Clone, Copy)]
struct Frame {
    board: Board,
    /// The pill's width and height in DIPs.
    width: f32,
    height: f32,
    /// The overscroll pulse's horizontal shift, in DIPs.
    dx: f32,
    /// The volume the bar shows, in `0..=1`.
    volume: f32,
    muted: bool,
}

impl Frame {
    /// The content's left edge, in DIPs.
    fn left(self) -> f32 {
        INSET_X + self.dx
    }

    /// The width of the level bar, in DIPs.
    fn track(self) -> f32 {
        (self.width - 2.0 * INSET_X).max(1.0)
    }

    /// The top of the label row, in DIPs: the content grid is centred in the pill.
    fn grid_top(self) -> f32 {
        INSET_Y + ((self.height - 2.0 * INSET_Y) - GRID_HEIGHT) / 2.0
    }

    /// The vertical centre of the label row, in DIPs.
    fn label_y(self) -> f32 {
        self.grid_top() + LABEL_ROW / 2.0
    }

    /// The vertical centre of the tick row, in DIPs.
    fn tick_y(self) -> f32 {
        self.grid_top() + LABEL_ROW + TICK_GAP + TICK_ROW / 2.0
    }
}

/// Maps DIPs relative to the pill's top-left to window pixels.
#[derive(Clone, Copy)]
struct Board {
    left: f32,
    top: f32,
    scale: f32,
}

impl Board {
    /// The window pixel at the DIP point `(x, y)`.
    fn at(self, x: f32, y: f32) -> (f32, f32) {
        (self.left + x * self.scale, self.top + y * self.scale)
    }

    /// The window pixel rectangle of the DIP rectangle at `origin` with `size`.
    fn rect(self, (x, y): (f32, f32), (w, h): (f32, f32)) -> (f32, f32, f32, f32) {
        let (left, top) = self.at(x, y);
        (left, top, w * self.scale, h * self.scale)
    }
}

/// Draws the level bar: one tick per segment, lit or dimmed and scaled by the core's palette.
#[cfg(windows)]
fn draw_ticks(cx: &DrawCx<'_>, f: Frame, argb: &[u32; TICKS], scale: &[f64; TICKS]) -> Result<()> {
    let pitch = f.track() / TICK_COUNT as f32;
    let y = f.tick_y();
    for (i, (color, sy)) in argb.iter().zip(scale.iter()).enumerate() {
        let x = f.left() + (i as f32 + 0.5) * pitch;
        let h = TICK_HEIGHT * *sy as f32;
        let rect = f
            .board
            .rect((x - TICK_WIDTH / 2.0, y - h / 2.0), (TICK_WIDTH, h));
        cx.rounded_rect(rect, TICK_WIDTH / 2.0 * f.board.scale, argb_color(*color))?;
    }
    Ok(())
}

/// The percentage the HUD shows; a muted session shows `0%`.
fn percent_text(volume: f32, muted: bool) -> String {
    let effective = if muted { 0.0 } else { f64::from(volume) };
    format!("{}%", (effective * 100.0).round().clamp(0.0, 100.0) as i32)
}

/// The percentage's text style at `scale`.
fn label(text: &str, scale: f32) -> FitText<'_> {
    FitText {
        text,
        size: LABEL_SIZE * scale,
        line_height: LABEL_SIZE * 1.3 * scale,
        weight: Weight::Bold,
        color: theme::INK_DIM,
        centered: false,
    }
}

/// The HUD layout for a bar `track` DIPs wide and a percentage `label` DIPs wide (C# `UpdateVolumeIndicatorHud`).
fn layout(volume: f32, muted: bool, track: f32, label: f32) -> Option<VolumeHudLayout> {
    let input = VolumeHudStateInput {
        volume: f64::from(volume),
        muted,
        tick_count: TICK_COUNT,
        track_width: f64::from(track),
        label_width: f64::from(label),
        min_left_x: LABEL_MIN_X,
    };
    let mut states = [0u8; TICKS];
    volume_hud_state(&input, &mut states).ok()
}

/// The tick colours and vertical scales for `active` lit ticks.
fn palette(active: i32) -> ([u32; TICKS], [f64; TICKS]) {
    let input = VolumeHudPaletteInput {
        tick_count: TICK_COUNT,
        active_ticks: active,
        media_rgb: None,
    };
    let mut argb = [0u32; TICKS];
    let mut scale = [1.0f64; TICKS];
    let _ = volume_hud_palette(&input, &mut argb, &mut scale);
    (argb, scale)
}

/// Splits an `0xAARRGGBB` colour from the core.
fn argb_color(argb: u32) -> Color {
    Color(
        (argb >> 16) as u8,
        (argb >> 8) as u8,
        argb as u8,
        (argb >> 24) as u8,
    )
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
        assert_eq!(scene.ticks.len(), TICKS);
        assert_eq!(scene.label.0, "50%");
        let lit = scene
            .ticks
            .iter()
            .filter(|t| t.argb != scene.ticks[TICKS - 1].argb)
            .count();
        assert!(lit > 0 && lit < TICKS);
        assert!((scene.pulse_scale - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn the_percentage_keeps_clear_of_the_speaker() {
        let hud = VolumeHud::new();
        hud.show_sample(0.0, 0.0);
        let scene = hud.scene(5_000.0, (200.0, 60.0)).expect("faded in");
        assert!(scene.label.1 >= scene.icon.0 + scene.icon.2);
    }
}
