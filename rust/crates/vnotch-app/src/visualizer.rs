//! The music visualizer of the collapsed notch (C# `Controls/MusicVisualizer.cs`): five bars driven by one
//! shared WASAPI loopback capture, and a play/pause morph into a glyph when the play state changes. The rules
//! live in `visualizer_math`; this module owns the capture worker and the Direct2D drawing.

#[cfg(windows)]
use std::sync::atomic::AtomicI64;
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(windows)]
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
#[cfg(windows)]
use std::thread;

use vnotch_core::audio::dsp::{
    BarFrameBuffers, BarFrameInput, bar_frame, compute_hashes_str, step_spring,
};
use vnotch_core::foundation::visualizer::{
    VisualizerMorphInput, VisualizerStepInput, VisualizerStepOutput,
    visualizer_compute_morph_quads, visualizer_step_bars,
};
#[cfg(windows)]
use vnotch_rust::events::{
    EventQueue, ShellEvent, acquire_shell_event_session, create_shell_event_session,
    destroy_shell_event_session,
};
#[cfg(windows)]
use vnotch_rust::sys::m07::loopback::{
    LegacyCallbacks, poll_loopback_levels, start_loopback, stop_loopback,
};
#[cfg(windows)]
use vnotch_rust::sys::m07::mixer::{volume_source_create, volume_source_destroy};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_FILL_MODE_WINDING,
    D2D1_GRADIENT_STOP,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, ID2D1Brush,
    ID2D1DeviceContext, ID2D1LinearGradientBrush, ID2D1PathGeometry, ID2D1RenderTarget,
};
#[cfg(windows)]
use windows::core::Result;
#[cfg(windows)]
use windows_numerics::{Matrix3x2, Vector2};
#[cfg(not(windows))]
use crate::widgets::canvas::shim::{Result, Vector2};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
#[cfg(windows)]
use windows_sys::Win32::System::SystemInformation::GetTickCount64;

use std::fmt::Write as _;

use crate::draw::Color;
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::widgets::canvas::Canvas;
use crate::easing::now_ms;
#[cfg(windows)]
use crate::visualizer_math::{DeviceEvent, activity_needs_restart, event_restarts_capture, has_fresh_audio};
use crate::visualizer_math::{
    BAR_PITCH_DIP, BAR_WIDTH_DIP, FrameClock, PLAYBACK_FEEDBACK_SECONDS, RunClock, VIZ_HEIGHT,
    VIZ_WIDTH, VisualizerState, capture_retry_due, dark_channel, feedback_active, feedback_targets,
    morph_stop,
};

/// Bars in the visualizer (`BarCount`).
const BAR_COUNT: usize = 5;
/// Bars rest at this height ratio (`MinHeightRatio`).
const MIN_HEIGHT_RATIO: f64 = 0.08;
/// Opacity the bars start from before the first tick (`_currentOpacity`).
const START_OPACITY: f64 = 0.2;
/// The visualizer's base colour: `MusicVisualizerBrush`, solid white.
const BASE_COLOR: [u8; 4] = [255, 255, 255, 255];
/// Bars the compact pill draws: the first four of the five bands.
const COMPACT_BARS: usize = 4;
#[cfg(windows)]
/// Device notifications drained per capture check.
const EVENT_BATCH: usize = 256;

/// Narrows a device-independent value to the `f32` Direct2D takes. Pixel values stay far inside `f32` range.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "Pixel coordinates and opacities are far inside f32 range"
)]
pub(crate) const fn to_f32(value: f64) -> f32 {
    value as f32
}

/// The bar gradient's dark end: the base colour's channels darkened by 0.55, opaque.
fn dark_color() -> [u8; 4] {
    let dark = dark_channel(BASE_COLOR[0]);
    [dark, dark, dark, BASE_COLOR[3]]
}

#[cfg(windows)]
/// Monotonic milliseconds from the OS, the clock the loopback stamps its samples with.
fn tick_ms() -> u64 {
    // SAFETY: `GetTickCount64` takes no arguments and has no preconditions.
    unsafe { GetTickCount64() }
}

/// Seconds on the monotonic clock the animation timelines run on.
fn seconds_now() -> f64 {
    now_ms() / 1000.0
}

#[cfg(not(windows))]
/// No display refresh query on this platform yet.
pub fn primary_refresh_hz() -> Option<u32> {
    None
}

#[cfg(windows)]
/// The refresh rate of the primary display in hertz, when the OS reports one above the 1 Hz "default".
#[must_use]
pub fn primary_refresh_hz() -> Option<u32> {
    // SAFETY: `DEVMODEW` is plain integer data, so the zeroed value is valid; its size is set before the call.
    let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
    mode.dmSize = u16::try_from(std::mem::size_of::<DEVMODEW>()).ok()?;
    // SAFETY: `mode` is a live `DEVMODEW` with its size set; a null device name selects the primary display.
    let found =
        unsafe { EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &raw mut mode) };
    (found != 0 && mode.dmDisplayFrequency > 1).then_some(mode.dmDisplayFrequency)
}

