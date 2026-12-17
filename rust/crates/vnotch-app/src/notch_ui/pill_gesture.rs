//! The folded pill's pointer gestures and the squash/shift feedback they play (C# `MainWindow.Gestures.cs`,
//! `GestureController`, `PlayTrackChangeBounce`): swipe left/right skips a track, a downward swipe opens the notch, a
//! double tap plays or pauses, and the whole pill follows the finger a little. Thresholds come from the core's
//! `evaluate_gesture_*`; this file owns the tracking state and the keyframe storyboards.

use vnotch_core::platform::{
    GestureEndInput, GestureKind, GestureMoveInput, evaluate_gesture_end, evaluate_gesture_move,
};

use crate::easing::{Ease, keyframes};

/// A drag moves the pill by this share of the finger's travel (`ApplyGestureDragFeedback`).
const DRAG_DAMPING: f64 = 0.3;
/// The drag shift is clamped to this many DIPs either way.
const DRAG_MAX: f64 = 20.0;
/// The release spring (`AnimateGestureSnapBack`).
const SNAP_MS: f64 = 350.0;
/// Two swipes or double taps closer than this are ignored (`_lastMediaActionTime`).
pub(crate) const ACTION_DEBOUNCE_MS: f64 = 500.0;
/// The middle click checks the same timestamp against this shorter gap (`TogglePlayPauseInstantAsync`).
pub(crate) const MIDDLE_DEBOUNCE_MS: f64 = 250.0;
/// The first swipe is allowed at once: the core's cooldown reads "time since the last swipe".
const NEVER_MS: f64 = 1e9;

/// What a pointer move or release decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Nothing,
    /// Swipe left: next track.
    Next,
    /// Swipe right: previous track.
    Previous,
    /// Swipe down: open the notch.
    Down,
    /// Second tap within 350 ms: play or pause.
    DoubleTap,
}

/// A scale storyboard: `(x, y)` keyframes, each `(ms, value, ease)`.
type Keys = &'static [(f64, f64, Ease)];

/// A named squash storyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pulse {
    Swipe,
    Down,
    DoubleTap,
    Middle,
    TrackChange,
    /// A copy was saved (`PlayClipboardPeek`).
    ClipboardPeek,
}

impl Pulse {
    /// The width and height keyframes (`PlayGesture*Feedback`, `PlayTrackChangeBounce`).
    const fn keys(self) -> (Keys, Keys) {
        use Ease::{QuadIn, QuadOut, Spring};
        match self {
            Self::Swipe => (
                &[(80.0, 0.96, QuadOut), (350.0, 1.0, Spring)],
                &[(80.0, 0.96, QuadOut), (350.0, 1.0, Spring)],
            ),
            Self::Down => (&[], &[(120.0, 1.08, QuadOut), (400.0, 1.0, Spring)]),
            Self::DoubleTap => (
                &[(80.0, 0.92, QuadIn), (200.0, 1.06, QuadOut), (450.0, 1.0, Spring)],
                &[(80.0, 0.92, QuadIn), (200.0, 1.06, QuadOut), (450.0, 1.0, Spring)],
            ),
            Self::Middle => (
                &[(75.0, 1.022, QuadOut), (190.0, 0.988, QuadOut), (380.0, 1.0, Spring)],
                &[(75.0, 0.94, QuadOut), (190.0, 1.028, QuadOut), (380.0, 1.0, Spring)],
            ),
            Self::TrackChange => (
                &[(150.0, 1.12, QuadOut), (800.0, 1.0, Spring)],
                &[(150.0, 0.92, QuadOut), (800.0, 1.0, Spring)],
            ),
            Self::ClipboardPeek => (
                &[(100.0, 1.06, QuadOut), (500.0, 1.0, Spring)],
                &[(100.0, 0.95, QuadOut), (500.0, 1.0, Spring)],
            ),
        }
    }

    fn end_ms(self) -> f64 {
        let (x, y) = self.keys();
        x.last().into_iter().chain(y.last()).map(|k| k.0).fold(0.0, f64::max)
    }
}

/// The pill's offset and scale this frame (about the pill's top centre), in DIPs and ratios.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GestureLook {
    pub dx: f32,
    pub sx: f32,
    pub sy: f32,
}

