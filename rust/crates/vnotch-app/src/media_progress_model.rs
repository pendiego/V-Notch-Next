//! The Media page's progress bar as the C# `MediaPlaybackView` drives it: the displayed ratio follows the
//! engine's position, with a spring after seeks, eased rewinds on track changes, external-seek animations,
//! a catch-up when the page appears, click and drag seeking, and backward-jitter suppression.
//!
//! Dependency-free so it can be unit-tested natively; the spring integrator is injected. Times are
//! milliseconds on a monotonic clock, positions seconds.

/// State of the progress spring (C# `VnProgressSpringStateV2`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpringState {
    /// Rendered ratio.
    pub display: f64,
    /// Ratio the spring heads to.
    pub target: f64,
    /// Filtered target.
    pub spring_target: f64,
    /// Velocity.
    pub velocity: f64,
    /// Frames inside the settle threshold.
    pub settle_frames: i32,
}

/// One spring step: `(state, frame seconds, playback rate, elapsed ms)`; returns whether it settled.
pub type SpringStep = fn(&mut SpringState, f64, f64, f64) -> bool;

/// Playback phase of an engine frame (C# `ProgressState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Playing.
    Playing,
    /// A user or external seek is settling.
    Seeking,
    /// Paused, stopped, idle or unknown.
    Other,
}

/// The engine's progress frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Position in seconds.
    pub position: f64,
    /// Duration in seconds (`0` when unknown).
    pub duration: f64,
    /// Phase.
    pub phase: Phase,
    /// The timeline is live or unknown.
    pub indeterminate: bool,
    /// The duration changed since the previous frame.
    pub duration_just_changed: bool,
}

/// The media fields the bar reacts to (C# `UpdateProgressTracking`).
#[derive(Debug, Clone, Copy)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Mirrors the independent flags of the C# progress snapshot"
)]
pub struct Media<'a> {
    /// Source app id.
    pub source_app: &'a str,
    /// Session instance key.
    pub session_key: &'a str,
    /// Track title; empty when nothing is published.
    pub track: &'a str,
    /// Artist.
    pub artist: &'a str,
    /// The session plays.
    pub playing: bool,
    /// Reported position in seconds.
    pub position: f64,
    /// Reported duration in seconds.
    pub duration: f64,
    /// The timeline is live, unknown or unreasonably long.
    pub indeterminate: bool,
    /// Browser-like progress source (C# `IsLikelyBrowserProgressSource`).
    pub browser_source: bool,
    /// Browser, `YouTube` or `SoundCloud` platform.
    pub browser_platform: bool,
    /// Playback rate.
    pub rate: f64,
}

impl Media<'_> {
    fn has_timeline(&self) -> bool {
        !self.indeterminate && self.duration > 0.0
    }
}

/// What happens when an eased bar animation completes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Completion {
    Rewind { new_duration: f64 },
    ExternalSeek { target: f64 },
    CatchUp { target: f64 },
}

/// An eased animation of the bar's scale; while it runs it hides the local value (WPF animation layer).
#[derive(Debug, Clone, Copy, PartialEq)]
struct BarAnim {
    from: f64,
    to: f64,
    start: f64,
    duration: f64,
    completion: Completion,
}

impl BarAnim {
    fn value(&self, now: f64) -> f64 {
        let t = ((now - self.start) / self.duration).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * exp_out_6(t)
    }

    fn done(&self, now: f64) -> bool {
        now - self.start >= self.duration
    }
}

/// `_easeExpOut6`.
fn exp_out_6(t: f64) -> f64 {
    let ease_in = |x: f64| ((6.0 * x).exp() - 1.0) / (6.0_f64.exp() - 1.0);
    1.0 - ease_in(1.0 - t)
}

/// The time label counting during a rewind or an external seek.
#[derive(Debug, Clone, Copy, PartialEq)]
enum TextAnim {
    Rewind {
        start: f64,
        duration: f64,
        from_seconds: f64,
    },
    Seek {
        start: f64,
        duration: f64,
        from: f64,
        to: f64,
    },
}

/// The running spring.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SpringRun {
    state: SpringState,
    start: f64,
    last: f64,
}

const NEVER: f64 = f64::NEG_INFINITY;
const SOURCE_SMOOTH_SECONDS: f64 = 2.0;
const END_SEEK_MARGIN: f64 = 1.5;
const DRAG_THRESHOLD: f64 = 3.0;
const SPRING_DRAG_THRESHOLD: f64 = 25.0;

/// The progress bar's state.
#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Mirrors the independent flags of MediaPlaybackView's progress state machine"
)]
pub struct Model {
    step: SpringStep,
    display: f64,
    target: f64,
    spring_target: f64,
    velocity: f64,
    settle_frames: i32,
    seek_spring: bool,
    click_pending: bool,
    dragging: bool,
    catch_up: bool,
    rewinding: bool,
    allow_backward_until: f64,
    block_backward_until: f64,
    suppress_external_until: f64,
    protect_target_until: f64,
    last_prev_rewind: f64,
    mouse_down_x: f64,
    drag_position: f64,
    last_rendered: f64,
    last_second: i64,
    local: f64,
    anim: Option<BarAnim>,
    text_anim: Option<TextAnim>,
    spring: Option<SpringRun>,
    current_text: String,
    remaining_text: String,
    signature: String,
    session_app: String,
    session_key: String,
    has_track: bool,
    rate: f64,
    browser_source: bool,
    browser_platform: bool,
    indeterminate_shown: bool,
    pulse_start: Option<f64>,
    last_frame: Option<Frame>,
}

