//! Timeline and geometry of the countdown-complete overlay on the collapsed pill, from the C#
//! `ShowCountdownCompletionOnPill`: the notch shrinks to the pill, the overlay drops in, the flashing
//! "00:00" and the restart and dismiss buttons pop in one after another, and the buttons swing under
//! the pointer. Pure, so it can be unit-tested on any host.

use crate::easing::{Anim, Ease, Motion, ping_pong};

/// Time from the completion to the overlay's entrance: the C# notch first resizes to the pill over
/// 420 ms.
pub const ENTRANCE_DELAY: f64 = 420.0;
/// Left edge of the "00:00" text in the pill.
pub const TEXT_LEFT: f32 = 14.0;
/// Size of each button's hit box.
pub const BUTTON: f32 = 24.0;
/// Distance of the dismiss button's center from the pill's right edge.
pub const DISMISS_FROM_RIGHT: f32 = 22.0;
/// Distance of the restart button's center from the pill's right edge.
pub const RESTART_FROM_RIGHT: f32 = 48.0;

const PART_FADE: Anim = Anim::new(0.0, 1.0, 360.0, Ease::QuadOut);
const PART_DROP: Anim = Anim::new(0.0, 1.0, 360.0, Ease::ExpOut(6.0));
const PART_GROW: Anim = Anim::new(0.0, 1.0, 420.0, Ease::Spring);
const FLASH_HALF_MS: f64 = 500.0;
const OUT: Ease = Ease::QuadIn;

/// One of the overlay's two buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// Restart the countdown and open the Timer page.
    Restart,
    /// Dismiss the overlay and keep the notch collapsed.
    Dismiss,
}

/// A part of the overlay that pops in on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The flashing "00:00".
    Text,
    /// The restart button.
    Restart,
    /// The dismiss button.
    Dismiss,
}

impl Part {
    /// Entrance delay and starting scale (C# `AnimateCountdownCompleteElement`).
    const fn entrance(self) -> (f64, f64) {
        match self {
            Self::Text => (0.0, 0.82),
            Self::Restart => (55.0, 0.68),
            Self::Dismiss => (105.0, 0.68),
        }
    }

    /// Exit delay and rise (C# `AnimateCountdownCompleteElementsFadeOut`).
    const fn exit(self) -> (f64, f64) {
        match self {
            Self::Text => (0.0, 8.0),
            Self::Restart | Self::Dismiss => (30.0, 6.0),
        }
    }
}

/// How the overlay leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// The countdown restarted: the notch opens to the Timer page while the overlay slides away.
    Restart,
    /// The overlay was dismissed: its parts fade, then the overlay.
    Dismiss,
}

/// Opacity, vertical offset (DIPs) and scale of something drawn in the overlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// Opacity, `0..=1`.
    pub alpha: f32,
    /// Vertical offset in DIPs.
    pub dy: f32,
    /// Uniform scale.
    pub scale: f32,
}

#[derive(Debug, Clone, Copy)]
struct ButtonMotion {
    scale: Motion,
    angle: Motion,
}

impl ButtonMotion {
    const REST: Self = Self {
        scale: Motion::at(1.0),
        angle: Motion::at(0.0),
    };
}

/// The overlay's state from the moment the countdown completed.
#[derive(Debug, Clone, Copy)]
pub struct Overlay {
    shown: f64,
    exit: Option<(f64, Exit)>,
    buttons: [ButtonMotion; 2],
    hovered: Option<Button>,
}

fn anim(start: f64, span: (f64, f64), motion: Anim) -> Motion {
    let mut a = Motion::at(span.0);
    a.run(start, span, motion);
    a
}

impl Overlay {
    /// The overlay of a countdown that completed at `now` (milliseconds).
    #[must_use]
    pub const fn new(now: f64) -> Self {
        Self {
            shown: now + ENTRANCE_DELAY,
            exit: None,
            buttons: [ButtonMotion::REST; 2],
            hovered: None,
        }
    }

    /// Starts leaving at `now`; a second call keeps the first exit.
    pub fn leave(&mut self, now: f64, exit: Exit) {
        if self.exit.is_none() {
            self.exit = Some((now, exit));
        }
    }

    /// Whether the overlay is leaving.
    #[must_use]
    pub const fn leaving(&self) -> bool {
        self.exit.is_some()
    }

    /// Whether the overlay has fully left at `now`.
    #[must_use]
    pub fn finished(&self, now: f64) -> bool {
        self.exit.is_some_and(|(at, exit)| {
            let length = match exit {
                Exit::Restart => 220.0,
                Exit::Dismiss => 300.0,
            };
            now >= at + length
        })
    }

