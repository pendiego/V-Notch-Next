//! WPF easing functions and timelines, so motion ported from the C# storyboards keeps its exact curves.
//!
//! Every function maps normalized time `t` in `[0, 1]` to progress; `Ease::apply` follows
//! `EasingFunctionBase.Ease` (`EaseOut` is `1 - EaseIn(1 - t)`, `EaseInOut` mirrors both halves).

use std::f64::consts::FRAC_PI_2;
use std::sync::{LazyLock, OnceLock};
use std::time::Instant;

use crate::anim::cubic_bezier;

/// Natural frequency of the shared damped spring (`NATURAL_FREQUENCY` in the core motion module).
const SPRING_FREQUENCY: f64 = 12.0;
/// Damping ratio of `DampedSpringEase()` (about 1.1% overshoot).
const SPRING_DAMPING: f64 = 0.82;
/// Cubic segments of the sampled `DampedSpringEase` table (`SampleIntervals`).
const SPRING_SEGMENTS: usize = 256;

/// `cubic-bezier(0.32, 0.72, 0, 1)`: the notch's `_easeAppleOut`.
pub const APPLE_OUT: Ease = Ease::Bezier([0.32, 0.72, 0.0, 1.0]);
/// `cubic-bezier(0.4, 0, 0.2, 1)`: the notch's `_easeAppleInOut`.
pub const APPLE_IN_OUT: Ease = Ease::Bezier([0.4, 0.0, 0.2, 1.0]);

/// `cubic-bezier(0.23, 1, 0.32, 1)`: `TrayMotion.EaseOut`.
pub const TRAY_OUT: Ease = Ease::Bezier([0.23, 1.0, 0.32, 1.0]);

/// An easing curve from the C# `AnimationPrimitives` set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ease {
    /// No easing.
    Linear,
    /// `ExponentialEase { EasingMode = EaseOut, Exponent = n }`.
    ExpOut(f64),
    /// `BackEase { EasingMode = EaseOut, Amplitude = a }`: overshoots the target before settling.
    BackOut(f64),
    /// `PowerEase { EasingMode = EaseIn, Power = n }`.
    PowerIn(f64),
    /// `PowerEase { EasingMode = EaseOut, Power = n }`.
    PowerOut(f64),
    /// CSS `cubic-bezier(x1, y1, x2, y2)`, as `CubicBezierEase.FromEaseOutCurve` builds it.
    Bezier([f64; 4]),
    /// `QuadraticEase { EasingMode = EaseIn }`.
    QuadIn,
    /// `QuadraticEase { EasingMode = EaseOut }`.
    QuadOut,
    /// `QuadraticEase { EasingMode = EaseInOut }`.
    QuadInOut,
    /// `CubicEase { EasingMode = EaseIn }`.
    CubicIn,
    /// `CubicEase { EasingMode = EaseOut }`.
    CubicOut,
    /// `CubicEase { EasingMode = EaseInOut }`.
    CubicInOut,
    /// `SineEase { EasingMode = EaseInOut }`.
    SineInOut,
    /// `DampedSpringEase()`: the step response of a spring with damping ratio 0.82.
    Spring,
    /// `DampedSpringEase()` as the core's sampled cubic-segment table evaluates it (ease-out); the banner
    /// and greeting storyboards use this one.
    DampedSpring,
}

impl Ease {
    /// Eases normalized time `t`; values outside `[0, 1]` are clamped.
    #[must_use]
    pub fn apply(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::Bezier(curve) => cubic_bezier(curve, t),
            Self::ExpOut(n) => 1.0 - exp_in(n, 1.0 - t),
            Self::BackOut(a) => 1.0 - back_in(a, 1.0 - t),
            Self::PowerIn(n) => t.powf(n.max(0.0)),
            Self::PowerOut(n) => 1.0 - (1.0 - t).powf(n.max(0.0)),
            Self::QuadIn => t * t,
            Self::QuadOut => 1.0 - (1.0 - t) * (1.0 - t),
            Self::QuadInOut => in_out(t, |x| x * x),
            Self::CubicIn => t * t * t,
            Self::CubicOut => 1.0 - (1.0 - t).powi(3),
            Self::CubicInOut => in_out(t, |x| x * x * x),
            Self::SineInOut => in_out(t, |x| 1.0 - (FRAC_PI_2 * (1.0 - x)).sin()),
            Self::Spring => spring(t),
            Self::DampedSpring => 1.0 - sampled_spring(1.0 - t),
        }
    }
}

