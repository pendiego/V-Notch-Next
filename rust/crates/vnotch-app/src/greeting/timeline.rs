//! The timeline of the startup greeting as pure functions of the time since it started. Ports the
//! timings of `Windows/MainWindow.Greeting.cs` (and the appear and privacy-dot restores it triggers).
//!
//! Every tween is an [`Anim`] built once when the greeting starts, so a frame only evaluates it.

use crate::easing::{Anim, Ease};

/// Notch fade-in before the expansion (`PlayAppearAnimation`, `QuadraticEase` out, 400 ms). The greeting
/// starts at the same moment.
pub const APPEAR_MS: f64 = 400.0;
/// Size tween from collapsed to expanded (`_dur600`, `_easeExpOut6`).
pub const EXPAND_MS: f64 = 600.0;
/// Corner radius tween to the expanded radius (`AnimateCornerRadius(_, 400 ms)`).
pub const EXPAND_RADIUS_MS: f64 = 400.0;
/// The handwriting starts when the expansion has finished (`heightAnim.Completed`).
pub const STROKES_AT_MS: f64 = APPEAR_MS + EXPAND_MS;
/// Dismissal follows the last stroke's end by this much (`ScheduleGreetingDismiss(1500)`).
pub const DISMISS_HOLD_MS: f64 = 1500.0;
/// Handwriting overlay fade-out (`DismissGreeting`; shortened from 500 ms and eased out so the writing leaves at once).
pub const FADE_MS: f64 = 300.0;
/// Size tween back to collapsed (`_dur500`, `_easeExpOut6`).
pub const COLLAPSE_MS: f64 = 500.0;
/// Corner radius tween back to collapsed (`AnimateCornerRadius(_, 350 ms)`).
pub const COLLAPSE_RADIUS_MS: f64 = 350.0;
/// The Vietnamese dot starts fading in 340 ms after the strokes and takes 250 ms (`dotFadeIn`, `CubicEase` out).
pub const DOT_FADE_AT_MS: f64 = 340.0;
/// Length of the Vietnamese dot's fade-in.
pub const DOT_FADE_MS: f64 = 250.0;
/// The privacy dot fades back in when the collapsed notch returns (`RestorePrivacyDotVisibility`, 250 ms out3).
pub const PRIVACY_RESTORE_MS: f64 = 250.0;

/// A notch outline in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
    /// Width in DIPs.
    pub width: f64,
    /// Height in DIPs.
    pub height: f64,
    /// Bottom corner radius in DIPs.
    pub radius: f64,
}

/// Width, height and corner radius tweens between two outlines.
#[derive(Debug, Clone, Copy)]
struct Tweens {
    width: Anim,
    height: Anim,
    radius: Anim,
}

impl Tweens {
    /// Size tweens over `size_timing` and radius over `radius_timing`, both `(delay_ms, duration_ms)`.
    fn new(from: Outline, to: Outline, size_timing: (f64, f64), radius_timing: (f64, f64)) -> Self {
        Self {
            width: tween(from.width, to.width, size_timing),
            height: tween(from.height, to.height, size_timing),
            radius: tween(from.radius, to.radius, radius_timing),
        }
    }

    fn at(&self, elapsed: f64) -> Outline {
        Outline {
            width: self.width.value(elapsed),
            height: self.height.value(elapsed),
            radius: self.radius.value(elapsed),
        }
    }
}

/// `from` to `to` after `delay_ms`, over `duration_ms`, with `_easeExpOut6`.
fn tween(from: f64, to: f64, (delay_ms, duration_ms): (f64, f64)) -> Anim {
    Anim::new(from, to, duration_ms, Ease::ExpOut(6.0)).delayed(delay_ms)
}

/// The greeting's schedule, from the moment it starts.
#[derive(Debug, Clone, Copy)]
pub struct Timeline {
    /// The expansion, from the collapsed outline to the expanded one.
    open: Tweens,
    /// The collapse, from the expanded outline back to the collapsed one.
    close: Tweens,
    /// Handwriting overlay opacity: 1 until the fade starts, then falls to 0.
    fade: Anim,
    /// Privacy dot opacity: 0 until the greeting ends, then fades in.
    privacy: Anim,
    /// Notch body opacity while it appears, before the expansion (`PlayAppearAnimation`).
    appear: Anim,
    /// When the collapse starts; the fade-out ends here.
    collapse_at: f64,
    /// When the greeting ends and the notch is collapsed again (`_isGreetingActive` turns false).
    end: f64,
    /// The stretch `[from, until)` of `elapsed` where nothing on screen changes: the last stroke and its dot are done and
    /// the greeting has not faded yet.
    hold: (f64, f64),
}