    /// The whole overlay: it fades in and drops 10 DIPs on entrance, and fades out sliding 18 DIPs
    /// down on exit.
    #[must_use]
    pub fn overlay(&self, now: f64) -> Look {
        let alpha = anim(
            self.shown,
            (0.0, 1.0),
            Anim::new(0.0, 1.0, 220.0, Ease::QuadOut),
        )
        .value(now);
        let dy = anim(
            self.shown,
            (-10.0, 0.0),
            Anim::new(0.0, 1.0, 300.0, Ease::ExpOut(6.0)),
        )
        .value(now);
        let Some((at, exit)) = self.exit else {
            return look(alpha, dy, 1.0);
        };
        let delay = if exit == Exit::Dismiss { 80.0 } else { 0.0 };
        let out = Anim::new(0.0, 1.0, 220.0, OUT).delayed(delay);
        let from = self.overlay_entrance(at);
        let alpha = anim(at, (f64::from(from.alpha), 0.0), out).value(now);
        let dy = anim(at, (f64::from(from.dy), f64::from(from.dy) + 18.0), out).value(now);
        look(alpha, dy, 1.0)
    }

    fn overlay_entrance(&self, now: f64) -> Look {
        Self {
            exit: None,
            ..*self
        }
        .overlay(now)
    }

    /// Opacity of the black surface under the parts.
    #[must_use]
    pub fn surface(&self, now: f64) -> f32 {
        let entrance = anim(
            self.shown,
            (0.0, 1.0),
            Anim::new(0.0, 1.0, 180.0, Ease::QuadOut),
        );
        match self.exit {
            Some((at, Exit::Dismiss)) => {
                let from = entrance.value(at);
                anim(
                    at,
                    (from, 0.0),
                    Anim::new(0.0, 1.0, 180.0, OUT).delayed(50.0),
                )
                .value(now) as f32
            }
            _ => entrance.value(now) as f32,
        }
    }

    /// One part's look at `now`.
    #[must_use]
    pub fn part(&self, part: Part, now: f64) -> Look {
        match self.exit {
            Some((at, Exit::Dismiss)) => {
                let from = self.entering(part, at);
                let (delay, rise) = part.exit();
                let out = Anim::new(0.0, 1.0, 160.0, OUT).delayed(delay);
                let alpha = anim(at, (f64::from(from.alpha), 0.0), out).value(now);
                let dy = anim(at, (f64::from(from.dy), f64::from(from.dy) - rise), out).value(now);
                look(alpha, dy, from.scale.into())
            }
            Some((_, Exit::Restart)) if part == Part::Text => Look {
                alpha: 1.0,
                ..self.entering(part, now)
            },
            _ => self.entering(part, now),
        }
    }

    /// A part during the entrance; the text flashes between full and 20 % opacity once it is in.
    fn entering(&self, part: Part, now: f64) -> Look {
        let (delay, from_scale) = part.entrance();
        let begin = self.shown + delay;
        let mut alpha = anim(begin, (0.0, 1.0), PART_FADE).value(now);
        if part == Part::Text && now >= begin + PART_FADE.duration_ms {
            alpha = ping_pong(now - begin - PART_FADE.duration_ms, FLASH_HALF_MS, 1.0, 0.2);
        }
        let dy = anim(begin, (-10.0, 0.0), PART_DROP).value(now);
        let scale = anim(begin, (from_scale, 1.0), PART_GROW).value(now);
        look(alpha, dy, scale)
    }

    /// A button's hover/press scale and rotation (degrees, clockwise).
    #[must_use]
    pub fn button(&self, button: Button, now: f64) -> (f32, f32) {
        let motion = self.buttons[button as usize];
        (
            motion.scale.value(now) as f32,
            motion.angle.value(now) as f32,
        )
    }

    /// The button under the pointer changed to `button` (C# `CountdownRestartButton_MouseEnter` and
    /// friends).
    pub fn hover(&mut self, button: Option<Button>, now: f64) {
        let before = std::mem::replace(&mut self.hovered, button);
        if before == button {
            return;
        }
        if let Some(old) = before {
            self.swing(old, (1.0, 0.0, 260.0), now);
        }
        if let Some(new) = button.filter(|_| self.exit.is_none()) {
            let angle = if new == Button::Restart { -32.0 } else { 90.0 };
            self.swing(new, (1.18, angle, 280.0), now);
        }
    }

    /// The button the pointer is over.
    #[must_use]
    pub const fn hovered(&self) -> Option<Button> {
        self.hovered
    }

    /// The mouse went down on `button`.
    pub fn press(&mut self, button: Button, now: f64) {
        let angle = if button == Button::Restart {
            -64.0
        } else {
            90.0
        };
        self.swing(button, (0.88, angle, 110.0), now);
    }

    /// The mouse came up on `button`.
    pub fn release(&mut self, button: Button, now: f64) {
        let (angle, ms) = if button == Button::Restart {
            (-180.0, 240.0)
        } else {
            (90.0, 200.0)
        };
        self.swing(button, (1.12, angle, ms), now);
    }

    /// C# `AnimateCountdownActionButton`: scale on the soft spring, rotation 60 ms longer.
    fn swing(&mut self, button: Button, (scale, angle, ms): (f64, f64, f64), now: f64) {
        let motion = &mut self.buttons[button as usize];
        motion
            .scale
            .to(now, scale, Anim::new(0.0, 1.0, ms, Ease::Spring));
        motion.angle.to(
            now,
            angle,
            Anim::new(0.0, 1.0, ms + 60.0, Ease::ExpOut(6.0)),
        );
    }