/// Milliseconds since the first call, on a monotonic clock.
#[must_use]
pub fn now_ms() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

static REDUCE_MOTION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Follows the battery saver (`AnimationConfig.SetReduceMotion`): pages shorten their motion to 80 ms and drop springs.
pub fn set_reduce_motion(on: bool) {
    REDUCE_MOTION.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether motion is reduced (`AnimationConfig.ReduceMotion`).
#[must_use]
pub fn reduce_motion() -> bool {
    REDUCE_MOTION.load(std::sync::atomic::Ordering::Relaxed)
}

/// `ExponentialEase.EaseInCore`.
fn exp_in(exponent: f64, t: f64) -> f64 {
    if exponent.abs() < 1e-9 {
        t
    } else {
        ((exponent * t).exp() - 1.0) / (exponent.exp() - 1.0)
    }
}

/// `BackEase.EaseInCore`.
fn back_in(amplitude: f64, t: f64) -> f64 {
    let a = amplitude.max(0.0);
    t * t * t - t * a * (std::f64::consts::PI * t).sin()
}

/// `EasingMode.EaseInOut` built from an ease-in core.
fn in_out(t: f64, ease_in: impl Fn(f64) -> f64) -> f64 {
    if t < 0.5 {
        ease_in(t * 2.0) * 0.5
    } else {
        (1.0 - ease_in((1.0 - t) * 2.0)) * 0.5 + 0.5
    }
}

/// Unit step response of the damped spring at time `t`, before normalization.
fn step_response(t: f64) -> f64 {
    let damped = SPRING_FREQUENCY * (1.0 - SPRING_DAMPING * SPRING_DAMPING).sqrt();
    let decay = (-SPRING_DAMPING * SPRING_FREQUENCY * t).exp();
    let phase = damped * t;
    1.0 - decay * (phase.cos() + SPRING_DAMPING * SPRING_FREQUENCY / damped * phase.sin())
}

/// The spring curve normalized to end exactly at `1`.
fn spring(t: f64) -> f64 {
    step_response(t) / step_response(1.0)
}

static SPRING_TABLE: LazyLock<Vec<f64>> = LazyLock::new(|| {
    let mut table = vec![0.0; SPRING_SEGMENTS * 4];
    let built =
        vnotch_core::foundation::math::damped_spring_build_segments(SPRING_DAMPING, &mut table);
    if built.is_err() {
        table.clear();
    }
    table
});

/// `DampedSpringEase.EaseInCore`: the cubic segment covering `t`; linear if the table could not be built.
fn sampled_spring(t: f64) -> f64 {
    let table = &*SPRING_TABLE;
    if table.len() < 4 || t <= 0.0 {
        return t.max(0.0);
    }
    if t >= 1.0 {
        return 1.0;
    }
    let segments = table.len() / 4;
    let position = t * segments as f64;
    let segment = (position as usize).min(segments - 1);
    let time = position - segment as f64;
    let c = &table[segment * 4..segment * 4 + 4];
    ((c[3] * time + c[2]) * time + c[1]) * time + c[0]
}

/// One `DoubleAnimation`: `from -> to` over `duration_ms`, starting `begin_ms` after the storyboard.
///
/// Before its begin time the value holds `from`; after its end it holds `to` (`FillBehavior.HoldEnd`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anim {
    /// Start value.
    pub from: f64,
    /// End value.
    pub to: f64,
    /// Delay before the animation starts, in milliseconds.
    pub begin_ms: f64,
    /// Duration in milliseconds.
    pub duration_ms: f64,
    /// Easing curve.
    pub ease: Ease,
}