#[cfg(windows)]
/// Work queued for the capture worker (C# `_captureUpdateRequested`, `_captureRestartRequested`,
/// `_captureWorkerRunning`).
struct Requests {
    pending: bool,
    restart: bool,
    worker: bool,
}

/// Leases on the shared capture (C# `_captureLeaseCount`): one per visualizer that wants audio.
static LEASES: AtomicUsize = AtomicUsize::new(0);
#[cfg(windows)]
/// Handle of the running loopback session, `0` when none. The UI thread polls it without taking a lock.
static CAPTURE_HANDLE: AtomicI64 = AtomicI64::new(0);
#[cfg(windows)]
/// The endpoint the capture follows; empty follows the default render device (C# `_audioDeviceId`).
static DEVICE_ID: Mutex<String> = Mutex::new(String::new());
#[cfg(windows)]
/// Capture work requested by the UI thread and served by the worker.
static REQUESTS: Mutex<Requests> = Mutex::new(Requests {
    pending: false,
    restart: false,
    worker: false,
});
#[cfg(windows)]
/// Wakes the worker when work is requested.
static WORK: Condvar = Condvar::new();

#[cfg(windows)]
/// Locks `mutex`, recovering the data if another thread panicked while holding it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(not(windows))]
/// No loopback capture on this platform yet: the endpoint choice has no effect.
pub fn configure_audio_device(_device_id: &str) {}

#[cfg(windows)]
/// Applies the endpoint the capture follows (C# `ConfigureAudioDevice`). A change restarts the capture.
pub fn configure_audio_device(device_id: &str) {
    let changed = {
        let mut current = lock(&DEVICE_ID);
        if current.as_str() == device_id {
            false
        } else {
            device_id.clone_into(&mut current);
            true
        }
    };
    if changed {
        request_capture_update(true);
    }
}

#[cfg(windows)]
/// The endpoint the capture follows, copied out of the lock.
fn device_id_snapshot() -> String {
    lock(&DEVICE_ID).clone()
}

#[cfg(not(windows))]
fn request_capture_update(_restart: bool) {}

#[cfg(windows)]
/// Asks the worker to bring the capture in line with the leases (C# `RequestCaptureUpdate`). `restart` also
/// stops a running capture first. Starting the worker is the only spawn; it then lives for the process.
fn request_capture_update(restart: bool) {
    let mut requests = lock(&REQUESTS);
    requests.pending = true;
    requests.restart |= restart;
    if !requests.worker {
        match thread::Builder::new()
            .name("vnotch-visualizer-capture".to_owned())
            .spawn(capture_worker)
        {
            Ok(_detached) => requests.worker = true,
            Err(err) => crate::log::error(
                "VISUALIZER",
                &format!("capture worker failed to start: {err}"),
            ),
        }
    }
    WORK.notify_one();
}

#[cfg(windows)]
/// Blocks until work is requested, then takes it. Returns whether the capture must restart.
fn wait_for_work() -> bool {
    let mut requests = lock(&REQUESTS);
    while !requests.pending {
        requests = WORK.wait(requests).unwrap_or_else(PoisonError::into_inner);
    }
    requests.pending = false;
    std::mem::take(&mut requests.restart)
}

#[cfg(windows)]
/// The loopback capture and what it was started with. Only the worker thread touches it.
struct ActiveCapture {
    loopback: i64,
    events: i64,
    queue: Arc<EventQueue<ShellEvent>>,
    monitor: Option<i64>,
    started_ms: u64,
}

#[cfg(windows)]
/// The capture worker. It owns the capture, so starting and stopping it (which can block on the device) never
/// runs on the UI thread. Each request re-checks the leases, the capture's health and the device events.
fn capture_worker() {
    let mut capture: Option<ActiveCapture> = None;
    loop {
        let restart = wait_for_work();
        if LEASES.load(Ordering::Acquire) == 0 {
            stop_capture(&mut capture);
            continue;
        }
        let device_id = device_id_snapshot();
        if restart || needs_restart(capture.as_ref(), device_id.is_empty()) {
            stop_capture(&mut capture);
        }
        start_capture(&mut capture, &device_id);
    }
}

#[cfg(windows)]
/// Maps a shell event to the device notification the rules understand.
fn device_event(event: &ShellEvent) -> DeviceEvent {
    match event {
        ShellEvent::AudioLoopbackDeviceChanged { .. } => DeviceEvent::LoopbackDeviceChanged,
        ShellEvent::AudioVolumeEndpointsChanged { flow } => {
            DeviceEvent::VolumeEndpointsChanged { flow: *flow }
        }
        _ => DeviceEvent::Other,
    }
}