    /// Whether anything but the endless flash is still moving at `now`.
    #[must_use]
    pub fn busy(&self, now: f64) -> bool {
        let entrance_end = self.shown + Part::Dismiss.entrance().0 + PART_GROW.duration_ms;
        now < entrance_end
            || self.exit.is_some_and(|_| !self.finished(now))
            || self
                .buttons
                .iter()
                .any(|b| !b.scale.done(now) || !b.angle.done(now))
    }
}

fn look(alpha: f64, dy: f64, scale: f64) -> Look {
    Look {
        alpha: alpha.clamp(0.0, 1.0) as f32,
        dy: dy as f32,
        scale: scale as f32,
    }
}

/// Center of `button` in a pill `width` wide and `height` tall (DIPs from its top-left).
#[must_use]
pub fn button_center(button: Button, (width, height): (f32, f32)) -> (f32, f32) {
    let from_right = match button {
        Button::Restart => RESTART_FROM_RIGHT,
        Button::Dismiss => DISMISS_FROM_RIGHT,
    };
    (width - from_right, height / 2.0)
}

/// The button under `(x, y)` in a pill of `size`.
#[must_use]
pub fn button_at(x: f32, y: f32, size: (f32, f32)) -> Option<Button> {
    [Button::Restart, Button::Dismiss].into_iter().find(|&b| {
        let (cx, cy) = button_center(b, size);
        (x - cx).abs() <= BUTTON / 2.0 && (y - cy).abs() <= BUTTON / 2.0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_pop_in_one_after_another_after_the_resize() {
        let overlay = Overlay::new(0.0);
        let at = ENTRANCE_DELAY + 50.0;
        assert!(overlay.part(Part::Text, at).alpha > 0.0);
        assert!(overlay.part(Part::Restart, at).alpha.abs() < f32::EPSILON);
        assert!(
            overlay
                .part(Part::Dismiss, ENTRANCE_DELAY + 100.0)
                .alpha
                .abs()
                < f32::EPSILON
        );
        assert!(overlay.overlay(ENTRANCE_DELAY - 1.0).alpha.abs() < f32::EPSILON);
        let settled = overlay.part(Part::Dismiss, ENTRANCE_DELAY + 1_000.0);
        assert!((settled.alpha - 1.0).abs() < 1e-3 && settled.dy.abs() < 1e-3);
    }

    #[test]
    fn the_text_flashes_once_it_is_in() {
        let overlay = Overlay::new(0.0);
        let flash_start = ENTRANCE_DELAY + 360.0;
        assert!((overlay.part(Part::Text, flash_start).alpha - 1.0).abs() < 1e-3);
        assert!((overlay.part(Part::Text, flash_start + 500.0).alpha - 0.2).abs() < 1e-3);
        assert!(!overlay.busy(flash_start + 2_000.0));
    }

    #[test]
    fn dismiss_fades_the_parts_then_the_overlay() {
        let mut overlay = Overlay::new(0.0);
        let at = ENTRANCE_DELAY + 1_000.0;
        overlay.leave(at, Exit::Dismiss);
        assert!(overlay.leaving());
        assert!((overlay.overlay(at + 60.0).alpha - 1.0).abs() < 1e-3);
        assert!(overlay.part(Part::Text, at + 160.0).alpha.abs() < 1e-3);
        assert!(!overlay.finished(at + 299.0));
        assert!(overlay.finished(at + 300.0));
        assert!(overlay.overlay(at + 300.0).alpha.abs() < 1e-3);
    }

    #[test]
    fn restart_stops_the_flash_and_slides_the_overlay_away() {
        let mut overlay = Overlay::new(0.0);
        let at = ENTRANCE_DELAY + 860.0;
        overlay.leave(at, Exit::Restart);
        assert!((overlay.part(Part::Text, at + 10.0).alpha - 1.0).abs() < 1e-3);
        assert!((overlay.overlay(at + 220.0).dy - 18.0).abs() < 1e-3);
        assert!(overlay.finished(at + 220.0));
    }

    #[test]
    fn buttons_swing_on_hover_and_settle_back() {
        let mut overlay = Overlay::new(0.0);
        overlay.hover(Some(Button::Dismiss), 0.0);
        let (scale, angle) = overlay.button(Button::Dismiss, 1_000.0);
        assert!((scale - 1.18).abs() < 1e-3 && (angle - 90.0).abs() < 1e-3);
        overlay.hover(None, 1_000.0);
        let (scale, angle) = overlay.button(Button::Dismiss, 2_000.0);
        assert!((scale - 1.0).abs() < 1e-3 && angle.abs() < 1e-3);
    }

    #[test]
    fn buttons_are_found_from_the_right_edge() {
        let size = (200.0, 32.0);
        assert_eq!(button_at(178.0, 16.0, size), Some(Button::Dismiss));
        assert_eq!(button_at(152.0, 16.0, size), Some(Button::Restart));
        assert_eq!(button_at(40.0, 16.0, size), None);
    }
}