impl Anim {
    /// An animation that starts at once.
    #[must_use]
    pub const fn new(from: f64, to: f64, duration_ms: f64, ease: Ease) -> Self {
        Self {
            from,
            to,
            begin_ms: 0.0,
            duration_ms,
            ease,
        }
    }

    /// The same timing (delay, duration, curve) moving between `from` and `to`.
    #[must_use]
    pub const fn between(self, from: f64, to: f64) -> Self {
        Self { from, to, ..self }
    }

    /// The same animation delayed by `begin_ms`.
    #[must_use]
    pub const fn delayed(self, begin_ms: f64) -> Self {
        Self { begin_ms, ..self }
    }

    /// Value `elapsed_ms` after the storyboard started.
    #[must_use]
    pub fn value(&self, elapsed_ms: f64) -> f64 {
        let local = elapsed_ms - self.begin_ms;
        if local < 0.0 {
            return self.from;
        }
        if self.duration_ms <= 0.0 || local >= self.duration_ms {
            return self.to;
        }
        self.from + (self.to - self.from) * self.ease.apply(local / self.duration_ms)
    }

    /// Milliseconds after the storyboard start at which this animation ends.
    #[must_use]
    pub fn end_ms(&self) -> f64 {
        self.begin_ms + self.duration_ms.max(0.0)
    }
}

/// `DoubleAnimationUsingKeyFrames` of `EasingDoubleKeyFrame`s: each frame eases from the previous value
/// to its own value over its segment. Times are milliseconds after the start, ascending.
#[must_use]
pub fn keyframes(start: f64, frames: &[(f64, f64, Ease)], elapsed_ms: f64) -> f64 {
    let (mut prev_time, mut prev_value) = (0.0, start);
    for &(time, value, ease) in frames {
        if elapsed_ms < time {
            let span = time - prev_time;
            let t = if span <= 0.0 {
                1.0
            } else {
                (elapsed_ms - prev_time) / span
            };
            return prev_value + (value - prev_value) * ease.apply(t);
        }
        (prev_time, prev_value) = (time, value);
    }
    prev_value
}

/// A value that goes from `from` to `to` and back, `half_ms` each way, forever (an `AutoReverse`
/// animation with `RepeatBehavior.Forever`), `elapsed_ms` after it started.
#[must_use]
pub fn ping_pong(elapsed_ms: f64, half_ms: f64, from: f64, to: f64) -> f64 {
    if half_ms <= 0.0 || elapsed_ms <= 0.0 {
        return from;
    }
    let phase = (elapsed_ms / half_ms) % 2.0;
    let t = if phase <= 1.0 { phase } else { 2.0 - phase };
    from + (to - from) * t
}

/// A retargetable eased value; retargeting starts from the value shown at that moment
/// (`HandoffBehavior.SnapshotAndReplace`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    anim: Anim,
    start_ms: f64,
}

impl Motion {
    /// A motion resting at `value`.
    #[must_use]
    pub const fn at(value: f64) -> Self {
        Self {
            anim: Anim::new(value, value, 0.0, Ease::Linear),
            start_ms: 0.0,
        }
    }

    /// Value at `now_ms`.
    #[must_use]
    pub fn value(&self, now_ms: f64) -> f64 {
        self.anim.value(now_ms - self.start_ms)
    }

    /// The value the motion ends at.
    #[must_use]
    pub const fn target(&self) -> f64 {
        self.anim.to
    }

    /// Whether the motion has reached its target by `now_ms`.
    #[must_use]
    pub fn done(&self, now_ms: f64) -> bool {
        now_ms - self.start_ms >= self.anim.end_ms()
    }