impl Model {
    /// A bar at zero with `0:00` labels, stepping its spring with `step`.
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "Initializer of every field of the state machine"
    )]
    pub fn new(step: SpringStep) -> Self {
        Self {
            step,
            display: 0.0,
            target: 0.0,
            spring_target: 0.0,
            velocity: 0.0,
            settle_frames: 0,
            seek_spring: false,
            click_pending: false,
            dragging: false,
            catch_up: false,
            rewinding: false,
            allow_backward_until: NEVER,
            block_backward_until: NEVER,
            suppress_external_until: NEVER,
            protect_target_until: NEVER,
            last_prev_rewind: NEVER,
            mouse_down_x: 0.0,
            drag_position: 0.0,
            last_rendered: 0.0,
            last_second: -1,
            local: 0.0,
            anim: None,
            text_anim: None,
            spring: None,
            current_text: "0:00".to_owned(),
            remaining_text: "0:00".to_owned(),
            signature: String::new(),
            session_app: String::new(),
            session_key: String::new(),
            has_track: false,
            rate: 1.0,
            browser_source: false,
            browser_platform: false,
            indeterminate_shown: false,
            pulse_start: None,
            last_frame: None,
        }
    }

    /// The bar's filled ratio at `now`.
    #[must_use]
    pub fn ratio(&self, now: f64) -> f64 {
        self.anim
            .filter(|a| !a.done(now))
            .map_or(self.local, |a| a.value(now))
            .clamp(0.0, 1.0)
    }

    /// The elapsed-time label.
    #[must_use]
    pub fn current_text(&self) -> &str {
        &self.current_text
    }

    /// The duration label.
    #[must_use]
    pub fn remaining_text(&self) -> &str {
        &self.remaining_text
    }

    /// The opacity of the indeterminate (live) bar at `now`, `None` when the normal bar shows.
    #[must_use]
    pub fn indeterminate_opacity(&self, now: f64) -> Option<f64> {
        if !self.indeterminate_shown {
            return None;
        }
        Some(self.pulse_start.map_or(0.55, |start| {
            let phase = ((now - start) / 1000.0).rem_euclid(2.0);
            let t = if phase <= 1.0 { phase } else { 2.0 - phase };
            0.3 + 0.5 * t
        }))
    }

    /// Whether the bar or a label is still moving at `now`: an animation or the spring runs, a label counts, the
    /// live bar pulses, or a press is held.
    #[must_use]
    pub fn animating(&self, now: f64) -> bool {
        self.anim.is_some_and(|a| !a.done(now))
            || self.spring.is_some()
            || self.text_anim.is_some()
            || self.pulse_start.is_some()
            || self.is_pressed()
    }

    /// Whether a seek drag (past the drag threshold) is in progress.
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Whether a press on the bar is held (click seek pending or drag).
    #[must_use]
    pub const fn is_pressed(&self) -> bool {
        self.dragging || self.click_pending
    }

    fn duration(&self) -> f64 {
        self.last_frame
            .filter(|f| !f.indeterminate)
            .map_or(0.0, |f| f.duration)
    }

    fn position_for_ratio(&self, ratio: f64) -> f64 {
        ratio.clamp(0.0, 1.0) * self.duration()
    }

    fn set_current(&mut self, seconds: f64) {
        self.current_text = format_time(seconds);
    }

    // --- media updates ------------------------------------------------------------------------------

    /// A media update arrived (C# `UpdateProgressTracking`); `visible` tells whether the page is shown.
    #[allow(
        clippy::too_many_lines,
        reason = "Mirrors one C# handler of MediaPlaybackView's progress state machine; its steps share one flow"
    )]
    pub fn on_media(&mut self, media: &Media<'_>, visible: bool, now: f64) {
        self.rate = if media.rate > 0.0 { media.rate } else { 1.0 };
        self.browser_source = media.browser_source;
        self.browser_platform = media.browser_platform;
        self.has_track = !media.track.trim().is_empty();
        if !self.has_track {
            self.no_track(visible, now);
            return;
        }
        if self.dragging && media.has_timeline() {
            return;
        }
        let signature = format!("{}|{}|{}", media.source_app, media.track, media.artist);
        let mut changed = signature != self.signature;
        let switched = session_changed(
            (&self.session_app, &self.session_key),
            (media.source_app, media.session_key),
        );
        let first = self.signature.is_empty();
        if changed && !first && !switched && media.playing && media.position > 0.0 {
            let prefix = format!("{}|{}|", media.source_app, media.track);
            if self.signature.starts_with(&prefix) {
                self.signature.clone_from(&signature);
                changed = false;
            }
        }
        if changed {
            self.track_changed(media, signature, (first, visible), now);
        } else if switched {
            self.allow_backward_until = now + 3000.0;
        }
        media.source_app.clone_into(&mut self.session_app);
        media.session_key.clone_into(&mut self.session_key);
        if media.indeterminate {
            self.catch_up = false;
            self.cancel_rewind();
            self.stop_spring();
            self.anim = None;
            self.dragging = false;
            self.click_pending = false;
        }
    }

    /// C# `HandleTrackChangeProgressReset`.
    #[allow(
        clippy::too_many_arguments,
        reason = "Mirrors one C# handler of MediaPlaybackView's progress state machine; its steps share one flow"
    )]
    #[allow(
        clippy::too_many_lines,
        reason = "Mirrors one C# handler of MediaPlaybackView's progress state machine; its steps share one flow"
    )]
    fn track_changed(
        &mut self,
        media: &Media<'_>,
        signature: String,
        (first, visible): (bool, bool),
        now: f64,
    ) {
        self.signature = signature;
        let from = self.ratio(now);
        self.catch_up = false;
        self.text_anim = None;
        self.rewinding = false;
        self.anim = None;
        self.velocity = 0.0;
        self.settle_frames = 0;
        self.seek_spring = false;
        self.last_second = -1;
        self.stop_spring();
        self.display = from;
        self.target = 0.0;
        self.spring_target = 0.0;
        self.last_rendered = 0.0;
        self.remaining_text = format_duration(media.duration);
        if first {
            if media.playing && media.position > 0.0 && media.has_timeline() {
                let ratio = (media.position / media.duration).clamp(0.0, 1.0);
                self.display = ratio;
                self.target = ratio;
                self.spring_target = ratio;
                self.last_rendered = ratio;
                self.local = ratio;
                self.set_current(media.position);
            } else {
                self.display = 0.0;
                self.local = 0.0;
                "0:00".clone_into(&mut self.current_text);
            }
        } else if visible && media.has_timeline() {
            self.rewind_to_zero(from, media.duration, now);
        } else {
            self.display = 0.0;
            self.local = 0.0;
            "0:00".clone_into(&mut self.current_text);
        }
        self.suppress_external_until = now + 2000.0;
    }

    /// C# `HandleNoTrackProgress`.
    fn no_track(&mut self, visible: bool, now: f64) {
        self.session_app.clear();
        self.session_key.clear();
        self.indeterminate_shown = false;
        self.pulse_start = None;
        let mut from = self.ratio(now);
        if from <= 0.005 {
            from = self.display.clamp(0.0, 1.0);
        }
        if from > 0.005 && visible {
            if !self.rewinding {
                self.catch_up = false;
                self.text_anim = None;
                self.velocity = 0.0;
                self.settle_frames = 0;
                self.seek_spring = false;
                self.last_second = -1;
                self.stop_spring();
                self.display = from;
                self.target = 0.0;
                self.spring_target = 0.0;
                self.last_rendered = 0.0;
                "0:00".clone_into(&mut self.remaining_text);
                self.signature.clear();
                self.rewind_to_zero(from, 0.0, now);
            }
        } else if !self.rewinding {
            self.signature.clear();
            self.reset();
        }
    }

    /// C# `ResetProgressUI`.
    fn reset(&mut self) {
        self.rewinding = false;
        self.anim = None;
        self.local = 0.0;
        self.display = 0.0;
        self.target = 0.0;
        self.spring_target = 0.0;
        self.velocity = 0.0;
        self.settle_frames = 0;
        self.seek_spring = false;
        self.block_backward_until = NEVER;
        self.last_second = -1;
        "0:00".clone_into(&mut self.current_text);
        "0:00".clone_into(&mut self.remaining_text);
        self.indeterminate_shown = false;
        self.pulse_start = None;
    }

    /// C# `CancelRewindForNavigation`.
    fn cancel_rewind(&mut self) {
        if !self.rewinding {
            return;
        }
        self.rewinding = false;
        self.text_anim = None;
        self.anim = None;
        self.local = 0.0;
        self.display = 0.0;
    }

    // --- animations ---------------------------------------------------------------------------------

    /// C# `AnimateTrackChangeRewindToZero`.
    fn rewind_to_zero(&mut self, from: f64, new_duration: f64, now: f64) {
        let from = from.clamp(0.0, 1.0);
        self.seek_spring = false;
        self.settle_frames = 0;
        self.velocity = 0.0;
        self.stop_spring();
        self.rewinding = true;
        let duration = (280.0 + from * 180.0).clamp(300.0, 450.0);
        self.indeterminate_shown = false;
        self.pulse_start = None;
        self.target = 0.0;
        self.spring_target = 0.0;
        self.display = 0.0;
        self.local = from;
        self.anim = Some(BarAnim {
            from,
            to: 0.0,
            start: now,
            duration,
            completion: Completion::Rewind { new_duration },
        });
        let mut from_seconds = parse_time(&self.current_text);
        if from_seconds <= 0.0 && from > 0.0 && new_duration > 0.0 {
            from_seconds = new_duration * from;
        }
        self.text_anim = if from_seconds > 0.0 {
            Some(TextAnim::Rewind {
                start: now,
                duration,
                from_seconds,
            })
        } else {
            "0:00".clone_into(&mut self.current_text);
            None
        };
    }

    /// C# `AnimateExternalSeekTo`.
    fn external_seek(&mut self, target: f64, now: f64) {
        let target = target.clamp(0.0, 1.0);
        let from = self.display.clamp(0.0, 1.0);
        let delta = (from - target).abs();
        self.text_anim = None;
        if delta <= 0.005 {
            self.anim = None;
            self.settle_to(target);
            self.seek_spring = false;
            self.set_current(self.position_for_ratio(target));
            self.last_rendered = target;
            return;
        }
        self.seek_spring = false;
        self.settle_frames = 0;
        self.velocity = 0.0;
        self.stop_spring();
        self.rewinding = true;
        let duration = (220.0 + delta * 320.0).clamp(240.0, 420.0);
        self.target = target;
        self.spring_target = target;
        self.local = from;
        self.anim = Some(BarAnim {
            from,
            to: target,
            start: now,
            duration,
            completion: Completion::ExternalSeek { target },
        });
        self.text_anim = Some(TextAnim::Seek {
            start: now,
            duration,
            from,
            to: target,
        });
    }

    fn settle_to(&mut self, ratio: f64) {
        self.local = ratio;
        self.display = ratio;
        self.target = ratio;
        self.spring_target = ratio;
        self.velocity = 0.0;
        self.settle_frames = 0;
    }

    /// The page appeared (C# `StartProgressCatchUpAnimation`): eases the bar from where it was to now.
    #[allow(
        clippy::too_many_lines,
        reason = "Mirrors one C# handler of MediaPlaybackView's progress state machine; its steps share one flow"
    )]
    pub fn catch_up(&mut self, frame: Option<Frame>, now: f64) {
        let Some(frame) = frame.filter(|f| !f.indeterminate && f.duration > 0.0) else {
            return;
        };
        self.last_frame = Some(frame);
        let target = (frame.position / frame.duration).clamp(0.0, 1.0);
        if self.rewinding {
            self.rewinding = false;
            self.text_anim = None;
            if let Some(anim) = self.anim.take() {
                self.local = anim.from;
            }
        }
        if self.seek_spring && self.spring.is_some() {
            return;
        }
        let from = self.display.clamp(0.0, 1.0);
        if (from - target).abs() < 0.005 {
            self.catch_up = false;
            self.anim = None;
            self.settle_to(target);
            self.last_rendered = target;
            self.set_current(frame.position);
            self.remaining_text = format_duration(frame.duration);
            return;
        }
        self.catch_up = true;
        self.target = target;
        self.spring_target = target;
        self.velocity = 0.0;
        self.local = from;
        let duration = (400.0 + (target - from).abs() * 300.0).clamp(400.0, 650.0);
        self.anim = Some(BarAnim {
            from,
            to: target,
            start: now,
            duration,
            completion: Completion::CatchUp { target },
        });
        self.set_current(frame.position);
        self.remaining_text = format_duration(frame.duration);
    }

    /// The page was hidden: springs, rewinds and drags stop (C# `IsVisibleChanged`).
    pub fn on_hidden(&mut self) {
        self.stop_spring();
        self.catch_up = false;
        self.cancel_rewind();
        self.text_anim = None;
        self.dragging = false;
        self.click_pending = false;
        self.pulse_start = None;
    }

    // --- spring -------------------------------------------------------------------------------------

    fn start_spring(&mut self, now: f64) {
        self.spring = Some(SpringRun {
            state: SpringState {
                display: self.display,
                target: self.target,
                spring_target: self.spring_target,
                velocity: self.velocity,
                settle_frames: self.settle_frames,
            },
            start: now,
            last: now,
        });
    }

    /// C# `StopSpringRenderLoop`.
    fn stop_spring(&mut self) {
        if let Some(run) = self.spring.take() {
            self.display = run.state.display;
        }
        self.velocity = 0.0;
        self.settle_frames = 0;
        self.seek_spring = false;
    }

    /// C# `ProgressSpringRenderer.OnRendering`.
    fn step_spring(&mut self, now: f64) {
        let Some(mut run) = self.spring else {
            return;
        };
        if self.dragging {
            run.state.display = run.state.target;
            self.spring = Some(run);
            self.stop_spring_quietly();
            return;
        }
        let dt = ((now - run.last) / 1000.0).clamp(0.0, 0.1);
        run.last = now;
        let settled = (self.step)(&mut run.state, dt, self.rate, now - run.start);
        self.display = run.state.display;
        self.local = run.state.display;
        self.spring = (!settled).then_some(run);
    }

    /// `ProgressSpringRenderer.Stop` without copying its ratio back (the renderer's own early stop).
    fn stop_spring_quietly(&mut self) {
        self.spring = None;
    }

    fn animate_seek_to(&mut self, target: f64, now: f64) {
        self.target = target.clamp(0.0, 1.0);
        if !self.seek_spring {
            self.spring_target = self.display;
            self.velocity = 0.0;
        }
        self.settle_frames = 0;
        self.seek_spring = true;
        self.protect_target_until = now + 1500.0;
        self.start_spring(now);
    }

    // --- per-frame render ---------------------------------------------------------------------------

    /// Advances animations and follows the engine's `frame` (C# `RenderProgressBar` plus the spring and
    /// animation clocks).
    pub fn render(&mut self, frame: Option<Frame>, now: f64) {
        if frame.is_some() {
            self.last_frame = frame;
        }
        self.step_spring(now);
        self.complete_animation(now);
        self.advance_text(now);
        let Some(frame) = frame else {
            return;
        };
        if self.dragging || self.rewinding {
            return;
        }
        if !self.has_track {
            self.no_track_bar();
            return;
        }
        if frame.indeterminate || self.indeterminate_shown {
            self.timeline_mode(frame.indeterminate, frame.phase == Phase::Playing, now);
        }
        if frame.indeterminate || frame.duration <= 0.0 {
            self.zero_timeline(frame.indeterminate);
            return;
        }
        self.follow(frame, now);
    }

    fn follow(&mut self, frame: Frame, now: f64) {
        let engine = (frame.position / frame.duration).clamp(0.0, 1.0);
        if self.catch_up && self.advance_catch_up(frame, engine, now) {
            return;
        }
        self.last_rendered = engine;
        if frame.duration_just_changed {
            self.seek_spring = false;
            self.settle_frames = 0;
            self.velocity = 0.0;
            self.stop_spring();
            self.display = engine;
            self.target = engine;
            self.spring_target = engine;
            self.local = engine;
        } else if self.seek_spring && self.advance_seek_spring(frame, engine, now) {
            return;
        }
        if self.click_pending {
            self.set_current(self.drag_position);
            return;
        }
        if !self.seek_spring && self.apply_direct(frame, engine, now) {
            return;
        }
        self.show_second(frame.position, frame.duration);
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "Track positions in whole seconds fit in i64"
    )]
    fn show_second(&mut self, position: f64, duration: f64) {
        let second = position.floor() as i64;
        if second != self.last_second {
            self.last_second = second;
            self.set_current(position);
            self.remaining_text = format_duration(duration);
        }
    }

    fn no_track_bar(&mut self) {
        "0:00".clone_into(&mut self.current_text);
        "0:00".clone_into(&mut self.remaining_text);
        self.anim = None;
        self.settle_to(0.0);
        self.seek_spring = false;
        self.stop_spring();
        self.last_second = -1;
    }

    /// C# `PresentTimelineMode`.
    #[allow(
        clippy::fn_params_excessive_bools,
        reason = "Mirrors the C# `PresentTimelineMode` parameters"
    )]
    fn timeline_mode(&mut self, indeterminate: bool, playing: bool, now: f64) {
        self.indeterminate_shown = indeterminate;
        if indeterminate && playing {
            self.pulse_start.get_or_insert(now);
        } else {
            self.pulse_start = None;
        }
    }

    /// C# `ResetZeroTimelineBar`.
    fn zero_timeline(&mut self, indeterminate: bool) {
        if indeterminate {
            self.current_text.clear();
            "LIVE".clone_into(&mut self.remaining_text);
        } else {
            "0:00".clone_into(&mut self.current_text);
            "0:00".clone_into(&mut self.remaining_text);
        }
        self.stop_spring();
        self.anim = None;
        self.settle_to(0.0);
        self.seek_spring = false;
        self.last_second = -1;
    }

    /// C# `TryAdvanceCatchUpFrame`.
    fn advance_catch_up(&mut self, frame: Frame, engine: f64, now: f64) -> bool {
        if (engine - self.last_rendered).abs() <= 0.01 {
            self.last_rendered = engine;
            return true;
        }
        self.catch_up = false;
        self.target = engine;
        self.spring_target = self.display;
        self.velocity = 0.0;
        self.settle_frames = 0;
        self.seek_spring = true;
        self.protect_target_until = now + 1500.0;
        self.start_spring(now);
        self.set_current(frame.position);
        self.last_rendered = engine;
        false
    }

    /// C# `TryAdvanceSeekSpringFrame`.
    fn advance_seek_spring(&mut self, frame: Frame, engine: f64, now: f64) -> bool {
        if self.spring.is_none() {
            self.seek_spring = false;
            self.velocity = 0.0;
            self.settle_frames = 0;
            if self.click_pending {
                self.display = self.target;
                self.local = self.target;
                self.set_current(self.drag_position);
                return true;
            }
            self.display = engine;
            self.local = engine;
            self.suppress_external_until = now + 1500.0;
            return false;
        }
        if !self.click_pending && now >= self.protect_target_until {
            self.target = engine;
        }
        if self.click_pending {
            self.set_current(self.drag_position);
        } else if frame.duration > 0.0 {
            self.show_second(self.display * frame.duration, frame.duration);
        }
        true
    }

    /// C# `TryApplyDirectProgressFrame`.
    fn apply_direct(&mut self, frame: Frame, raw: f64, now: f64) -> bool {
        let realtime = matches!(frame.phase, Phase::Playing | Phase::Seeking);
        let diff_seconds = (raw - self.display).abs() * frame.duration;
        if !self.catch_up
            && self.display > 0.005
            && now >= self.suppress_external_until
            && self.external_or_anomaly(raw, diff_seconds, realtime, now)
        {
            return true;
        }
        if diff_seconds >= SOURCE_SMOOTH_SECONDS {
            self.display = raw;
            self.target = raw;
            self.spring_target = raw;
            self.velocity = 0.0;
        } else {
            self.target = self.clamped_target(frame, raw, realtime, now);
            self.display = self.target;
        }
        self.display = self.display.clamp(0.0, 1.0);
        self.local = self.display;
        false
    }

    /// C# `TryHandleExternalSeekOrAnomaly`.
    #[allow(
        clippy::too_many_arguments,
        reason = "Mirrors one C# handler of MediaPlaybackView's progress state machine; its steps share one flow"
    )]
    fn external_or_anomaly(
        &mut self,
        raw: f64,
        diff_seconds: f64,
        playing: bool,
        now: f64,
    ) -> bool {
        let forward = raw > self.display && diff_seconds >= 1.2;
        let backward = raw < self.display && diff_seconds >= 0.6;
        let track_skip = self.display > 0.92 && raw < 0.05;
        let false_zero = raw < 0.001 && self.display > 0.05 && playing;
        let suspicious = backward && playing && diff_seconds > 30.0 && self.display > 0.10;
        if playing && (forward || backward) && !track_skip && !false_zero && !suspicious {
            self.external_seek(raw, now);
            self.suppress_external_until = now + 800.0;
            return true;
        }
        false_zero || suspicious
    }

    /// C# `ResolveClampedTargetRatio`.
    #[allow(
        clippy::too_many_arguments,
        reason = "Mirrors one C# handler of MediaPlaybackView's progress state machine; its steps share one flow"
    )]
    fn clamped_target(&self, frame: Frame, target: f64, realtime: bool, now: f64) -> f64 {
        if target >= self.display {
            return target;
        }
        let threshold = if self.browser_source { 1.5 } else { 0.5 };
        let user_seek = frame.phase == Phase::Seeking || now < self.allow_backward_until;
        let back_seconds = (self.display - target) * frame.duration;
        if user_seek {
            return target;
        }
        if now < self.block_backward_until {
            return self.display;
        }
        if realtime {
            let allowed = if self.browser_platform { 0.5 } else { 0.08 };
            return if back_seconds > allowed {
                self.display
            } else {
                target
            };
        }
        if back_seconds > threshold {
            return target.max(self.display - 0.22 / frame.duration);
        }
        target
    }

    /// Runs the `Completed` handler of a finished bar animation.
    #[allow(
        clippy::too_many_lines,
        reason = "Mirrors one C# handler of MediaPlaybackView's progress state machine; its steps share one flow"
    )]
    fn complete_animation(&mut self, now: f64) {
        let Some(anim) = self.anim.filter(|a| a.done(now)) else {
            return;
        };
        self.anim = None;
        if !self.catch_up && !self.rewinding {
            return;
        }
        match anim.completion {
            Completion::Rewind { new_duration } => {
                self.settle_to(0.0);
                self.last_rendered = 0.0;
                self.last_second = 0;
                self.seek_spring = false;
                self.click_pending = false;
                self.stop_spring();
                "0:00".clone_into(&mut self.current_text);
                self.remaining_text = if new_duration > 0.0 {
                    format_duration(new_duration)
                } else {
                    "0:00".to_owned()
                };
                self.text_anim = None;
                self.rewinding = false;
            }
            Completion::ExternalSeek { target } => {
                self.settle_to(target);
                self.last_rendered = target;
                let settled = self.position_for_ratio(target);
                self.last_second = whole_seconds(settled);
                self.set_current(settled);
                self.text_anim = None;
                self.rewinding = false;
                self.block_backward_until = now + 3500.0;
            }
            Completion::CatchUp { target } => {
                self.catch_up = false;
                self.local = target;
                self.display = target;
                self.last_rendered = target;
            }
        }
    }

    /// C# `StartRewindTextTimer`: the label counts with `1 - 2^(-6t)`.
    fn advance_text(&mut self, now: f64) {
        let Some(anim) = self.text_anim else {
            return;
        };
        let (start, duration) = match anim {
            TextAnim::Rewind {
                start, duration, ..
            }
            | TextAnim::Seek {
                start, duration, ..
            } => (start, duration),
        };
        let t = (now - start) / duration;
        if t >= 1.0 {
            self.text_anim = None;
            match anim {
                TextAnim::Rewind { .. } => "0:00".clone_into(&mut self.current_text),
                TextAnim::Seek { to, .. } => self.set_current(self.position_for_ratio(to)),
            }
            return;
        }
        let eased = 1.0 - 2.0_f64.powf(-6.0 * t);
        match anim {
            TextAnim::Rewind { from_seconds, .. } => {
                self.set_current((from_seconds * (1.0 - eased)).max(0.0));
            }
            TextAnim::Seek { from, to, .. } => {
                self.set_current(self.position_for_ratio(from + (to - from) * eased));
            }
        }
    }

    // --- pointer ------------------------------------------------------------------------------------

    /// A press on a seekable bar at `x` (DIPs in the bar's own space) and `ratio` along it.
    pub fn press(&mut self, x: f64, ratio: f64, now: f64) {
        self.catch_up = false;
        self.click_pending = true;
        self.mouse_down_x = x;
        let duration = self.duration();
        if duration <= 0.0 {
            return;
        }
        let ratio = ratio.clamp(0.0, 1.0);
        self.drag_position = duration * ratio;
        self.target = ratio;
        if !self.seek_spring {
            self.spring_target = self.display;
            self.velocity = 0.0;
        }
        self.settle_frames = 0;
        self.seek_spring = true;
        self.protect_target_until = now + 1500.0;
        self.start_spring(now);
        self.set_current(self.drag_position);
    }

    /// The pointer moved with the button held; returns whether a drag started (C# `BufferingChanged(true)`).
    pub fn drag(&mut self, x: f64, ratio: f64) -> bool {
        if !self.click_pending && !self.dragging {
            return false;
        }
        let mut started = false;
        if self.click_pending && !self.dragging {
            let threshold = if self.seek_spring {
                SPRING_DRAG_THRESHOLD
            } else {
                DRAG_THRESHOLD
            };
            if (x - self.mouse_down_x).abs() < threshold {
                return false;
            }
            self.click_pending = false;
            self.dragging = true;
            self.seek_spring = false;
            self.velocity = 0.0;
            self.settle_frames = 0;
            self.stop_spring();
            self.catch_up = false;
            started = true;
        }
        let duration = self.duration();
        if duration > 0.0 {
            let ratio = ratio.clamp(0.0, 1.0);
            self.anim = None;
            self.settle_to(ratio);
            self.drag_position = duration * ratio;
            self.set_current(self.drag_position);
        }
        started
    }

    /// The button was released; returns the position to seek to in seconds, if a seek is due.
    pub fn release(&mut self, now: f64) -> Option<f64> {
        let due = self.dragging || self.click_pending;
        self.dragging = false;
        self.click_pending = false;
        due.then(|| self.seek_to(self.drag_position, now)).flatten()
    }

    /// The press was lost (capture taken away) without a seek.
    pub fn cancel_press(&mut self) {
        self.dragging = false;
        self.click_pending = false;
    }

    /// C# `SeekToPosition`: the clamped seek target, and the spring heading there.
    fn seek_to(&mut self, position: f64, now: f64) -> Option<f64> {
        let duration = self.duration();
        if duration <= 0.0 {
            return None;
        }
        let position = clamp_seek_target(position, duration);
        self.allow_backward_until = now + 3000.0;
        self.block_backward_until = now + 3500.0;
        self.suppress_external_until = now + 3000.0;
        self.animate_seek_to(position / duration, now);
        self.set_current(position);
        self.last_second = whole_seconds(position);
        Some(position)
    }

    /// Previous was pressed (C# `PrepareForPreviousTrackRequest`): a press more than 3 s into the track
    /// rewinds the bar to zero, a second press within 3 s skips.
    pub fn prepare_previous(&mut self, frame: Option<Frame>, now: f64) {
        let consecutive = now - self.last_prev_rewind < 3000.0;
        let (position, duration) = frame.map_or((0.0, 0.0), |f| (f.position, f.duration));
        self.allow_backward_until = now + 5000.0;
        self.suppress_external_until = now + 5000.0;
        if !consecutive && duration > 0.0 && position > 3.0 {
            self.last_prev_rewind = now;
            self.block_backward_until = now + 5000.0;
            self.animate_seek_to(0.0, now);
            "0:00".clone_into(&mut self.current_text);
            self.last_second = 0;
        } else {
            self.last_prev_rewind = NEVER;
        }
    }

    /// Next was pressed (C# `OptimisticPrepareForNextTrack`).
    pub fn prepare_next(&mut self, now: f64) {
        self.last_prev_rewind = NEVER;
        self.suppress_external_until = now + 3000.0;
    }
}

