//! Pure rules of the music visualizer and its compact notch content (C# `Controls/MusicVisualizer.cs` and the
//! compact-mode logic of `Windows/MainWindow.Media.cs`). This file imports nothing from the crate so the rules
//! are unit-tested natively.

/// Seconds the play/pause morph stays on after the play state changes (`PlaybackFeedbackSeconds`).
pub const PLAYBACK_FEEDBACK_SECONDS: f64 = 1.5;
/// Longest step the frame clock reports, in seconds (`AnimationFrameClock` clamps to 50 ms).
pub const MAX_FRAME_SECONDS: f64 = 0.05;
/// Audio older than this no longer counts as fresh (`FreshAudioTimeoutMs`).
pub const FRESH_AUDIO_TIMEOUT_MS: u64 = 800;
/// A capture whose last sample is this old is restarted (`StallTimeoutMs`).
pub const STALL_TIMEOUT_MS: u64 = 8000;
/// Smallest gap between capture retries while a lease is held (`CaptureRetryIntervalMs`).
pub const CAPTURE_RETRY_INTERVAL_MS: f64 = 2500.0;
/// The compact content stays up this long after the media stops (`MusicCompactExitDebounceDelay`).
pub const EXIT_DEBOUNCE_MS: f64 = 1500.0;
/// Lowest animation rate the settings allow (`AnimationConfig.MinFps`).
pub const MIN_FPS: f64 = 30.0;
/// Highest animation rate (`AnimationConfig.MaxFps`).
pub const MAX_FPS: f64 = 550.0;
/// `MAX_FPS` as whole hertz, for capping a detected refresh rate.
const MAX_FPS_HZ: u32 = 550;
/// Compact artwork side in DIPs, measured from Island's pill (44 px at 175%).
pub const THUMB_SIZE: f32 = 25.0;
/// Artwork corner radius in DIPs, fitted to the corner curve of Island's pill (`CompactThumbnailClip` says 6).
pub const THUMB_RADIUS: f32 = 7.0;
/// Visualizer width in DIPs (`MusicViz` is 20×17).
pub const VIZ_WIDTH: f32 = 20.0;
/// Visualizer height in DIPs (`MusicViz` is 17 tall); the compact pill's four bars are laid out in it.
pub const VIZ_HEIGHT: f32 = 17.0;
/// Width of the compact pill's bars in DIPs (measured: 6 px at 175%), and the pitch from one bar to the next.
pub const BAR_WIDTH_DIP: f32 = 3.43;
pub const BAR_PITCH_DIP: f32 = 6.86;

/// What the visualizer shows (C# `VisualizerState`). The discriminant is the state code the DSP takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum VisualizerState {
    /// No track: the bars rest and no audio is captured.
    #[default]
    Idle = 0,
    /// A track plays: the bars follow the captured audio.
    Playing = 1,
    /// A track is paused: the bars fall to rest.
    Paused = 2,
    /// Buffering or a seek drag: the bars run on the standby pulse.
    Seeking = 3,
}

impl VisualizerState {
    /// The state for the visualizer's inputs (C# `UpdateInternalState`): no track is idle, buffering seeks,
    /// otherwise the track plays or is paused.
    #[must_use]
    #[allow(
        clippy::fn_params_excessive_bools,
        reason = "Mirrors the C# MusicVisualizer inputs, which are independent flags"
    )]
    pub const fn from_inputs(has_track: bool, buffering: bool, playing: bool) -> Self {
        if !has_track {
            Self::Idle
        } else if buffering {
            Self::Seeking
        } else if playing {
            Self::Playing
        } else {
            Self::Paused
        }
    }

    /// Whether this state needs audio: playing and seeking do (C# `ShouldCaptureAudio`, given visibility).
    #[must_use]
    pub const fn needs_audio(self) -> bool {
        matches!(self, Self::Playing | Self::Seeking)
    }
}