#[cfg(windows)]
/// Whether the running capture must be restarted (C# `AudioCaptureNeedsRestart`). Draining the device events
/// consumes them, as the C# poll does.
fn needs_restart(capture: Option<&ActiveCapture>, follows_default_device: bool) -> bool {
    let Some(active) = capture else {
        return false;
    };
    let poll = poll_loopback_levels(active.loopback)
        .map(|snapshot| (snapshot.is_active != 0, snapshot.timestamp_ms));
    if activity_needs_restart(poll, active.started_ms, tick_ms()) {
        return true;
    }
    let mut events = Vec::new();
    active.queue.drain_into(&mut events, EVENT_BATCH);
    events
        .iter()
        .any(|event| event_restarts_capture(device_event(event), follows_default_device))
}

/// Starts the loopback capture when none runs and a lease is held (C# `StartAudioCapture`). Failure leaves
/// the capture stopped; the next request tries again.
#[allow(
    clippy::too_many_lines,
    reason = "Mirrors C# `StartAudioCapture`: acquire, start and publish the capture in one step"
)]
#[cfg(windows)]
fn start_capture(capture: &mut Option<ActiveCapture>, device_id: &str) {
    if capture.is_some() || LEASES.load(Ordering::Acquire) == 0 {
        return;
    }
    let session = match create_shell_event_session(0) {
        Ok(session) => session,
        Err(err) => {
            crate::log::error("VISUALIZER", &format!("event session failed: {err:?}"));
            return;
        }
    };
    let Some(queue) = acquire_shell_event_session(session) else {
        let _ = destroy_shell_event_session(session);
        return;
    };
    let units: Vec<u16> = device_id.encode_utf16().collect();
    let requested = (!device_id.is_empty()).then_some(units.as_slice());
    match start_loopback(
        requested,
        Some(Arc::clone(&queue)),
        LegacyCallbacks::default(),
    ) {
        Ok((loopback, _format, _hresult)) => {
            let monitor = device_id
                .is_empty()
                .then(|| volume_source_create(true, Some(Arc::clone(&queue)), None).ok())
                .flatten();
            CAPTURE_HANDLE.store(loopback, Ordering::Release);
            *capture = Some(ActiveCapture {
                loopback,
                events: session,
                queue,
                monitor,
                started_ms: tick_ms(),
            });
        }
        Err((err, hresult)) => {
            crate::log::error(
                "VISUALIZER",
                &format!("loopback capture failed: {err:?} (0x{hresult:08X})"),
            );
            let _ = destroy_shell_event_session(session);
        }
    }
}

#[cfg(windows)]
/// Stops the loopback capture and releases what it held (C# `StopAudioCapture`). Stopping joins the capture
/// thread, which is why this runs on the worker.
fn stop_capture(capture: &mut Option<ActiveCapture>) {
    let Some(active) = capture.take() else {
        return;
    };
    CAPTURE_HANDLE.store(0, Ordering::Release);
    let _ = stop_loopback(active.loopback);
    if let Some(monitor) = active.monitor {
        let _ = volume_source_destroy(monitor);
    }
    let _ = destroy_shell_event_session(active.events);
}

/// One poll of the loopback levels (C# `GetLatestDisplayLevels`). An inactive capture is asked to restart.
struct Levels {
    values: [f32; BAR_COUNT],
    fresh: bool,
    beat: f64,
}

#[cfg(not(windows))]
fn poll_levels() -> Levels {
    Levels {
        values: [0.0; BAR_COUNT],
        fresh: false,
        beat: 0.0,
    }
}

#[cfg(windows)]
/// The latest levels, or silence when no capture runs or it does not answer.
fn poll_levels() -> Levels {
    let silent = Levels {
        values: [0.0; BAR_COUNT],
        fresh: false,
        beat: 0.0,
    };
    let handle = CAPTURE_HANDLE.load(Ordering::Acquire);
    if handle == 0 {
        return silent;
    }
    let Some(snapshot) = poll_loopback_levels(handle) else {
        return silent;
    };
    if snapshot.is_active == 0 {
        request_capture_update(false);
    }
    Levels {
        values: snapshot.levels,
        fresh: has_fresh_audio(
            snapshot.has_fresh_audio != 0,
            snapshot.timestamp_ms,
            tick_ms(),
        ),
        beat: f64::from(snapshot.beat_accent),
    }
}

