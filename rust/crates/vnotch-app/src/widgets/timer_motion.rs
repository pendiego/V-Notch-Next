//! Anim of the Timer page's countdown panel, from the C# `CountdownView` and `CountdownPresenter`:
//! button press squish, the digits/editor swap, the rejected-entry shake, colour tweens, and the
//! press-and-hold repeat of the step buttons. Pure, so it can be unit-tested on any host.

use crate::easing::{Anim, Ease, Motion, keyframes};

/// An ARGB colour as `[a, r, g, b]` channels.
pub type Argb = [u8; 4];

/// Panel border at rest (`_countdownBorderIdleColor`).
pub const BORDER_IDLE: Argb = [0x22, 0xFF, 0xFF, 0xFF];
/// Panel border while typing a custom time.
pub const BORDER_EDITING: Argb = [0x8C, 0xFF, 0x8C, 0x00];
/// Panel border flash on a rejected entry.
pub const BORDER_ERROR: Argb = [0xB4, 0xFF, 0x45, 0x3A];
/// Panel border flash after a step or reset (`_borderFlashColor`).
pub const BORDER_FLASH: Argb = [0x70, 0xFF, 0x8C, 0x00];
/// Digits at rest.
pub const DIGITS_REST: Argb = [0xFF, 0xFF, 0xFF, 0xFF];

/// A colour moving between two colours, optionally followed by a second leg (a flash that returns).
#[derive(Debug, Clone, Copy)]
pub struct Tint {
    from: Argb,
    to: Argb,
    anim: Motion,
    then: Option<(Argb, Anim)>,
}

fn mix(from: Argb, to: Argb, t: f64) -> Argb {
    let mut out = [0; 4];
    for (o, (a, b)) in out.iter_mut().zip(from.iter().zip(to)) {
        *o = (f64::from(*a) + (f64::from(b) - f64::from(*a)) * t).round() as u8;
    }
    out
}

impl Tint {
    /// A colour resting at `color`.
    #[must_use]
    pub const fn rest(color: Argb) -> Self {
        Self {
            from: color,
            to: color,
            anim: Motion::at(1.0),
            then: None,
        }
    }

    /// The colour at `now`.
    #[must_use]
    pub fn at(&self, now: f64) -> Argb {
        let first_end = self.anim.done(now);
        match self.then {
            Some((target, motion)) if first_end => {
                let mut second = Motion::at(0.0);
                second.run(self.end_of_first(), (0.0, 1.0), motion);
                mix(self.to, target, second.value(now))
            }
            _ => mix(self.from, self.to, self.anim.value(now)),
        }
    }

    fn end_of_first(&self) -> f64 {
        self.anim.end()
    }

    /// Moves from the colour at `now` to `to` (a WPF `ColorAnimation` with only `To`).
    pub fn to(&mut self, now: f64, to: Argb, motion: Anim) {
        let from = self.at(now);
        let mut anim = Motion::at(0.0);
        anim.run(now, (0.0, 1.0), motion);
        *self = Self {
            from,
            to,
            anim,
            then: None,
        };
    }

    /// Goes to `peak` over `first`, then to `back` over `second`.
    pub fn flash(&mut self, now: f64, (peak, first): (Argb, Anim), (back, second): (Argb, Anim)) {
        self.to(now, peak, first);
        self.then = Some((back, second));
    }

    /// Whether the colour is still changing.
    #[must_use]
    pub fn busy(&self, now: f64) -> bool {
        !self.anim.done(now)
            || self.then.is_some_and(|(_, motion)| {
                now < self.end_of_first() + motion.begin_ms + motion.duration_ms
            })
    }
}

/// Scale of a pressed timer button `elapsed` ms after the press: squish to 0.82 over 80 ms, then
/// spring back over 250 ms (C# `ButtonFeedback.PlayButtonPressAnimation`).
#[must_use]
pub fn press_scale(elapsed: f64) -> f64 {
    if elapsed < 0.0 {
        return 1.0;
    }
    if elapsed < 80.0 {
        return 1.0 - 0.18 * Ease::QuadIn.apply(elapsed / 80.0);
    }
    0.82 + 0.18 * Ease::Spring.apply((elapsed - 80.0) / 250.0)
}

/// Horizontal offset of the editor `elapsed` ms into the rejected-entry shake.
#[must_use]
pub fn shake_offset(elapsed: f64) -> f64 {
    const OUT: Ease = Ease::QuadOut;
    const FRAMES: [(f64, f64, Ease); 5] = [
        (60.0, -8.0, OUT),
        (140.0, 7.0, OUT),
        (220.0, -4.0, OUT),
        (300.0, 2.0, OUT),
        (380.0, 0.0, OUT),
    ];
    keyframes(0.0, &FRAMES, elapsed)
}

/// Opacity, rise (DIPs) and scale of the digits and the editor while one replaces the other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwapLook {
    /// Opacity, `0..=1`.
    pub alpha: f64,
    /// Vertical offset in DIPs.
    pub dy: f64,
    /// Uniform scale.
    pub scale: f64,
}