/// How the horizontal shift is moving.
#[derive(Debug, Clone, Copy)]
enum Shift {
    Rest,
    /// Following the finger.
    Drag(f64),
    /// Springing back from `from` since `at`.
    Snap { from: f64, at: f64 },
    /// The swipe flick: out to `to` in 100 ms, back by 400 ms.
    Flick { to: f64, at: f64 },
}

#[derive(Debug)]
struct Track {
    start: (f64, f64),
    acc_x: f64,
    triggered: bool,
}

/// Tracking and storyboards of the folded pill's gestures.
#[derive(Debug)]
pub(crate) struct GestureFx {
    track: Option<Track>,
    last_swipe_ms: Option<f64>,
    last_tap_ms: Option<f64>,
    shift: Shift,
    pulse: Option<(Pulse, f64)>,
    last_media_ms: Option<f64>,
}

impl Default for GestureFx {
    fn default() -> Self {
        Self {
            track: None,
            last_swipe_ms: None,
            last_tap_ms: None,
            last_media_ms: None,
            shift: Shift::Rest,
            pulse: None,
        }
    }
}

impl GestureFx {
    /// A press that may become a gesture (`GestureController.BeginTracking`).
    pub(crate) fn begin(&mut self, at: (f64, f64)) {
        self.track = Some(Track { start: at, acc_x: 0.0, triggered: false });
    }

    /// Whether the press already fired a swipe (its release is not a click).
    pub(crate) fn triggered(&self) -> bool {
        self.track.as_ref().is_some_and(|t| t.triggered)
    }

    /// A pointer move: follows the finger, or fires a swipe once past the thresholds.
    pub(crate) fn moved(&mut self, at: (f64, f64), now: f64) -> Outcome {
        let Some(track) = self.track.as_mut().filter(|t| !t.triggered) else {
            return Outcome::Nothing;
        };
        let res = evaluate_gesture_move(GestureMoveInput {
            start_x: track.start.0,
            start_y: track.start.1,
            current_x: at.0,
            current_y: at.1,
            elapsed_ms: self.last_swipe_ms.map_or(NEVER_MS, |t| now - t),
        });
        track.acc_x = res.dx;
        let outcome = match res.kind {
            GestureKind::None => {
                self.shift = Shift::Drag((res.dx * DRAG_DAMPING).clamp(-DRAG_MAX, DRAG_MAX));
                return Outcome::Nothing;
            }
            GestureKind::SwipeLeft => Outcome::Next,
            GestureKind::SwipeRight => Outcome::Previous,
            GestureKind::SwipeDown => Outcome::Down,
        };
        track.triggered = true;
        self.last_swipe_ms = Some(now);
        outcome
    }

    /// The release: returns a double tap when this tap completes one. The caller treats a non-triggered,
    /// non-double-tap release as the usual click.
    pub(crate) fn end(&mut self, at: (f64, f64), now: f64) -> Outcome {
        let Some(track) = self.track.take() else {
            return Outcome::Nothing;
        };
        self.snap_back(now);
        if track.triggered {
            return Outcome::Nothing;
        }
        let res = evaluate_gesture_end(GestureEndInput {
            start_x: track.start.0,
            start_y: track.start.1,
            end_x: at.0,
            end_y: at.1,
            elapsed_tap_ms: self.last_tap_ms.map_or(NEVER_MS, |t| now - t),
        });
        if !res.is_tap {
            return Outcome::Nothing;
        }
        if res.is_double_tap {
            self.last_tap_ms = None;
            return Outcome::DoubleTap;
        }
        self.last_tap_ms = Some(now);
        Outcome::Nothing
    }

    /// Ends the press without a decision (the pointer was lost).
    pub(crate) fn cancel(&mut self, now: f64) {
        self.track = None;
        self.snap_back(now);
    }

    fn snap_back(&mut self, now: f64) {
        if let Shift::Drag(from) = self.shift {
            self.shift = Shift::Snap { from, at: now };
        }
    }

    /// The swipe's flick and squash (`PlayGestureSwipeFeedback`); `left` flicks towards -x.
    pub(crate) fn swipe_feedback(&mut self, left: bool, now: f64) {
        self.shift = Shift::Flick { to: if left { -12.0 } else { 12.0 }, at: now };
        self.pulse = Some((Pulse::Swipe, now));
    }