/// Bar physics and the heights they are drawn from (C# `_currentOpacity`, `_currentHeights`,
/// `_smoothedHeights`, `_sortedHeights`, `_drawHeights`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bars {
    opacity: f64,
    current: [f64; BAR_COUNT],
    smoothed: [f64; BAR_COUNT],
    sorted: [f64; BAR_COUNT],
    draw: [f64; BAR_COUNT],
}

impl Default for Bars {
    fn default() -> Self {
        Self {
            opacity: START_OPACITY,
            current: [MIN_HEIGHT_RATIO; BAR_COUNT],
            smoothed: [MIN_HEIGHT_RATIO; BAR_COUNT],
            sorted: [0.0; BAR_COUNT],
            draw: [MIN_HEIGHT_RATIO; BAR_COUNT],
        }
    }
}

/// A critically damped spring: a value and its velocity (C# `M07Native.StepVisualizerSpring`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Spring {
    value: f64,
    velocity: f64,
}

impl Spring {
    /// Steps the spring towards `target` over `dt` seconds.
    fn step(&mut self, target: f64, dt: f64) {
        step_spring(&mut self.value, &mut self.velocity, target, dt);
    }
}

/// The play/pause morph's springs: the icon mix, the play glyph and the check glyph (C# `_iconMix`,
/// `_playMix`, `_checkMix`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Morph {
    icon: Spring,
    play: Spring,
    check: Spring,
}

/// One frame of the visualizer: the morph quads, and the opacities.
struct Frame {
    quads: [f64; BAR_COUNT * 8],
    step: VisualizerStepOutput,
    icon_mix: f64,
}

/// Where a frame lands: the pixel origin of its top-left corner and the DIP-to-pixel scale.
#[derive(Clone, Copy)]
pub(crate) struct Placement {
    /// Left edge in pixels.
    pub(crate) x: f64,
    /// Top edge in pixels.
    pub(crate) y: f64,
    /// Pixels per DIP.
    pub(crate) scale: f64,
}

impl Placement {
    /// The pixel point of a point given in DIPs from the frame's top-left corner.
    fn point(self, dip: (f64, f64)) -> Vector2 {
        Vector2 {
            X: to_f32(self.x + dip.0 * self.scale),
            Y: to_f32(self.y + dip.1 * self.scale),
        }
    }
}

/// The music visualizer (C# `MusicVisualizer`). `set_*` mirror the C# property setters, and each runs the
/// same reaction the C# callback does; `tick` is the render-loop step and `draw` paints the current frame.
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent flags mirror separate C# state: input properties, visibility, rendering and lease"
)]
pub struct Visualizer {
    track_id: String,
    playing: bool,
    buffering: bool,
    state: VisualizerState,
    visible: bool,
    rendering: bool,
    copied: bool,
    holds_lease: bool,
    feedback_until: f64,
    clock: RunClock,
    frames: FrameClock,
    target_fps: f64,
    last_retry_ms: Option<f64>,
    bars: Bars,
    morph: Morph,
    hash_sid: Option<String>,
    no_audio_hash: [u32; BAR_COUNT],
    floor_hash: [u32; BAR_COUNT],
}

impl Default for Visualizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Visualizer {
    /// A visualizer at rest: no track, not visible, nothing captured.
    #[must_use]
    pub fn new() -> Self {
        Self {
            track_id: String::new(),
            playing: false,
            buffering: false,
            state: VisualizerState::Idle,
            visible: false,
            rendering: false,
            copied: false,
            holds_lease: false,
            feedback_until: 0.0,
            clock: RunClock::default(),
            frames: FrameClock::default(),
            target_fps: 60.0,
            last_retry_ms: None,
            bars: Bars::default(),
            morph: Morph::default(),
            hash_sid: None,
            no_audio_hash: [0; BAR_COUNT],
            floor_hash: [0; BAR_COUNT],
        }
    }

    /// Sets the rate the physics steps at (C# `AnimationConfig.TargetFps`).
    pub fn set_target_fps(&mut self, fps: f64) {
        self.target_fps = fps;
    }

    /// Sets the track identity (C# `TrackId`). A change resets the morph unless a copy feedback shows.
    pub fn set_track_id(&mut self, track_id: &str) {
        if self.track_id == track_id {
            return;
        }
        track_id.clone_into(&mut self.track_id);
        if !self.copied {
            self.reset_playback_feedback();
        }
        self.update_internal_state(seconds_now());
    }

    /// Sets whether the track plays (C# `IsPlaying`). A change while visible starts the 1.5 s morph.
    pub fn set_playing(&mut self, playing: bool) {
        if self.playing == playing {
            return;
        }
        self.playing = playing;
        let now = seconds_now();
        if self.visible && !self.track_id.is_empty() && !self.copied {
            self.feedback_until = self.clock.elapsed(now) + PLAYBACK_FEEDBACK_SECONDS;
            self.start_rendering(now);
        }
        self.update_internal_state(now);
    }