/// Targets of the check and icon springs for this tick, as `(check, icon)` (C# `UpdatePlaybackFeedback`).
/// The check keeps its shape while it returns to the bars instead of passing through the play/pause
/// silhouette, so it only leaves while the icon is off.
#[must_use]
pub fn feedback_targets(copied: bool, now: f64, feedback_until: f64, check_mix: f64) -> (f64, f64) {
    let icon = if copied || now < feedback_until {
        1.0
    } else {
        0.0
    };
    let check = if copied {
        1.0
    } else if icon > 0.0 {
        0.0
    } else {
        check_mix
    };
    (check, icon)
}

/// Whether the morph is still moving or still wanted after this tick (C# `UpdatePlaybackFeedback` result).
#[must_use]
pub fn feedback_active(icon_target: f64, icon_mix: f64) -> bool {
    icon_target > 0.0 || icon_mix > 0.0
}

/// Whether a loopback sample is fresh enough to drive the bars (C# `TryPollLevels`): the capture published
/// fresh audio, the sample is stamped, and it is no older than [`FRESH_AUDIO_TIMEOUT_MS`].
#[must_use]
pub const fn has_fresh_audio(published_fresh: bool, timestamp_ms: u64, now_ms: u64) -> bool {
    published_fresh
        && timestamp_ms != 0
        && (now_ms < timestamp_ms || now_ms - timestamp_ms <= FRESH_AUDIO_TIMEOUT_MS)
}

/// Whether the capture must restart because of its own activity (C# `AudioCaptureNeedsRestart`, before the
/// device events). `poll` is the loopback's `(is_active, timestamp_ms)`, or `None` when the handle no longer
/// answers. A capture is stalled when its last sample — or its start, before any sample — is at least
/// [`STALL_TIMEOUT_MS`] old.
#[must_use]
pub fn activity_needs_restart(poll: Option<(bool, u64)>, started_ms: u64, now_ms: u64) -> bool {
    let Some((is_active, timestamp_ms)) = poll else {
        return true;
    };
    if !is_active {
        return true;
    }
    let last = if timestamp_ms != 0 {
        timestamp_ms
    } else {
        started_ms
    };
    now_ms > last && now_ms - last >= STALL_TIMEOUT_MS
}

/// A device notification the capture worker reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceEvent {
    /// The loopback stream stopped because the device changed (`audioLoopbackDeviceChanged`).
    LoopbackDeviceChanged,
    /// An endpoint changed (`audioVolumeEndpointsChanged`; flow `0` is render, `1` capture, `2` all).
    VolumeEndpointsChanged {
        /// The endpoint flow the change concerns.
        flow: i32,
    },
    /// Any other notification.
    Other,
}

/// Whether one device notification restarts the capture (C# `AudioCaptureNeedsRestart`). A loopback device
/// change always does; an endpoint change does while the capture follows the default device, for the render
/// or the all flows.
#[must_use]
pub const fn event_restarts_capture(event: DeviceEvent, follows_default_device: bool) -> bool {
    match event {
        DeviceEvent::LoopbackDeviceChanged => true,
        DeviceEvent::VolumeEndpointsChanged { flow } => {
            follows_default_device && (flow == 0 || flow == 2)
        }
        DeviceEvent::Other => false,
    }
}

/// Whether a capture update is requested now (C# `EnsureAudioCaptureStarted`): a new lease or a forced check
/// always is; otherwise the retry interval must have passed since the last request (`None`: none was made).
#[must_use]
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "Mirrors the C# MusicVisualizer inputs, which are independent flags"
)]
pub fn capture_retry_due(new_lease: bool, force: bool, since_last_ms: Option<f64>) -> bool {
    new_lease || force || since_last_ms.is_none_or(|ms| ms >= CAPTURE_RETRY_INTERVAL_MS)
}

/// `AnimationFrameClock`: schedules ticks on the target rate and keeps the rate's phase when the display and
/// the target do not divide evenly. Times are seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FrameClock {
    last: f64,
    next: f64,
    fps: f64,
}

impl FrameClock {
    /// Restarts the schedule at `now`; the first tick comes one interval later.
    pub fn reset(&mut self, now: f64) {
        self.last = now;
        self.next = now;
        self.fps = 0.0;
    }