/// C# `MediaProgressHelpers.HasLogicalSessionChanged`.
fn session_changed(last: (&str, &str), current: (&str, &str)) -> bool {
    let ((last_app, last_key), (app, key)) = (last, current);
    if last_app.is_empty() && last_key.is_empty() {
        return false;
    }
    if !last_key.is_empty() && !key.is_empty() {
        return !last_key.eq_ignore_ascii_case(key);
    }
    !last_app.eq_ignore_ascii_case(app)
}

/// C# `ClampSeekTarget`: keeps a seek 1.5 s before the end so the player does not skip the track.
#[must_use]
pub fn clamp_seek_target(target: f64, duration: f64) -> f64 {
    if duration <= 0.0 {
        return target.max(0.0);
    }
    target.clamp(0.0, (duration - END_SEEK_MARGIN).max(0.0))
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "Track positions in whole seconds fit in i64"
)]
fn whole_seconds(seconds: f64) -> i64 {
    seconds.floor() as i64
}

/// `m:ss`, or `h:mm:ss` from an hour (core `progress_format_time`).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The clamped second count is non-negative and far below u64::MAX"
)]
pub fn format_time(seconds: f64) -> String {
    let total = seconds.clamp(0.0, 99_999.0 * 3600.0).floor() as u64;
    let (hours, minutes, secs) = (total / 3600, (total % 3600) / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

/// The duration label: the time, or `--:--` when unknown.
#[must_use]
pub fn format_duration(seconds: f64) -> String {
    if seconds > 0.0 {
        format_time(seconds)
    } else {
        "--:--".to_owned()
    }
}

/// C# `ParseCurrentTime`: seconds of an `m:ss` or `h:mm:ss` label, `0` otherwise.
#[must_use]
pub fn parse_time(text: &str) -> f64 {
    let parts: Vec<&str> = text.trim().split(':').collect();
    match parts.as_slice() {
        [m, s] => match (m.parse::<i64>(), s.parse::<f64>()) {
            (Ok(m), Ok(s)) => to_f64(m) * 60.0 + s,
            _ => 0.0,
        },
        [h, m, s] => match (h.parse::<i64>(), m.parse::<i64>(), s.parse::<f64>()) {
            (Ok(h), Ok(m), Ok(s)) => to_f64(h) * 3600.0 + to_f64(m) * 60.0 + s,
            _ => 0.0,
        },
        _ => 0.0,
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Clock components are small integers"
)]
const fn to_f64(value: i64) -> f64 {
    value as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A spring that moves halfway to its target each step and settles when close.
    fn half_step(state: &mut SpringState, _dt: f64, _rate: f64, _elapsed: f64) -> bool {
        state.display += (state.target - state.display) * 0.5;
        (state.target - state.display).abs() < 1e-3
    }

    fn media(track: &str, playing: bool, position: f64) -> Media<'_> {
        Media {
            source_app: "Spotify.exe",
            session_key: "Spotify.exe|0x1",
            track,
            artist: "Band",
            playing,
            position,
            duration: 200.0,
            indeterminate: false,
            browser_source: false,
            browser_platform: false,
            rate: 1.0,
        }
    }

    fn frame(position: f64, phase: Phase) -> Frame {
        Frame {
            position,
            duration: 200.0,
            phase,
            indeterminate: false,
            duration_just_changed: false,
        }
    }

    #[test]
    fn first_track_starts_at_its_position() {
        let mut m = Model::new(half_step);
        m.on_media(&media("Song", true, 50.0), true, 0.0);
        assert!((m.ratio(0.0) - 0.25).abs() < 1e-9);
        assert_eq!(m.current_text(), "0:50");
        assert_eq!(m.remaining_text(), "3:20");
    }

    #[test]
    fn playback_follows_the_engine() {
        let mut m = Model::new(half_step);
        m.on_media(&media("Song", true, 50.0), true, 0.0);
        m.render(Some(frame(50.5, Phase::Playing)), 3000.0);
        assert!((m.ratio(3000.0) - 50.5 / 200.0).abs() < 1e-9);
        assert_eq!(m.current_text(), "0:50");
        m.render(Some(frame(51.2, Phase::Playing)), 3100.0);
        assert_eq!(m.current_text(), "0:51");
    }

    #[test]
    fn small_backward_jitter_is_held_while_playing() {
        let mut m = Model::new(half_step);
        m.on_media(&media("Song", true, 50.0), true, 0.0);
        m.render(Some(frame(50.0, Phase::Playing)), 3000.0);
        m.render(Some(frame(49.8, Phase::Playing)), 3100.0);
        assert!((m.ratio(3100.0) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn track_change_rewinds_to_zero_with_an_animation() {
        let mut m = Model::new(half_step);
        m.on_media(&media("Song", true, 100.0), true, 0.0);
        m.on_media(&media("Next", true, 0.5), true, 5000.0);
        let mid = m.ratio(5100.0);
        assert!(mid > 0.0 && mid < 0.5);
        m.render(Some(frame(0.5, Phase::Playing)), 6000.0);
        assert!(m.ratio(6000.0) < 0.01);
        assert_eq!(m.remaining_text(), "3:20");
    }

    #[test]
    fn artist_correction_keeps_the_bar() {
        let mut m = Model::new(half_step);
        let mut first = media("Song", true, 100.0);
        first.artist = "";
        m.on_media(&first, true, 0.0);
        m.on_media(&media("Song", true, 100.0), true, 1000.0);
        assert!((m.ratio(1100.0) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn click_seek_springs_and_returns_the_clamped_target() {
        let mut m = Model::new(half_step);
        m.on_media(&media("Song", false, 20.0), true, 0.0);
        m.render(Some(frame(20.0, Phase::Other)), 3000.0);
        m.press(150.0, 0.5, 3000.0);
        assert_eq!(m.current_text(), "1:40");
        assert_eq!(m.release(3050.0), Some(100.0));
        for i in 1..20 {
            m.render(
                Some(frame(100.0, Phase::Seeking)),
                3050.0 + f64::from(i) * 33.0,
            );
        }
        assert!((m.ratio(4000.0) - 0.5).abs() < 0.01);
    }

    #[test]
    fn drag_needs_the_threshold_and_seeks_near_the_end_safely() {
        let mut m = Model::new(half_step);
        m.on_media(&media("Song", false, 20.0), true, 0.0);
        m.render(Some(frame(20.0, Phase::Other)), 3000.0);
        m.press(10.0, 0.05, 3000.0);
        assert!(!m.drag(20.0, 0.1));
        assert!(m.drag(40.0, 1.0));
        assert!(m.is_dragging());
        assert_eq!(m.release(3100.0), Some(198.5));
    }

    #[test]
    fn external_forward_jump_animates() {
        let mut m = Model::new(half_step);
        m.on_media(&media("Song", true, 50.0), true, 0.0);
        m.render(Some(frame(50.0, Phase::Playing)), 3000.0);
        m.render(Some(frame(100.0, Phase::Playing)), 3100.0);
        let mid = m.ratio(3200.0);
        assert!(mid > 0.25 && mid < 0.5);
        m.render(Some(frame(100.5, Phase::Playing)), 3600.0);
        assert!((m.ratio(3600.0) - 0.5).abs() < 0.01);
    }

    #[test]
    fn previous_within_three_seconds_skips() {
        let mut m = Model::new(half_step);
        m.on_media(&media("Song", true, 50.0), true, 0.0);
        m.prepare_previous(Some(frame(50.0, Phase::Playing)), 1000.0);
        assert_eq!(m.current_text(), "0:00");
        m.prepare_previous(Some(frame(1.0, Phase::Playing)), 2000.0);
        m.prepare_previous(Some(frame(10.0, Phase::Playing)), 2500.0);
        assert!(m.spring.is_some());
    }

    #[test]
    fn live_timeline_shows_live() {
        let mut m = Model::new(half_step);
        m.on_media(&media("Radio", true, 0.0), true, 0.0);
        let live = Frame {
            indeterminate: true,
            duration: 0.0,
            ..frame(0.0, Phase::Playing)
        };
        m.render(Some(live), 100.0);
        assert_eq!(m.remaining_text(), "LIVE");
        assert_eq!(m.current_text(), "");
        let pulse = m.indeterminate_opacity(600.0).unwrap_or(0.0);
        assert!((pulse - 0.55).abs() < 1e-9);
    }

    #[test]
    fn time_helpers() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(61.9), "1:01");
        assert_eq!(format_time(3725.0), "1:02:05");
        assert_eq!(format_duration(0.0), "--:--");
        assert!((parse_time("1:02:05") - 3725.0).abs() < 1e-9);
        assert!((parse_time("3:20") - 200.0).abs() < 1e-9);
        assert!(parse_time("LIVE").abs() < 1e-9);
        assert!((clamp_seek_target(250.0, 200.0) - 198.5).abs() < 1e-9);
    }
}