    /// Sets whether the track is buffering or being scrubbed (C# `IsBuffering`), which shows the seeking bars.
    pub fn set_buffering(&mut self, buffering: bool) {
        if self.buffering == buffering {
            return;
        }
        self.buffering = buffering;
        self.update_internal_state(seconds_now());
    }

    /// Sets whether the visualizer is on screen (C# `IsLoaded && IsVisible`). Hidden visualizers stop
    /// rendering and give up their capture lease.
    pub fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.update_rendering_state(seconds_now());
    }

    /// Whether the render loop needs frames: the physics or the morph still move, or the capture must be
    /// checked.
    #[must_use]
    pub const fn wants_frames(&self) -> bool {
        self.rendering
    }

    /// One render-loop step (C# `OnRendering`): advances the physics by the frame time, keeps the capture
    /// leased, and stops rendering once everything has settled.
    pub fn tick(&mut self) {
        if !self.rendering {
            return;
        }
        let now = seconds_now();
        let Some(dt) = self.frames.try_advance(now, self.target_fps) else {
            return;
        };
        self.ensure_capture_started(false);
        if dt <= 0.0 {
            return;
        }
        let total = self.clock.elapsed(now);
        let previous_opacity = self.bars.opacity;
        let bars_settled = self.step_bars(dt, total);
        let feedback_active = self.step_morph(dt, total);
        let draw_settled = self.bars_draw_settled();
        let opacity_changed = (previous_opacity - self.bars.opacity).abs() > 1e-4;
        let copied_settled = self.copied_feedback_settled();
        if copied_settled {
            self.stop_rendering(total);
        }
        let at_rest = bars_settled
            && draw_settled
            && !opacity_changed
            && !feedback_active
            && self.state == VisualizerState::Paused;
        if copied_settled || at_rest {
            self.release_if_not_playing(total);
        }
    }

    /// Stops rendering, and gives up the capture lease, unless the track plays.
    fn release_if_not_playing(&mut self, now: f64) {
        if self.state != VisualizerState::Playing {
            self.stop_rendering(now);
            self.release_capture_lease();
        }
    }

    /// Forces the bars to `heights` (fractions of the visualizer height) at full opacity: the snapshot tool's fixed
    /// pose. It does not touch the capture.
    pub fn set_sample_pose(&mut self, heights: &[f64]) {
        self.bars.opacity = 1.0;
        for (bar, height) in self.bars.draw.iter_mut().zip(heights) {
            *bar = *height;
        }
    }