    /// The seconds since the previous tick when a tick is due at `now`, clamped to [`MAX_FRAME_SECONDS`];
    /// `None` when it is not due yet. A non-finite rate counts as 60.
    pub fn try_advance(&mut self, now: f64, target_fps: f64) -> Option<f64> {
        let fps = if target_fps.is_finite() {
            target_fps.max(1.0)
        } else {
            60.0
        };
        let interval = 1.0 / fps;
        if (fps - self.fps).abs() > 1e-9 {
            self.fps = fps;
            self.next = self.last + interval;
        }
        if now <= self.last || now + 0.0001 < self.next {
            return None;
        }
        let seconds = (now - self.last).clamp(0.0, MAX_FRAME_SECONDS);
        self.last = now;
        self.next += (((now - self.next) / interval).floor() + 1.0).max(1.0) * interval;
        Some(seconds)
    }
}

/// A `Stopwatch`: time accrues only while it runs, and [`RunClock::elapsed`] holds still while stopped.
/// Times are seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RunClock {
    accrued: f64,
    started_at: Option<f64>,
}

impl RunClock {
    /// Starts counting at `now`; a running clock keeps its earlier start.
    pub fn start(&mut self, now: f64) {
        self.started_at.get_or_insert(now);
    }

    /// Stops counting at `now`, keeping what has accrued.
    pub fn stop(&mut self, now: f64) {
        if let Some(started) = self.started_at.take() {
            self.accrued += now - started;
        }
    }

    /// The seconds accrued up to `now`; frozen while stopped.
    #[must_use]
    pub fn elapsed(&self, now: f64) -> f64 {
        self.accrued + self.started_at.map_or(0.0, |started| now - started)
    }
}

/// The animation rate (C# `AnimationConfig.ComputeTargetFps`). With auto-matching, the display's refresh rate
/// when it is plausible (24 to 1000 Hz, capped at 550), else 60. Otherwise the configured rate, clamped to
/// [`MIN_FPS`] and [`MAX_FPS`].
#[must_use]
pub fn target_fps(configured: i32, detected_refresh_hz: Option<u32>, auto: bool) -> f64 {
    if auto {
        match detected_refresh_hz {
            Some(hz) if (24..=1000).contains(&hz) => f64::from(hz.min(MAX_FPS_HZ)),
            _ => 60.0,
        }
    } else {
        f64::from(configured).clamp(MIN_FPS, MAX_FPS)
    }
}

/// One channel of the bar gradient's dark end, `(byte)(channel * 0.55)` (C# `GetBarGradientBrush`).
#[must_use]
pub fn dark_channel(channel: u8) -> u8 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "The product is clamped to 0..=255 before the truncating conversion, as C# `(byte)` does"
    )]
    let value = (f64::from(channel) * 0.55).clamp(0.0, 255.0) as u8;
    value
}

/// An sRGB component as linear light (the scRGB value WPF keeps for a colour).
#[must_use]
pub fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// A linear-light component as sRGB.
#[must_use]
pub fn linear_to_srgb(value: f32) -> f32 {
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// A gradient stop of the playback morph (C# `GetPlaybackMorphBrush`): the bar stop `srgb` (`[r, g, b, a]`
/// bytes) blended toward opaque white by `mix` in linear light, returned as sRGB components for the stop
/// collection. At `mix` 0 it is the bar stop itself.
#[must_use]
pub fn morph_stop(srgb: [u8; 4], mix: f32) -> [f32; 4] {
    let mix = mix.clamp(0.0, 1.0);
    let [red, green, blue, alpha] = srgb.map(|channel| f32::from(channel) / 255.0);
    let lift = |linear: f32| linear + (1.0 - linear) * mix;
    [
        linear_to_srgb(lift(srgb_to_linear(red))),
        linear_to_srgb(lift(srgb_to_linear(green))),
        linear_to_srgb(lift(srgb_to_linear(blue))),
        lift(alpha),
    ]
}

/// Where the compact content sits in the collapsed notch, in DIPs (the `MusicCompactContent` margins and the
/// visualizer's column).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompactPlacement {
    /// Left edge of the artwork, from the notch's left edge.
    pub thumb_left: f32,
    /// Top edge of the artwork, from the notch's top edge.
    pub thumb_top: f32,
    /// Distance from the notch's right edge to the visualizer's left edge.
    pub viz_inset: f32,
    /// Top edge of the visualizer, from the notch's top edge.
    pub viz_top: f32,
}

