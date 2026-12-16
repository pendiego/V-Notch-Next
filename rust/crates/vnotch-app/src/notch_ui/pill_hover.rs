//! The folded music pill's two extra states: the thumbnail hover (`AnimateThumbnailHover`) and the clipboard-copy
//! peek (`PlayClipboardPeek`, `ShowClipboardCopiedState`). Pure timelines; the shell feeds the pointer and the
//! copy event, the pill reads the [`Look`].

use crate::easing::{Ease, Motion};

/// The pill grows to its hover size over 500 ms on `_easeExpOut6` and back over 350 ms on quad-out.
const GROW_IN: (f64, Ease) = (500.0, Ease::ExpOut(6.0));
const GROW_OUT: (f64, Ease) = (350.0, Ease::QuadOut);
/// The artwork scales on `_easeThumbSpring` in, `_easeExpOut6` out.
const THUMB_IN: (f64, Ease) = (500.0, Ease::Spring);
const THUMB_OUT: (f64, Ease) = (350.0, Ease::ExpOut(6.0));
/// The title fades in over 200 ms (quad-out), out over 240 ms (power-out 3).
const INFO_IN: (f64, Ease) = (200.0, Ease::QuadOut);
const INFO_OUT: (f64, Ease) = (240.0, Ease::PowerOut(3.0));

/// `HoverGlow` fades to 0.35 over 200 ms (quad-out) while the pointer rests on the pill.
const GLOW: f64 = 0.35;
const GLOW_MS: f64 = 200.0;

/// How far the pill grows on hover, in DIPs (width, height), and how much the artwork scales.
const GROW: (f64, f64) = (32.0, 36.0);
const GROW_ISLAND: (f64, f64) = (24.0, 22.0);
const SCALE: f64 = 0.5;
const SCALE_ISLAND: f64 = 0.28;

/// The "Copied" text stays 1600 ms (`revertTimer`), then reverts.
const PEEK_HOLD_MS: f64 = 1600.0;
/// The text's slide-in distance, in DIPs.
const TEXT_SLIDE: f64 = 8.0;
const TEXT_FADE_MS: f64 = 250.0;
const TEXT_SLIDE_MS: f64 = 350.0;
const THUMB_OUT_MS: f64 = 150.0;
const THUMB_BACK_MS: f64 = 200.0;

/// What the pill draws this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look {
    /// DIPs the pill is wider and taller than at rest.
    pub grow: (f32, f32),
    /// The artwork's scale, `1` at rest.
    pub thumb_scale: f32,
    /// Opacity of the artwork (the peek hides it).
    pub thumb_alpha: f32,
    /// Opacity of the title shown under the artwork.
    pub info: f32,
    /// Opacity and x shift of "Copied".
    pub text_alpha: f32,
    pub text_dx: f32,
    /// The visualizer shows its check mark.
    pub copied: bool,
}

impl Look {
    pub(crate) const REST: Self = Self {
        grow: (0.0, 0.0),
        thumb_scale: 1.0,
        thumb_alpha: 1.0,
        info: 0.0,
        text_alpha: 0.0,
        text_dx: 0.0,
        copied: false,
    };
}

/// The hover growth and the copy peek.
#[derive(Debug)]
pub(crate) struct Fx {
    on: bool,
    grow: Motion,
    thumb: Motion,
    info: Motion,
    glow: Motion,
    glow_on: bool,
    peek: Option<f64>,
}

impl Default for Fx {
    fn default() -> Self {
        Self {
            on: false,
            grow: Motion::at(0.0),
            thumb: Motion::at(0.0),
            info: Motion::at(0.0),
            glow: Motion::at(0.0),
            glow_on: false,
            peek: None,
        }
    }
}

impl Fx {
    /// Whether the pointer rests on the artwork (the pill is grown or growing).
    pub(crate) const fn hovered(&self) -> bool {
        self.on
    }

    /// Whether the copy peek shows.
    pub(crate) const fn peeking(&self) -> bool {
        self.peek.is_some()
    }

    /// The pointer enters or leaves the artwork's zone.
    pub(crate) fn set_hover(&mut self, on: bool, now: f64) {
        if self.on == on {
            return;
        }
        self.on = on;
        let to = f64::from(on);
        self.grow.retarget(now, to, if on { GROW_IN } else { GROW_OUT });
        self.thumb.retarget(now, to, if on { THUMB_IN } else { THUMB_OUT });
        self.info.retarget(now, to, if on { INFO_IN } else { INFO_OUT });
    }