#[cfg(windows)]
    /// Paints the current frame with the visualizer's top-left corner at `origin` (pixels) in `tint`, scaled by the
    /// frame's fade: the four bars, or the play/pause morph while the play state changes. The bars are drawn sharp.
    ///
    /// # Errors
    /// Returns the failing Direct2D call.
    pub fn draw(&self, cx: &DrawCx<'_>, origin: (f32, f32), tint: Color) -> Result<()> {
        let scale = f64::from(cx.scale);
        let frame = self.frame(scale);
        let fade = to_f32(frame.step.frame_opacity);
        if fade <= 0.0 {
            return Ok(());
        }
        let place = Placement {
            x: f64::from(origin.0),
            y: f64::from(origin.1),
            scale,
        };
        if frame.step.morph_opacity > 0.0 {
            let alpha = cx.alpha * fade * to_f32(frame.step.morph_opacity);
            paint_morph(cx.dc, &frame, place, alpha)?;
        }
        if frame.step.bars_opacity > 0.0 {
            let color = Color(
                tint.0,
                tint.1,
                tint.2,
                alpha_byte(fade * to_f32(frame.step.bars_opacity)),
            );
            paint_bars(cx, origin, &self.bars.draw, color)?;
        }
        Ok(())
    }

    /// [`Self::draw`] on a [`Canvas`] (the Slint notch): the same bars and morph, the morph's vertical gradient painted
    /// by [`Canvas::gradient_path`].
    ///
    /// # Errors
    /// Returns the failing canvas call.
    pub fn draw_canvas(&self, cx: &dyn Canvas, origin: (f32, f32), tint: Color) -> Result<()> {
        let scale = f64::from(cx.scale());
        let frame = self.frame(scale);
        let fade = to_f32(frame.step.frame_opacity);
        if fade <= 0.0 {
            return Ok(());
        }
        let place = Placement {
            x: f64::from(origin.0),
            y: f64::from(origin.1),
            scale,
        };
        if frame.step.morph_opacity > 0.0 {
            let mut data = String::new();
            for quad in frame.quads.as_chunks::<8>().0 {
                for (i, corner) in quad.as_chunks::<2>().0.iter().enumerate() {
                    let p = place.point((corner[0], corner[1]));
                    let _ = write!(data, "{}{:.3},{:.3} ", if i == 0 { 'M' } else { 'L' }, p.X, p.Y);
                }
                data.push_str("Z ");
            }
            let mix = to_f32(frame.icon_mix);
            let stops = (morph_stop(BASE_COLOR, mix), morph_stop(dark_color(), mix));
            cx.gradient_path(&data, stops, fade * to_f32(frame.step.morph_opacity))?;
        }
        if frame.step.bars_opacity > 0.0 {
            let color = Color(
                tint.0,
                tint.1,
                tint.2,
                alpha_byte(fade * to_f32(frame.step.bars_opacity)),
            );
            paint_bars(cx, origin, &self.bars.draw, color)?;
        }
        Ok(())
    }

    /// Starts rendering (C# `StartRendering`): the stopwatch runs and the frame clock restarts.
    fn start_rendering(&mut self, now: f64) {
        if self.rendering {
            return;
        }
        self.rendering = true;
        self.clock.start(now);
        self.frames.reset(now);
    }

    /// Stops rendering (C# `StopRendering`): the stopwatch holds still.
    fn stop_rendering(&mut self, now: f64) {
        if !self.rendering {
            return;
        }
        self.rendering = false;
        self.clock.stop(now);
    }

    /// Recomputes the visible state from the inputs (C# `UpdateInternalState`), then keeps the capture leased
    /// while the state needs audio.
    fn update_internal_state(&mut self, now: f64) {
        let old = self.state;
        let state =
            VisualizerState::from_inputs(!self.track_id.is_empty(), self.buffering, self.playing);
        self.state = state;
        if old != state {
            self.update_rendering_state(now);
            if state == VisualizerState::Idle {
                self.release_capture_lease();
            }
        }
        self.ensure_capture_started(old != state);
    }

    /// Renders while the visualizer is visible and not idle; otherwise stops, resets the morph and gives up
    /// the lease (C# `UpdateRenderingState`).
    fn update_rendering_state(&mut self, now: f64) {
        if !self.visible || self.state == VisualizerState::Idle {
            self.reset_playback_feedback();
            self.stop_rendering(now);
            self.release_capture_lease();
            return;
        }
        self.start_rendering(now);
    }

    /// Returns the morph and the copy state to rest (C# `ResetPlaybackFeedback`).
    fn reset_playback_feedback(&mut self) {
        self.feedback_until = 0.0;
        self.copied = false;
        self.morph = Morph {
            play: Spring {
                value: if self.playing { 1.0 } else { 0.0 },
                velocity: 0.0,
            },
            ..Morph::default()
        };
    }

    /// Takes a lease on the shared capture; returns whether this visualizer did not hold one already.
    fn acquire_capture_lease(&mut self) -> bool {
        if self.holds_lease {
            return false;
        }
        self.holds_lease = true;
        LEASES.fetch_add(1, Ordering::AcqRel);
        true
    }

    /// Gives up this visualizer's lease. The last one out asks the worker to stop the capture.
    fn release_capture_lease(&mut self) {
        if !self.holds_lease {
            return;
        }
        self.holds_lease = false;
        if LEASES.fetch_sub(1, Ordering::AcqRel) == 1 {
            request_capture_update(false);
        }
    }

    /// Leases the capture while the visualizer is visible and needs audio, and asks the worker to (re)start it
    /// when due (C# `EnsureAudioCaptureStarted`).
    fn ensure_capture_started(&mut self, force: bool) {
        if !self.visible || !self.state.needs_audio() {
            return;
        }
        let new_lease = self.acquire_capture_lease();
        let now = now_ms();
        let since_last = self.last_retry_ms.map(|last| now - last);
        if !capture_retry_due(new_lease, force, since_last) {
            return;
        }
        self.last_retry_ms = Some(now);
        request_capture_update(false);
    }

    /// Steps the bars by one frame from the latest levels (C# `UpdateAnimation`). Returns whether every bar
    /// settled.
    fn step_bars(&mut self, dt: f64, total: f64) -> bool {
        self.ensure_hashes();
        let levels = poll_levels();
        let input = BarFrameInput {
            state: self.state as i32,
            dt,
            total_sec: total,
            has_fresh_audio: levels.fresh,
            beat_accent: levels.beat,
            levels: &levels.values,
            no_audio_hash: &self.no_audio_hash,
            floor_hash: &self.floor_hash,
        };
        let mut buffers = BarFrameBuffers {
            current_opacity: &mut self.bars.opacity,
            current_heights: &mut self.bars.current,
            smoothed_heights: &mut self.bars.smoothed,
            sorted_heights: &mut self.bars.sorted,
            draw_heights: &mut self.bars.draw,
        };
        bar_frame(&input, &mut buffers)
    }

    /// Recomputes the per-bar seeds when the track changes (C# `EnsureHashCache`).
    fn ensure_hashes(&mut self) {
        if self.hash_sid.as_deref() == Some(self.track_id.as_str()) {
            return;
        }
        compute_hashes_str(
            &self.track_id,
            &mut self.no_audio_hash,
            &mut self.floor_hash,
        );
        self.hash_sid = Some(self.track_id.clone());
    }

    /// Steps the morph springs (C# `UpdatePlaybackFeedback`). Returns whether the morph is still active.
    fn step_morph(&mut self, dt: f64, total: f64) -> bool {
        let (check_target, icon_target) = feedback_targets(
            self.copied,
            total,
            self.feedback_until,
            self.morph.check.value,
        );
        self.morph.check.step(check_target, dt);
        self.morph.icon.step(icon_target, dt);
        self.morph
            .play
            .step(if self.playing { 1.0 } else { 0.0 }, dt);
        feedback_active(icon_target, self.morph.icon.value)
    }

    /// Whether a copy check mark has finished its morph and the play glyph is at rest.
    fn copied_feedback_settled(&self) -> bool {
        let play_rest = if self.playing { 1.0 } else { 0.0 };
        self.copied
            && (self.morph.icon.value - 1.0).abs() < 1e-6
            && (self.morph.check.value - 1.0).abs() < 1e-6
            && (self.morph.play.value - play_rest).abs() < 1e-6
    }

    /// Whether the drawn heights have caught up with the smoothed ones (C# `TryComputeBarFrame` settled flag).
    fn bars_draw_settled(&self) -> bool {
        visualizer_step_bars(&self.step_input(1.0), None).is_ok_and(|step| step.draw_settled)
    }

    /// The step input for the current state at `dpi` pixels per DIP.
    fn step_input(&self, dpi: f64) -> VisualizerStepInput<'_> {
        VisualizerStepInput {
            current_heights: Some(&self.bars.current[..]),
            smoothed_heights: Some(&self.bars.smoothed[..]),
            draw_heights: Some(&self.bars.draw[..]),
            bar_count: BAR_COUNT,
            width: f64::from(VIZ_WIDTH),
            height: f64::from(VIZ_HEIGHT),
            dpi_scale_x: dpi,
            dpi_scale_y: dpi,
            current_opacity: self.bars.opacity,
            icon_mix: self.morph.icon.value,
        }
    }

    /// The bars and morph geometry for this frame, snapped at `dpi` pixels per DIP (C# `RenderFrame`).
    fn frame(&self, dpi: f64) -> Frame {
        let mut rects = [0.0; BAR_COUNT * 4];
        let step = visualizer_step_bars(&self.step_input(dpi), Some(&mut rects)).unwrap_or(
            VisualizerStepOutput {
                corner_radius: 0.0,
                frame_opacity: 0.0,
                morph_opacity: 0.0,
                bars_opacity: 0.0,
                draw_settled: true,
            },
        );
        let morph_input = VisualizerMorphInput {
            bar_count: BAR_COUNT,
            width: f64::from(VIZ_WIDTH),
            height: f64::from(VIZ_HEIGHT),
            play_mix: self.morph.play.value,
            check_mix: self.morph.check.value,
            icon_mix: self.morph.icon.value,
        };
        let mut quads = [0.0; BAR_COUNT * 8];
        let _ = visualizer_compute_morph_quads(&morph_input, &rects, &mut quads);
        Frame {
            quads,
            step,
            icon_mix: self.morph.icon.value,
        }
    }
}