impl Timeline {
    /// The schedule for a notch that opens from `collapsed` to `expanded`, with handwriting whose last stroke
    /// ends `last_stroke_end_ms` after the strokes start.
    #[must_use]
    pub fn new(collapsed: Outline, expanded: Outline, last_stroke_end_ms: f64) -> Self {
        let fade_at = STROKES_AT_MS + last_stroke_end_ms + DISMISS_HOLD_MS;
        let collapse_at = fade_at + FADE_MS;
        let end = collapse_at + COLLAPSE_MS;
        let hold = (
            STROKES_AT_MS + last_stroke_end_ms.max(DOT_FADE_AT_MS + DOT_FADE_MS),
            fade_at,
        );
        let fade = Anim::new(1.0, 0.0, FADE_MS, Ease::CubicOut).delayed(fade_at);
        let appear = Anim::new(0.0, 1.0, APPEAR_MS, Ease::QuadOut);
        let privacy = Anim::new(0.0, 1.0, PRIVACY_RESTORE_MS, Ease::PowerOut(3.0)).delayed(end);
        Self {
            open: Tweens::new(
                collapsed,
                expanded,
                (APPEAR_MS, EXPAND_MS),
                (APPEAR_MS, EXPAND_RADIUS_MS),
            ),
            close: Tweens::new(
                expanded,
                collapsed,
                (collapse_at, COLLAPSE_MS),
                (collapse_at, COLLAPSE_RADIUS_MS),
            ),
            fade,
            privacy,
            appear,
            collapse_at,
            end,
            hold,
        }
    }

    /// Whether the greeting still plays `elapsed` ms after it started.
    #[must_use]
    pub fn is_active(&self, elapsed: f64) -> bool {
        elapsed < self.end
    }

    /// Milliseconds until the hold ends, while nothing on screen changes (handwriting and dot done, not yet faded);
    /// `None` otherwise.
    #[must_use]
    pub fn hold_for(&self, elapsed: f64) -> Option<f64> {
        let (from, until) = self.hold;
        (from..until).contains(&elapsed).then_some(until - elapsed)
    }

    /// Whether the privacy dot's fade back in is still running at `elapsed`.
    #[must_use]
    pub fn privacy_restoring(&self, elapsed: f64) -> bool {
        elapsed < self.end + PRIVACY_RESTORE_MS
    }

    /// Time since the strokes started, when the handwriting overlay is on screen at `elapsed`.
    #[must_use]
    pub fn strokes_since(&self, elapsed: f64) -> Option<f64> {
        (STROKES_AT_MS..self.collapse_at)
            .contains(&elapsed)
            .then_some(elapsed - STROKES_AT_MS)
    }

    /// The notch outline at `elapsed`; `None` once the greeting has ended.
    #[must_use]
    pub fn outline(&self, elapsed: f64) -> Option<Outline> {
        if !self.is_active(elapsed) {
            return None;
        }
        Some(if elapsed < self.collapse_at {
            self.open.at(elapsed)
        } else {
            self.close.at(elapsed)
        })
    }

    /// Opacity of the handwriting overlay at `elapsed`: hidden while the notch opens, full until the fade-out,
    /// then fading to nothing.
    #[must_use]
    pub fn content_alpha(&self, elapsed: f64) -> f32 {
        if (APPEAR_MS..self.collapse_at).contains(&elapsed) {
            self.fade.value(elapsed) as f32
        } else {
            0.0
        }
    }

    /// Opacity of the privacy dot at `elapsed`: hidden while the greeting plays, then fading in.
    #[must_use]
    pub fn privacy_alpha(&self, elapsed: f64) -> f32 {
        self.privacy.value(elapsed) as f32
    }

    /// Opacity of the notch body at `elapsed`: fades in over the appear time (`NotchBorder.Opacity`, `QuadraticEase` out).
    #[must_use]
    pub fn notch_alpha(&self, elapsed: f64) -> f32 {
        self.appear.value(elapsed) as f32
    }
}