    /// Animates from the current value to `to`.
    pub fn retarget(&mut self, now_ms: f64, to: f64, (duration_ms, ease): (f64, Ease)) {
        let from = self.value(now_ms);
        self.anim = Anim::new(from, to, duration_ms, ease);
        self.start_ms = now_ms;
    }

    /// Milliseconds on the clock at which the motion reaches its target.
    #[must_use]
    pub fn end(&self) -> f64 {
        self.start_ms + self.anim.end_ms()
    }

    /// Animates from the current value to `to` with `timing`'s delay, duration and curve (its own
    /// `from` and `to` are ignored).
    pub fn to(&mut self, now_ms: f64, to: f64, timing: Anim) {
        let from = self.value(now_ms);
        self.play(now_ms, timing.between(from, to));
    }

    /// Plays `timing` from `now_ms` between `from` and `to`, ignoring the current value.
    pub fn run(&mut self, now_ms: f64, (from, to): (f64, f64), timing: Anim) {
        self.play(now_ms, timing.between(from, to));
    }

    /// Plays `anim` from `now_ms`, ignoring the current value.
    pub const fn play(&mut self, now_ms: f64, anim: Anim) {
        self.anim = anim;
        self.start_ms = now_ms;
    }

    /// Jumps to `value` with no animation.
    pub const fn set(&mut self, value: f64) {
        *self = Self::at(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn every_curve_hits_both_endpoints() {
        let curves = [
            Ease::Linear,
            Ease::ExpOut(6.0),
            Ease::PowerIn(2.0),
            Ease::PowerOut(3.0),
            Ease::BackOut(0.22),
            Ease::QuadOut,
            Ease::CubicOut,
            Ease::CubicInOut,
            Ease::SineInOut,
            Ease::Spring,
            Ease::DampedSpring,
            APPLE_OUT,
            APPLE_IN_OUT,
            Ease::CubicIn,
        ];
        for ease in curves {
            assert!(close(ease.apply(0.0), 0.0), "{ease:?} at 0");
            assert!(close(ease.apply(1.0), 1.0), "{ease:?} at 1");
        }
    }

    #[test]
    fn exponential_ease_out_matches_wpf_formula() {
        let t: f64 = 0.25;
        let expected = 1.0 - ((6.0 * 0.75_f64).exp() - 1.0) / (6.0_f64.exp() - 1.0);
        assert!(close(Ease::ExpOut(6.0).apply(t), expected));
        assert!(Ease::ExpOut(6.0).apply(0.25) > 0.75, "front-loaded");
    }

    #[test]
    fn back_ease_out_overshoots_by_its_amplitude() {
        let peak = (0..=100)
            .map(|i| Ease::BackOut(0.22).apply(f64::from(i) / 100.0))
            .fold(0.0, f64::max);
        assert!(peak > 1.0 && peak < 1.1, "peak {peak}");
    }

    #[test]
    fn in_out_curves_are_symmetric_around_the_middle() {
        for ease in [Ease::SineInOut, Ease::CubicInOut] {
            assert!(close(ease.apply(0.5), 0.5));
            assert!(close(ease.apply(0.2) + ease.apply(0.8), 1.0));
        }
    }

    #[test]
    fn spring_overshoots_slightly_then_settles() {
        let peak = (0..=100)
            .map(|i| Ease::Spring.apply(f64::from(i) / 100.0))
            .fold(0.0, f64::max);
        assert!(peak > 1.0 && peak < 1.03, "peak {peak}");
    }

    #[test]
    fn delayed_animation_holds_from_then_to() {
        let anim = Anim::new(1.0, 0.0, 100.0, Ease::Linear).delayed(50.0);
        assert!(close(anim.value(10.0), 1.0));
        assert!(close(anim.value(100.0), 0.5));
        assert!(close(anim.value(500.0), 0.0));
        assert!(close(anim.end_ms(), 150.0));
    }

    #[test]
    fn keyframes_ease_each_segment_from_the_previous_value() {
        let frames = [(100.0, 2.0, Ease::Linear), (300.0, 1.0, Ease::Linear)];
        assert!(close(keyframes(0.0, &frames, 50.0), 1.0));
        assert!(close(keyframes(0.0, &frames, 200.0), 1.5));
        assert!(close(keyframes(0.0, &frames, 900.0), 1.0));
    }

    #[test]
    fn delayed_timing_holds_then_moves_then_lands() {
        let timing = Anim::new(0.0, 1.0, 200.0, Ease::Linear).delayed(50.0);
        let mut m = Motion::at(0.0);
        m.run(100.0, (0.0, 10.0), timing);
        assert!(m.value(120.0).abs() < 1e-9);
        assert!((m.value(250.0) - 5.0).abs() < 1e-9);
        assert!(!m.done(300.0) && m.done(350.0));
        assert!((m.end() - 350.0).abs() < 1e-9);
        m.to(250.0, 0.0, Anim::new(0.0, 1.0, 100.0, Ease::Linear));
        assert!((m.value(250.0) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn ping_pong_reverses_each_half_period() {
        assert!((ping_pong(0.0, 500.0, 1.0, 0.2) - 1.0).abs() < 1e-9);
        assert!((ping_pong(500.0, 500.0, 1.0, 0.2) - 0.2).abs() < 1e-9);
        assert!((ping_pong(750.0, 500.0, 1.0, 0.2) - 0.6).abs() < 1e-9);
    }

    #[test]
    fn retarget_starts_from_the_shown_value() {
        let mut motion = Motion::at(0.0);
        motion.retarget(0.0, 10.0, (100.0, Ease::Linear));
        motion.retarget(50.0, 0.0, (100.0, Ease::Linear));
        assert!(close(motion.value(50.0), 5.0));
        assert!(close(motion.value(100.0), 2.5));
        assert!(motion.done(150.0));
        assert!(!motion.done(149.0));
    }

    #[test]
    fn sampled_spring_overshoots_slightly_then_settles() {
        let peak = (1..100)
            .map(|i| Ease::DampedSpring.apply(f64::from(i) / 100.0))
            .fold(0.0_f64, f64::max);
        assert!(peak > 1.0 && peak < 1.03, "peak {peak}");
    }

    #[test]
    fn power_and_bezier_curves_follow_the_wpf_modes() {
        assert!(close(Ease::QuadIn.apply(0.5), 0.25));
        assert!(close(Ease::CubicIn.apply(0.5), 0.125));
        assert!(close(Ease::PowerOut(3.0).apply(0.5), 0.875));
        assert!(close(Ease::QuadInOut.apply(0.25), 0.125));
        assert!(APPLE_OUT.apply(0.2) > 0.2, "ease-out is front-loaded");
    }

    #[test]
    fn shared_ease_outs_rise_monotonically_without_overshoot() {
        for ease in [APPLE_OUT, TRAY_OUT] {
            let mut last = 0.0;
            for i in 1..=100 {
                let v = ease.apply(f64::from(i) / 100.0);
                assert!(v >= last - 1e-9 && v <= 1.0 + 1e-9, "{ease:?} at {i}: {v}");
                last = v;
            }
        }
    }

    #[test]
    fn delayed_play_holds_the_start_value() {
        let mut motion = Motion::at(0.0);
        motion.play(100.0, Anim::new(4.0, 0.0, 300.0, APPLE_OUT).delayed(50.0));
        assert!(close(motion.value(120.0), 4.0));
        assert!(motion.value(200.0) < 4.0);
        assert!(close(motion.value(450.0), 0.0));
        assert!(motion.done(450.0));
        assert!(!motion.done(449.0));
    }

    #[test]
    fn zero_duration_retarget_jumps_immediately() {
        let mut motion = Motion::at(0.0);
        motion.retarget(10.0, 7.0, (0.0, Ease::Linear));
        assert!(close(motion.value(10.0), 7.0));
    }
}