impl Drop for Visualizer {
    fn drop(&mut self) {
        let now = seconds_now();
        self.reset_playback_feedback();
        self.stop_rendering(now);
        self.release_capture_lease();
    }
}

#[cfg(windows)]
/// A linear gradient brush from `top` at the brush's `y = 0` to `bottom` at `y = 1`, with `alpha` opacity.
/// Callers map the unit square onto the shape with the brush transform.
fn vertical_gradient(
    dc: &ID2D1DeviceContext,
    top: [f32; 4],
    bottom: [f32; 4],
    alpha: f32,
) -> Result<ID2D1LinearGradientBrush> {
    let stop = |position: f32, color: [f32; 4]| D2D1_GRADIENT_STOP {
        position,
        color: D2D1_COLOR_F {
            r: color[0],
            g: color[1],
            b: color[2],
            a: color[3],
        },
    };
    let stops = [stop(0.0, top), stop(1.0, bottom)];
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2 { X: 0.0, Y: 0.0 },
        endPoint: Vector2 { X: 0.0, Y: 1.0 },
    };
    // The device context's own `CreateGradientStopCollection` takes the D2D 1.1 arguments; the render target's
    // takes the gamma and extend mode this gradient needs, so the call goes through the base interface.
    let target: &ID2D1RenderTarget = dc;
    // SAFETY: plain Direct2D calls on live objects; `stops` and `props` outlive the calls that read them.
    unsafe {
        let collection =
            target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        let brush = target.CreateLinearGradientBrush(&raw const props, None, &collection)?;
        brush.SetOpacity(alpha);
        Ok(brush)
    }
}