/// Fraction of a stroke written `since_ms` after the strokes started; `QuadraticEase` in-out over its
/// `(begin_ms, duration_ms)`.
#[must_use]
pub fn stroke_reveal(begin_ms: f64, duration_ms: f64, since_ms: f64) -> f64 {
    Anim::new(0.0, 1.0, duration_ms, Ease::QuadInOut)
        .delayed(begin_ms)
        .value(since_ms)
}

/// Opacity of the Vietnamese dot `since_ms` after the strokes started.
#[must_use]
pub fn dot_alpha(since_ms: f64) -> f32 {
    Anim::new(0.0, 1.0, DOT_FADE_MS, Ease::PowerOut(3.0))
        .delayed(DOT_FADE_AT_MS)
        .value(since_ms) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLLAPSED: Outline = Outline {
        width: 200.0,
        height: 32.0,
        radius: 10.0,
    };
    const EXPANDED: Outline = Outline {
        width: 600.0,
        height: 240.0,
        radius: 36.0,
    };
    /// `Hello`: the second stroke runs 700 + 3000 ms.
    const HELLO_LAST_END: f64 = 3700.0;
    /// `XinChao`: the last stroke runs 3420 + 480 ms.
    const VIETNAMESE_LAST_END: f64 = 3900.0;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn fade_at(t: &Timeline) -> f64 {
        t.collapse_at - FADE_MS
    }

    #[test]
    fn hello_schedule_matches_the_csharp_timeline() {
        // Strokes at 1000 ms, the second stroke ends at 4700 ms, dismissal 1500 ms later (6200), a 300 ms fade,
        // the 500 ms collapse, so the greeting ends at 7000 ms.
        let t = Timeline::new(COLLAPSED, EXPANDED, HELLO_LAST_END);
        assert!(close(fade_at(&t), 6200.0));
        assert!(close(t.collapse_at, 6500.0));
        assert!(close(t.end, 7000.0));
    }

    #[test]
    fn vietnamese_schedule_matches_totaldurationms() {
        // `totalDurationMs = 3420 + 480 + 1500` after the strokes start: the dismissal at 1000 + 5400.
        let t = Timeline::new(COLLAPSED, EXPANDED, VIETNAMESE_LAST_END);
        assert!(close(fade_at(&t), 6400.0));
        assert!(close(t.end, 7200.0));
    }

    #[test]
    fn the_hold_runs_from_the_last_stroke_to_the_fade() {
        let t = Timeline::new(COLLAPSED, EXPANDED, HELLO_LAST_END);
        assert_eq!(t.hold_for(4699.0), None);
        assert!(close(t.hold_for(4700.0).unwrap_or_default(), 1500.0));
        assert!(close(t.hold_for(5700.0).unwrap_or_default(), 500.0));
        assert_eq!(t.hold_for(fade_at(&t)), None);
    }

    #[test]
    fn expansion_holds_collapsed_until_the_appear_fade_ends() {
        let t = Timeline::new(COLLAPSED, EXPANDED, HELLO_LAST_END);
        let at = |ms: f64| t.outline(ms).expect("playing");
        assert_eq!(at(0.0), COLLAPSED);
        assert_eq!(at(APPEAR_MS - 1.0), COLLAPSED);
        // `_dur600` with `_easeExpOut6` from 400 ms: fully expanded at 1000 ms.
        assert_eq!(at(STROKES_AT_MS), EXPANDED);
        // The corner radius takes only 400 ms (`AnimateCornerRadius`).
        assert!(close(
            at(APPEAR_MS + EXPAND_RADIUS_MS).radius,
            EXPANDED.radius
        ));
        assert!(at(APPEAR_MS + 200.0).radius < EXPANDED.radius);
    }

    #[test]
    fn expansion_curve_is_exp_out6() {
        let t = Timeline::new(COLLAPSED, EXPANDED, HELLO_LAST_END);
        let half = t.outline(APPEAR_MS + EXPAND_MS / 2.0).expect("playing");
        let progress = Ease::ExpOut(6.0).apply(0.5);
        assert!(close(
            half.height,
            COLLAPSED.height + (EXPANDED.height - COLLAPSED.height) * progress
        ));
    }

    #[test]
    fn collapse_runs_from_expanded_back_to_collapsed_with_its_own_radius_time() {
        let t = Timeline::new(COLLAPSED, EXPANDED, HELLO_LAST_END);
        let start = t.collapse_at;
        let at = |ms: f64| t.outline(ms).expect("playing");
        assert_eq!(at(start), EXPANDED);
        let middle = at(start + COLLAPSE_MS / 2.0).width;
        assert!(COLLAPSED.width < middle && middle < EXPANDED.width);
        assert!(close(
            at(start + COLLAPSE_RADIUS_MS).radius,
            COLLAPSED.radius
        ));
        assert!(t.outline(t.end).is_none());
        assert!(t.outline(t.end - 1.0).is_some());
    }

    #[test]
    fn handwriting_shows_between_strokes_and_fade_start() {
        let t = Timeline::new(COLLAPSED, EXPANDED, HELLO_LAST_END);
        assert_eq!(t.content_alpha(APPEAR_MS - 1.0), 0.0);
        assert_eq!(t.content_alpha(APPEAR_MS), 1.0);
        assert_eq!(t.content_alpha(fade_at(&t)), 1.0);
        // CubicEase out, falling: at half the fade, 1 - 0.875.
        assert!(close(
            f64::from(t.content_alpha(fade_at(&t) + FADE_MS / 2.0)),
            0.125
        ));
        assert_eq!(t.content_alpha(t.collapse_at), 0.0);
    }

    #[test]
    fn strokes_are_drawn_only_while_the_overlay_is_on_screen() {
        let t = Timeline::new(COLLAPSED, EXPANDED, HELLO_LAST_END);
        assert_eq!(t.strokes_since(STROKES_AT_MS - 1.0), None);
        assert_eq!(t.strokes_since(STROKES_AT_MS + 250.0), Some(250.0));
        assert_eq!(t.strokes_since(t.collapse_at), None);
    }

    #[test]
    fn privacy_dot_returns_after_the_greeting_with_out3() {
        let t = Timeline::new(COLLAPSED, EXPANDED, HELLO_LAST_END);
        assert_eq!(t.privacy_alpha(t.end - 1.0), 0.0);
        assert_eq!(t.privacy_alpha(t.end), 0.0);
        assert!(close(
            f64::from(t.privacy_alpha(t.end + PRIVACY_RESTORE_MS / 2.0)),
            0.875
        ));
        assert!(close(
            f64::from(t.privacy_alpha(t.end + PRIVACY_RESTORE_MS)),
            1.0
        ));
        assert!(t.privacy_restoring(t.end + PRIVACY_RESTORE_MS - 1.0));
        assert!(!t.privacy_restoring(t.end + PRIVACY_RESTORE_MS));
    }

    #[test]
    fn stroke_is_written_on_with_quadratic_in_out() {
        // `Hello` path 1: 900 ms from the strokes' start.
        assert_eq!(stroke_reveal(0.0, 900.0, 0.0), 0.0);
        assert!(close(stroke_reveal(0.0, 900.0, 450.0), 0.5));
        assert!(close(stroke_reveal(0.0, 900.0, 900.0), 1.0));
        // A later stroke waits for its begin time, then writes on.
        assert_eq!(stroke_reveal(700.0, 3000.0, 699.0), 0.0);
        assert!(close(stroke_reveal(700.0, 3000.0, 1450.0), 0.125));
        assert!(close(stroke_reveal(700.0, 3000.0, 2200.0), 0.5));
        assert!(close(stroke_reveal(700.0, 3000.0, 3700.0), 1.0));
    }

    #[test]
    fn vietnamese_dot_fades_in_after_its_delay_with_cubic_out() {
        assert_eq!(dot_alpha(DOT_FADE_AT_MS - 1.0), 0.0);
        assert!(close(
            f64::from(dot_alpha(DOT_FADE_AT_MS + DOT_FADE_MS / 2.0)),
            0.875
        ));
        assert!(close(
            f64::from(dot_alpha(DOT_FADE_AT_MS + DOT_FADE_MS)),
            1.0
        ));
    }

    #[test]
    fn notch_fades_in_over_the_appear_time_with_quadratic_out() {
        let t = Timeline::new(COLLAPSED, EXPANDED, HELLO_LAST_END);
        assert_eq!(t.notch_alpha(0.0), 0.0);
        // QuadraticEase out: 1 - (1 - 0.5)^2 at half the appear time.
        assert!(close(f64::from(t.notch_alpha(APPEAR_MS / 2.0)), 0.75));
        assert_eq!(t.notch_alpha(APPEAR_MS), 1.0);
    }
}