const SWAP_OUT: Anim = Anim::new(0.0, 1.0, 110.0, Ease::QuadIn);
const SWAP_FADE_IN: Anim = Anim::new(0.0, 1.0, 200.0, Ease::QuadOut).delayed(50.0);
const SWAP_DROP_IN: Anim = Anim::new(0.0, 1.0, 360.0, Ease::ExpOut(6.0)).delayed(50.0);
const SWAP_GROW_IN: Anim = Anim::new(0.0, 1.0, 360.0, Ease::Spring).delayed(50.0);

fn run(start: f64, span: (f64, f64), motion: Anim, now: f64) -> f64 {
    let mut anim = Motion::at(span.0);
    anim.run(start, span, motion);
    anim.value(now)
}

/// The element leaving the well `start` ms ago: the digits rise 11 DIPs and shrink to 0.94; the
/// editor drops 12 DIPs and shrinks to 0.97 (`rise` and `shrink` pick which).
#[must_use]
pub fn swap_out(start: f64, now: f64, (rise, shrink): (f64, f64)) -> SwapLook {
    SwapLook {
        alpha: run(start, (1.0, 0.0), SWAP_OUT, now),
        dy: run(start, (0.0, rise), SWAP_OUT, now),
        scale: run(start, (1.0, shrink), SWAP_OUT, now),
    }
}

/// The element entering the well `start` ms ago, from `rise` DIPs off and `shrink` scale.
#[must_use]
pub fn swap_in(start: f64, now: f64, (rise, shrink): (f64, f64)) -> SwapLook {
    SwapLook {
        alpha: run(start, (0.0, 1.0), SWAP_FADE_IN, now),
        dy: run(start, (rise, 0.0), SWAP_DROP_IN, now),
        scale: run(start, (shrink, 1.0), SWAP_GROW_IN, now),
    }
}

/// How long the swap moves.
pub const SWAP_MS: f64 = 50.0 + 360.0 + 80.0;

/// Press-and-hold repeat of a step button: the first repeat 400 ms after the press, then every 400 ms,
/// every 80 ms from the fourth (C# `CountdownPresenter.StartRepeat`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Repeat {
    next: f64,
    count: u32,
}

impl Repeat {
    /// A hold that began at `now`.
    #[must_use]
    pub const fn new(now: f64) -> Self {
        Self {
            next: now + 400.0,
            count: 0,
        }
    }

    /// How many steps are due by `now`; advances the schedule past them.
    pub fn due(&mut self, now: f64) -> u32 {
        let mut steps = 0;
        while now >= self.next {
            self.count += 1;
            steps += 1;
            let interval = if self.count >= 4 { 80.0 } else { 400.0 };
            self.next += interval;
        }
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flash_goes_to_its_peak_and_returns() {
        let mut tint = Tint::rest(BORDER_IDLE);
        tint.flash(
            0.0,
            (BORDER_FLASH, Anim::new(0.0, 1.0, 70.0, Ease::QuadOut)),
            (BORDER_IDLE, Anim::new(0.0, 1.0, 200.0, Ease::QuadOut)),
        );
        assert_eq!(tint.at(70.0), BORDER_FLASH);
        assert!(tint.busy(100.0));
        assert_eq!(tint.at(270.0), BORDER_IDLE);
        assert!(!tint.busy(271.0));
    }

    #[test]
    fn a_retarget_starts_from_the_current_colour() {
        let mut tint = Tint::rest([0, 0, 0, 0]);
        tint.to(
            0.0,
            [200, 200, 200, 200],
            Anim::new(0.0, 1.0, 100.0, Ease::Linear),
        );
        tint.to(50.0, [0, 0, 0, 0], Anim::new(0.0, 1.0, 100.0, Ease::Linear));
        assert_eq!(tint.at(50.0), [100, 100, 100, 100]);
        assert_eq!(tint.at(100.0), [50, 50, 50, 50]);
    }

    #[test]
    fn press_squishes_then_springs_back() {
        assert!((press_scale(0.0) - 1.0).abs() < 1e-9);
        assert!((press_scale(80.0) - 0.82).abs() < 1e-9);
        assert!((press_scale(330.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn shake_ends_where_it_started() {
        assert!((shake_offset(60.0) + 8.0).abs() < 1e-9);
        assert!(shake_offset(400.0).abs() < 1e-9);
    }

    #[test]
    fn swap_hands_the_well_from_one_element_to_the_other() {
        let out = swap_out(0.0, 110.0, (-11.0, 0.94));
        assert!(out.alpha.abs() < 1e-9 && (out.dy + 11.0).abs() < 1e-9);
        let entering = swap_in(0.0, 50.0, (12.0, 0.97));
        assert!(entering.alpha.abs() < 1e-9 && (entering.dy - 12.0).abs() < 1e-9);
        let settled = swap_in(0.0, SWAP_MS, (12.0, 0.97));
        assert!((settled.alpha - 1.0).abs() < 1e-9 && settled.dy.abs() < 1e-9);
    }

    #[test]
    fn holding_a_step_repeats_and_accelerates() {
        let mut repeat = Repeat::new(0.0);
        assert_eq!(repeat.due(399.0), 0);
        assert_eq!(repeat.due(400.0), 1);
        assert_eq!(repeat.due(1_200.0), 2);
        assert_eq!(repeat.due(1_600.0), 1);
        assert_eq!(repeat.due(1_680.0), 1);
        assert_eq!(repeat.due(1_840.0), 2);
    }
}