    /// Plays a squash storyboard.
    pub(crate) fn pulse(&mut self, pulse: Pulse, now: f64) {
        self.pulse = Some((pulse, now));
    }

    /// The pill's offset and scale at `now`.
    pub(crate) fn look(&self, now: f64) -> GestureLook {
        let dx = match self.shift {
            Shift::Rest => 0.0,
            Shift::Drag(v) => v,
            Shift::Snap { from, at } => {
                let t = ((now - at) / SNAP_MS).clamp(0.0, 1.0);
                from + (0.0 - from) * Ease::Spring.apply(t)
            }
            Shift::Flick { to, at } => keyframes(
                0.0,
                &[(100.0, to, Ease::QuadOut), (400.0, 0.0, Ease::Spring)],
                now - at,
            ),
        };
        let (sx, sy) = self.pulse.map_or((1.0, 1.0), |(p, at)| {
            let (kx, ky) = p.keys();
            let e = now - at;
            (
                if kx.is_empty() { 1.0 } else { keyframes(1.0, kx, e) },
                if ky.is_empty() { 1.0 } else { keyframes(1.0, ky, e) },
            )
        });
        #[allow(clippy::cast_possible_truncation, reason = "DIP offsets and ratios fit in f32")]
        GestureLook { dx: dx as f32, sx: sx as f32, sy: sy as f32 }
    }

    /// Whether anything moves at `now`, so the shell needs frames; settled storyboards are dropped.
    pub(crate) fn animating(&mut self, now: f64) -> bool {
        match self.shift {
            Shift::Snap { at, .. } if now - at >= SNAP_MS => self.shift = Shift::Rest,
            Shift::Flick { at, .. } if now - at >= 400.0 => self.shift = Shift::Rest,
            _ => {}
        }
        if self.pulse.is_some_and(|(p, at)| now - at >= p.end_ms()) {
            self.pulse = None;
        }
        self.track.is_some() || !matches!(self.shift, Shift::Rest) || self.pulse.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_horizontal_move_swipes_once_and_a_short_press_is_a_tap() {
        let mut fx = GestureFx::default();
        fx.begin((100.0, 10.0));
        assert_eq!(fx.moved((90.0, 10.0), 0.0), Outcome::Nothing);
        assert_eq!(fx.moved((50.0, 12.0), 10.0), Outcome::Next);
        assert_eq!(fx.moved((0.0, 12.0), 20.0), Outcome::Nothing);
        assert!(fx.triggered());
        assert_eq!(fx.end((0.0, 12.0), 30.0), Outcome::Nothing);

        fx.begin((10.0, 10.0));
        assert_eq!(fx.end((11.0, 10.0), 1000.0), Outcome::Nothing);
        fx.begin((10.0, 10.0));
        assert_eq!(fx.end((10.0, 10.0), 1200.0), Outcome::DoubleTap);
    }

    #[test]
    fn the_drag_shift_is_damped_and_clamped() {
        let mut fx = GestureFx::default();
        fx.begin((0.0, 0.0));
        let _ = fx.moved((30.0, 0.0), 0.0);
        assert!((f64::from(fx.look(0.0).dx) - 9.0).abs() < 1e-3);
    }

    #[test]
    fn middle_click_uses_the_shorter_gap_on_the_shared_timestamp() {
        let mut fx = GestureFx::default();
        assert!(fx.media_ready(0.0, ACTION_DEBOUNCE_MS));
        assert!(!fx.media_ready(300.0, ACTION_DEBOUNCE_MS));
        assert!(fx.media_ready(300.0, MIDDLE_DEBOUNCE_MS));
        assert!(!fx.media_ready(400.0, MIDDLE_DEBOUNCE_MS));
        assert!(!fx.media_ready(700.0, ACTION_DEBOUNCE_MS));
    }
}

impl GestureFx {
    /// Whether a media action may run now: at most one per `debounce_ms` since the last one, a timestamp shared by
    /// swipes, double taps ([`ACTION_DEBOUNCE_MS`]) and the middle click ([`MIDDLE_DEBOUNCE_MS`]).
    pub(crate) fn media_ready(&mut self, now: f64, debounce_ms: f64) -> bool {
        if self.last_media_ms.is_some_and(|t| now - t < debounce_ms) {
            return false;
        }
        self.last_media_ms = Some(now);
        true
    }
}