/// The placement in a collapsed notch `collapsed_height` DIPs tall: the artwork and the four bars are placed as in
/// Island's measured folded pill (9.2 DIPs in from the left, 16 DIPs before the right edge), each centred
/// vertically (the artwork never above the top edge).
#[must_use]
pub fn compact_placement(collapsed_height: f32) -> CompactPlacement {
    CompactPlacement {
        thumb_left: 9.2,
        thumb_top: ((collapsed_height - THUMB_SIZE) / 2.0).max(0.0) + 0.6,
        viz_inset: 40.0,
        viz_top: ((collapsed_height - VIZ_HEIGHT) / 2.0).max(0.0) + 0.7,
    }
}

/// Whether the compact content is wanted (C# `MediaDisplayController.ShouldBeCompactMode`): something is
/// playing or a track is published, and the track has a title.
#[must_use]
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "Mirrors the C# MusicVisualizer inputs, which are independent flags"
)]
pub const fn should_be_compact(is_any_media_playing: bool, has_track: bool) -> bool {
    is_any_media_playing && has_track
}

/// The compact content's exit delay (C# `SchedulePendingMusicCompactExit`). Once the media stops, the content
/// waits [`EXIT_DEBOUNCE_MS`] before it leaves, so brief gaps between sessions do not flicker it. Times are
/// milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ExitDebounce {
    due_ms: Option<f64>,
}

impl ExitDebounce {
    /// Arms the delay from `now_ms`; an armed delay keeps its first deadline.
    pub fn arm(&mut self, now_ms: f64) {
        self.due_ms.get_or_insert(now_ms + EXIT_DEBOUNCE_MS);
    }

    /// Disarms the delay because the media is wanted again.
    pub fn cancel(&mut self) {
        self.due_ms = None;
    }

    /// Whether a delay is armed.
    #[must_use]
    pub const fn is_armed(&self) -> bool {
        self.due_ms.is_some()
    }