    /// The pointer rests on (or leaves) the pill: the glow follows.
    pub(crate) fn set_glow(&mut self, on: bool, now: f64) {
        if self.glow_on != on {
            self.glow_on = on;
            self.glow.retarget(now, f64::from(on), (GLOW_MS, Ease::QuadOut));
        }
    }

    /// Opacity of `HoverGlow` at `now`.
    #[allow(clippy::cast_possible_truncation, reason = "an opacity fits in f32")]
    pub(crate) fn glow(&self, now: f64) -> f32 {
        (GLOW * self.glow.value(now)) as f32
    }

    /// A copy was saved: the "Copied" text shows (a held hover ends at once, `ExitCompactThumbnailHoverForSlot`).
    pub(crate) fn peek(&mut self, now: f64) {
        self.on = false;
        self.grow.set(0.0);
        self.thumb.set(0.0);
        self.info.set(0.0);
        self.peek = Some(now);
    }

    /// The peek ends at once (the notch opened or the music went away).
    pub(crate) fn cancel_peek(&mut self) {
        self.peek = None;
    }

    /// Whether anything moves at `now`.
    pub(crate) fn animating(&mut self, now: f64) -> bool {
        if self.peek.is_some_and(|at| now - at >= PEEK_HOLD_MS + TEXT_SLIDE_MS) {
            self.peek = None;
        }
        self.peek.is_some()
            || !(self.grow.done(now)
                && self.thumb.done(now)
                && self.info.done(now)
                && self.glow.done(now))
    }

    /// The look at `now`.
    #[allow(clippy::cast_possible_truncation, reason = "DIPs and ratios fit in f32")]
    pub(crate) fn look(&self, now: f64, island: bool) -> Look {
        let ((gw, gh), scale) = if island { (GROW_ISLAND, SCALE_ISLAND) } else { (GROW, SCALE) };
        let grow = self.grow.value(now);
        let mut look = Look {
            grow: ((gw * grow) as f32, (gh * grow) as f32),
            thumb_scale: (1.0 + scale * self.thumb.value(now)) as f32,
            info: self.info.value(now).clamp(0.0, 1.0) as f32,
            ..Look::REST
        };
        if let Some(at) = self.peek {
            let e = now - at;
            let out = e - PEEK_HOLD_MS;
            let q = |ms: f64, t: f64| Ease::QuadOut.apply(t / ms);
            let slide = |t: f64| Ease::ExpOut(6.0).apply(t / TEXT_SLIDE_MS);
            if out < 0.0 {
                look.text_alpha = q(TEXT_FADE_MS, e) as f32;
                look.text_dx = (-TEXT_SLIDE * (1.0 - slide(e))) as f32;
                look.thumb_alpha = (1.0 - q(THUMB_OUT_MS, e)) as f32;
                look.copied = true;
            } else {
                look.text_alpha = (1.0 - q(TEXT_FADE_MS, out)) as f32;
                look.text_dx = (-TEXT_SLIDE * slide(out)) as f32;
                look.thumb_alpha = q(THUMB_BACK_MS, out) as f32;
            }
        }
        look
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_peek_shows_the_text_then_hands_the_artwork_back() {
        let mut fx = Fx::default();
        fx.peek(0.0);
        let mid = fx.look(800.0, false);
        assert!(mid.copied && mid.text_alpha > 0.99 && mid.thumb_alpha < 0.01);
        let end = fx.look(PEEK_HOLD_MS + 400.0, false);
        assert!(!end.copied && end.text_alpha < 0.01 && end.thumb_alpha > 0.99);
        assert!(!fx.animating(PEEK_HOLD_MS + 400.0));
    }

    #[test]
    fn hover_grows_the_pill_and_scales_the_artwork() {
        let mut fx = Fx::default();
        fx.set_hover(true, 0.0);
        let at = fx.look(2000.0, false);
        assert!((at.grow.0 - 32.0).abs() < 0.1 && (at.grow.1 - 36.0).abs() < 0.1);
        assert!((at.thumb_scale - 1.5).abs() < 0.05);
        assert!((fx.look(2000.0, true).thumb_scale - 1.28).abs() < 0.05);
    }
}