/// Paints the compact pill's bars (Island's look): flat, rounded bars in `color` (its alpha is the bars' opacity),
/// one per leading `heights` entry (a fraction of the visualizer height), centred on the visualizer's middle.
fn paint_bars(cx: &dyn Canvas, origin: (f32, f32), heights: &[f64], color: Color) -> Result<()> {
    let s = cx.scale();
    let width = BAR_WIDTH_DIP * s;
    let middle = origin.1 + VIZ_HEIGHT * s / 2.0;
    for (i, height) in heights.iter().take(COMPACT_BARS).enumerate() {
        let tall = to_f32(*height) * VIZ_HEIGHT * s;
        let left = origin.0 + BAR_PITCH_DIP * s * i as f32;
        cx.rounded_rect((left, middle - tall / 2.0, width, tall), width / 2.0, color)?;
    }
    Ok(())
}

/// An opacity in `0..=1` as the colour's alpha byte.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The value is clamped to 0..=255 first"
)]
fn alpha_byte(alpha: f32) -> u8 {
    (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(windows)]
/// Paints the morph (C# `_morphGeometry`): the five bar quads as one filled path, with the morph brush blended
/// toward white by the icon mix.
fn paint_morph(dc: &ID2D1DeviceContext, frame: &Frame, place: Placement, alpha: f32) -> Result<()> {
    let mut points = [[Vector2 { X: 0.0, Y: 0.0 }; 4]; BAR_COUNT];
    for (quad, corners) in frame.quads.as_chunks::<8>().0.iter().zip(points.iter_mut()) {
        for (corner, point) in quad.as_chunks::<2>().0.iter().zip(corners.iter_mut()) {
            *point = place.point((corner[0], corner[1]));
        }
    }
    let (min, max) = bounds(&points);
    let mix = to_f32(frame.icon_mix);
    let brush = vertical_gradient(
        dc,
        morph_stop(BASE_COLOR, mix),
        morph_stop(dark_color(), mix),
        alpha,
    )?;
    let matrix = Matrix3x2 {
        M11: max.X - min.X,
        M12: 0.0,
        M21: 0.0,
        M22: max.Y - min.Y,
        M31: min.X,
        M32: min.Y,
    };
    let geometry = morph_geometry(dc, &points)?;
    // SAFETY: plain Direct2D calls on the live context; `matrix` outlives the call that reads it.
    unsafe {
        brush.SetTransform(&raw const matrix);
        dc.FillGeometry(&geometry, &brush, None::<&ID2D1Brush>);
    }
    Ok(())
}

#[cfg(windows)]
/// The smallest and largest corner of all quads.
fn bounds(points: &[[Vector2; 4]; BAR_COUNT]) -> (Vector2, Vector2) {
    let mut min = Vector2 {
        X: f32::MAX,
        Y: f32::MAX,
    };
    let mut max = Vector2 {
        X: f32::MIN,
        Y: f32::MIN,
    };
    for corner in points.iter().flatten() {
        min.X = min.X.min(corner.X);
        min.Y = min.Y.min(corner.Y);
        max.X = max.X.max(corner.X);
        max.Y = max.Y.max(corner.Y);
    }
    (min, max)
}

#[cfg(windows)]
/// A path of one closed, filled, non-zero figure per quad (C# `StreamGeometry` with `FillRule.Nonzero`).
fn morph_geometry(
    dc: &ID2D1DeviceContext,
    points: &[[Vector2; 4]; BAR_COUNT],
) -> Result<ID2D1PathGeometry> {
    // SAFETY: plain Direct2D calls on live objects; the sink is closed before the geometry is used.
    unsafe {
        let geometry = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        for quad in points {
            sink.BeginFigure(quad[0], D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&quad[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        }
        sink.Close()?;
        Ok(geometry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_end_is_the_base_darkened_and_opaque() {
        assert_eq!(dark_color(), [140, 140, 140, 255]);
    }

    #[test]
    fn placement_maps_dips_to_pixels() {
        let place = Placement {
            x: 10.0,
            y: 5.0,
            scale: 2.0,
        };
        let point = place.point((1.5, 3.0));
        assert!((point.X - 13.0).abs() < 1e-6);
        assert!((point.Y - 11.0).abs() < 1e-6);
    }
}