    /// Whether the armed delay has run out at `now_ms`. Running it out disarms it.
    pub fn take_due(&mut self, now_ms: f64) -> bool {
        match self.due_ms {
            Some(due) if now_ms >= due => {
                self.due_ms = None;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_follows_track_then_buffering_then_playing() {
        assert_eq!(
            VisualizerState::from_inputs(false, true, true),
            VisualizerState::Idle
        );
        assert_eq!(
            VisualizerState::from_inputs(true, true, false),
            VisualizerState::Seeking
        );
        assert_eq!(
            VisualizerState::from_inputs(true, false, true),
            VisualizerState::Playing
        );
        assert_eq!(
            VisualizerState::from_inputs(true, false, false),
            VisualizerState::Paused
        );
        assert_eq!(VisualizerState::Playing as i32, 1);
        assert_eq!(VisualizerState::Seeking as i32, 3);
        assert!(VisualizerState::Seeking.needs_audio());
        assert!(!VisualizerState::Paused.needs_audio());
    }

    #[test]
    fn feedback_icon_follows_the_window_and_the_check_holds_while_icon_is_on() {
        // Inside the 1.5 s window the icon is on, and an inactive check holds its value.
        assert_eq!(feedback_targets(false, 1.0, 2.5, 0.4), (0.0, 1.0));
        // After the window the icon is off and the check is free to return.
        assert_eq!(feedback_targets(false, 3.0, 2.5, 0.4), (0.4, 0.0));
        // A copied feedback drives both on regardless of the window.
        assert_eq!(feedback_targets(true, 9.0, 0.0, 0.0), (1.0, 1.0));
        assert!(feedback_active(0.0, 0.2));
        assert!(!feedback_active(0.0, 0.0));
    }

    #[test]
    fn fresh_audio_needs_a_stamp_the_flag_and_recency() {
        assert!(!has_fresh_audio(false, 1_000, 1_000));
        assert!(!has_fresh_audio(true, 0, 1_000));
        assert!(has_fresh_audio(true, 1_000, 1_800));
        assert!(!has_fresh_audio(true, 1_000, 1_801));
        // A timestamp ahead of the clock (clock went back) is still fresh.
        assert!(has_fresh_audio(true, 5_000, 4_000));
    }

    #[test]
    fn capture_restarts_when_inactive_or_stalled() {
        assert!(activity_needs_restart(None, 0, 0));
        assert!(activity_needs_restart(Some((false, 10)), 0, 10));
        assert!(!activity_needs_restart(Some((true, 10_000)), 0, 10_000));
        assert!(!activity_needs_restart(Some((true, 1_000)), 0, 8_999));
        assert!(activity_needs_restart(Some((true, 1_000)), 0, 9_000));
        // Before any sample the start time counts as the last activity.
        assert!(activity_needs_restart(Some((true, 0)), 1_000, 9_000));
        assert!(!activity_needs_restart(Some((true, 0)), 1_000, 8_999));
        // A sample stamped after `now` never counts as a stall.
        assert!(!activity_needs_restart(Some((true, 20_000)), 0, 10_000));
    }

    #[test]
    fn device_events_restart_only_when_they_concern_the_capture() {
        assert!(event_restarts_capture(
            DeviceEvent::LoopbackDeviceChanged,
            false
        ));
        assert!(event_restarts_capture(
            DeviceEvent::VolumeEndpointsChanged { flow: 0 },
            true
        ));
        assert!(event_restarts_capture(
            DeviceEvent::VolumeEndpointsChanged { flow: 2 },
            true
        ));
        assert!(!event_restarts_capture(
            DeviceEvent::VolumeEndpointsChanged { flow: 1 },
            true
        ));
        // A pinned device ignores the default endpoint changes.
        assert!(!event_restarts_capture(
            DeviceEvent::VolumeEndpointsChanged { flow: 0 },
            false
        ));
        assert!(!event_restarts_capture(DeviceEvent::Other, true));
    }

    #[test]
    fn capture_requests_are_rate_limited_except_for_new_leases_and_forced_checks() {
        assert!(capture_retry_due(false, false, None));
        assert!(capture_retry_due(true, false, Some(10.0)));
        assert!(capture_retry_due(false, true, Some(10.0)));
        assert!(!capture_retry_due(false, false, Some(2_499.0)));
        assert!(capture_retry_due(false, false, Some(2_500.0)));
    }

    #[test]
    fn frame_clock_ticks_at_the_target_rate_and_clamps_long_gaps() {
        let mut clock = FrameClock::default();
        clock.reset(0.0);
        let frame = 1.0 / 60.0;
        let mut ticks = 0;
        let mut now = 0.0;
        for _ in 0..600 {
            now += frame;
            if let Some(dt) = clock.try_advance(now, 60.0) {
                assert!((dt - frame).abs() < 1e-9);
                ticks += 1;
            }
        }
        // Ten seconds of 60 Hz frames: one tick per frame after the first interval.
        assert!((599..=600).contains(&ticks), "ticks = {ticks}");

        // A 200 ms stall advances by the 50 ms clamp, not by the full gap.
        assert_eq!(clock.try_advance(now + 0.2, 60.0), Some(MAX_FRAME_SECONDS));
    }

    #[test]
    fn frame_clock_skips_early_calls_and_counts_non_finite_rates_as_sixty() {
        let mut clock = FrameClock::default();
        clock.reset(0.0);
        // Not due before the first interval of 30 Hz has passed.
        assert_eq!(clock.try_advance(0.01, 30.0), None);
        assert!(clock.try_advance(0.034, 30.0).is_some());
        let mut other = FrameClock::default();
        other.reset(0.0);
        assert!(other.try_advance(0.02, f64::NAN).is_some());
    }

    #[test]
    fn run_clock_accrues_only_while_running() {
        let mut clock = RunClock::default();
        clock.start(1.0);
        clock.start(5.0);
        assert!((clock.elapsed(3.0) - 2.0).abs() < 1e-12);
        clock.stop(4.0);
        assert!((clock.elapsed(100.0) - 3.0).abs() < 1e-12);
        clock.start(10.0);
        assert!((clock.elapsed(11.0) - 4.0).abs() < 1e-12);
    }

    #[test]
    fn target_fps_follows_the_display_only_when_auto_matching() {
        assert!((target_fps(30, Some(144), true) - 144.0).abs() < 1e-12);
        assert!((target_fps(30, None, true) - 60.0).abs() < 1e-12);
        assert!((target_fps(30, Some(20), true) - 60.0).abs() < 1e-12);
        assert!((target_fps(30, Some(2_000), true) - 60.0).abs() < 1e-12);
        assert!((target_fps(30, Some(1_000), true) - 550.0).abs() < 1e-12);
        assert!((target_fps(10, Some(144), false) - 30.0).abs() < 1e-12);
        assert!((target_fps(9_999, None, false) - 550.0).abs() < 1e-12);
        assert!((target_fps(60, Some(144), false) - 60.0).abs() < 1e-12);
    }

    #[test]
    fn dark_end_truncates_like_the_byte_cast() {
        assert_eq!(dark_channel(255), 140);
        assert_eq!(dark_channel(0), 0);
        assert_eq!(dark_channel(100), 55);
    }

    #[test]
    fn srgb_and_linear_are_inverse() {
        for step in 0..=20 {
            let value = step as f32 / 20.0;
            let back = linear_to_srgb(srgb_to_linear(value));
            assert!((back - value).abs() < 1e-5, "value {value} -> {back}");
        }
    }

    #[test]
    fn morph_stop_is_the_bar_stop_at_rest_and_opaque_white_at_full_mix() {
        let dark = [140, 140, 140, 255];
        let rest = morph_stop(dark, 0.0);
        for channel in rest.iter().take(3) {
            assert!((channel - 140.0 / 255.0).abs() < 1e-5);
        }
        assert!((rest[3] - 1.0).abs() < 1e-6);

        for channel in morph_stop(dark, 1.0) {
            assert!((channel - 1.0).abs() < 1e-5);
        }
        // Halfway in linear light is brighter than halfway in sRGB.
        let half = morph_stop(dark, 0.5)[0];
        assert!(half > f32::midpoint(140.0 / 255.0, 1.0));
        assert!(half < 1.0);
    }

    #[test]
    fn placement_is_the_measured_island_pill_centred_in_the_height() {
        let placed = compact_placement(32.0);
        assert_eq!(placed.thumb_left, 9.2);
        assert_eq!(placed.thumb_top, 4.1);
        assert_eq!(placed.viz_inset, 40.0);
        assert_eq!(placed.viz_top, 8.2);
        // A collapsed height below the artwork never pushes it above the top edge.
        assert_eq!(compact_placement(20.0).thumb_top, 0.6);
    }

    #[test]
    fn compact_mode_needs_playback_or_a_track_and_a_title() {
        assert!(should_be_compact(true, true));
        assert!(!should_be_compact(true, false));
        assert!(!should_be_compact(false, true));
        assert!(!should_be_compact(false, false));
    }

    #[test]
    fn exit_debounce_waits_then_runs_out_once() {
        let mut debounce = ExitDebounce::default();
        assert!(!debounce.is_armed());
        debounce.arm(1_000.0);
        // A second arm keeps the first deadline.
        debounce.arm(1_400.0);
        assert!(!debounce.take_due(2_499.0));
        assert!(debounce.take_due(2_500.0));
        assert!(!debounce.is_armed());
        assert!(!debounce.take_due(9_999.0));

        debounce.arm(0.0);
        debounce.cancel();
        assert!(!debounce.take_due(1_500.0));
    }
}
