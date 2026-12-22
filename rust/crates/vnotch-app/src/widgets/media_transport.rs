//! The previous / play-pause / next buttons of the Media page (`MediaControls` in `MediaPlaybackView.xaml`):
//! hover growth, the press squish and bounce, the arrows sliding on a skip, and the play/pause glyph morph.

use std::cell::{Cell, RefCell};

#[cfg(not(windows))]
use crate::media_feed::TransportAction;
#[cfg(windows)]
use vnotch_rust::sys::m10::smtc::TransportAction;

use crate::easing::{Anim, Ease, Motion, keyframes, now_ms};
use crate::theme;

/// Vertical centre of the buttons and the time labels that flank them (the disc's bottom meets the cover's at y 136).
pub(crate) const ROW_Y: f32 = 122.0;
/// Horizontal centres of previous, play/pause and next on the 196-DIP text column (x 128..324).
pub(crate) const CENTERS: [f32; 3] = [186.0, 226.0, 266.0];
/// The play/pause disc: a white circle of `DISC` diameter, inside the `PLAY_HIT` pointer box.
const DISC: f32 = 28.0;
const ARROW_BOX: f32 = 16.0;
const ARROW_CANVAS: f32 = 256.0;
/// Distance the skip arrows slide, in canvas units.
const SKIP_SLIDE: f32 = 110.0;
const SKIP_MS: f64 = 250.0;
/// The play/pause `Viewbox` (C# 12.8 × 13) scaled to an 11 DIP glyph for the 28 DIP disc.
const GLYPH_BOX: (f32, f32) = (10.83, 11.0);
const GLYPH_CANVAS: f32 = 46.0;
const PLAY_SIZE: (f32, f32) = (48.0, 45.975);
const PAUSE_SIZE: (f32, f32) = (48.0, 45.812);
/// Duration in milliseconds and curve of an animation.
type Timing = (f64, Ease);
const MORPH: Timing = (180.0, Ease::QuadInOut);
const HOVER_IN: Timing = (150.0, Ease::QuadOut);
const HOVER_OUT: Timing = (200.0, Ease::QuadOut);
const HOVER_SCALE: f64 = 1.18;
/// `_easeHapticBounce`: the default damped spring.
const HAPTIC_BOUNCE: Ease = Ease::Spring;
/// The press squish and bounce back (`PlayButtonPressAnimation`): time, value and curve of each key.
const PRESS_FRAMES: [(f64, f64, Ease); 2] =
    [(80.0, 0.82, Ease::QuadIn), (330.0, 1.0, HAPTIC_BOUNCE)];

/// Which button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    /// Previous track.
    Previous,
    /// Play or pause.
    PlayPause,
    /// Next track.
    Next,
}

impl Button {
    const ALL: [Self; 3] = [Self::Previous, Self::PlayPause, Self::Next];

    const fn index(self) -> usize {
        match self {
            Self::Previous => 0,
            Self::PlayPause => 1,
            Self::Next => 2,
        }
    }

    /// The transport command the button sends.
    pub(crate) const fn action(self) -> TransportAction {
        match self {
            Self::Previous => TransportAction::Previous,
            Self::PlayPause => TransportAction::TogglePlayPause,
            Self::Next => TransportAction::Next,
        }
    }
}

/// The scale of one button: a hover animation or a press sequence.
#[derive(Debug, Clone)]
enum Scale {
    Hover(Motion),
    /// Start time of the press sequence.
    Press(f64),
}

impl Scale {
    fn value(&self, now: f64) -> f64 {
        match self {
            Self::Hover(motion) => motion.value(now),
            Self::Press(start) => keyframes(1.0, &PRESS_FRAMES, now - start),
        }
    }
}

/// One of the two glyphs of the play/pause button.
#[derive(Debug, Clone, Copy)]
struct Glyph {
    scale: Motion,
    opacity: Motion,
    /// The glyph is collapsed once this time passes (end of its fade-out).
    hidden_from: Option<f64>,
}

impl Glyph {
    const fn shown() -> Self {
        Self {
            scale: Motion::at(1.0),
            opacity: Motion::at(1.0),
            hidden_from: None,
        }
    }

    const fn hidden() -> Self {
        Self {
            hidden_from: Some(0.0),
            ..Self::shown()
        }
    }

    fn visible(&self, now: f64) -> bool {
        self.hidden_from.is_none_or(|t| now < t)
    }
}

/// How the controls group is drawn: opacity and blur from the progress-bar hover.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look {
    /// Group opacity.
    pub opacity: f32,
    /// Group blur radius in DIPs.
    pub blur: f32,
}

/// One skip arrow as the Slint Media page draws it: a clip square and the two copies that slide through it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ArrowView {
    /// Left, top and side of the clip square in DIPs, after the button's scale.
    pub clip: (f32, f32, f32),
    /// Horizontal offset in the clip (DIPs) and ink alpha (`0..=1`) of the two copies; the second is clear at rest.
    pub copies: [(f32, f32); 2],
}

/// One play/pause glyph as the Slint Media page draws it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GlyphView {
    /// Left, top, width and height in DIPs, after the button's scale.
    pub rect: (f32, f32, f32, f32),
    /// Opacity of the glyph's black ink, `0..=1`.
    pub opacity: f32,
}

/// The transport row at one moment, in page DIPs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TransportView {
    /// The previous and next arrows.
    pub arrows: [ArrowView; 2],
    /// The play/pause disc: left, top and diameter.
    pub disc: (f32, f32, f32),
    /// The pause glyph, when shown.
    pub pause: Option<GlyphView>,
    /// The play glyph, when shown.
    pub play: Option<GlyphView>,
    /// Whether any button still moves.
    pub animating: bool,
}

/// The three transport buttons.
pub(crate) struct Transport {
    scales: [RefCell<Scale>; 3],
    hovered: Cell<Option<Button>>,
    /// Start times of the previous and next arrow slides.
    skips: [Cell<Option<f64>>; 2],
    play: Cell<Glyph>,
    pause: Cell<Glyph>,
    presented: Cell<Option<bool>>,
}

impl Transport {
    /// Buttons at rest, showing the pause glyph like the XAML before the first playback state.
    pub(crate) fn new() -> Self {
        Self {
            scales: std::array::from_fn(|_| RefCell::new(Scale::Hover(Motion::at(1.0)))),
            hovered: Cell::new(None),
            skips: [Cell::new(None), Cell::new(None)],
            play: Cell::new(Glyph::hidden()),
            pause: Cell::new(Glyph::shown()),
            presented: Cell::new(None),
        }
    }

    /// The pointer left the page.
    pub(crate) fn leave(&self) -> bool {
        self.set_hovered(None)
    }

    pub(crate) fn set_hovered(&self, now_hovered: Option<Button>) -> bool {
        let before = self.hovered.replace(now_hovered);
        if before == now_hovered {
            return false;
        }
        let now = now_ms();
        if let Some(left) = before {
            self.retarget_hover(left, now, (1.0, HOVER_OUT));
        }
        if let Some(entered) = now_hovered {
            self.retarget_hover(entered, now, (HOVER_SCALE, HOVER_IN));
        }
        true
    }

    fn retarget_hover(&self, button: Button, now: f64, (to, timing): (f64, Timing)) {
        let mut scale = self.scales[button.index()].borrow_mut();
        let mut motion = Motion::at(scale.value(now));
        motion.retarget(now, to, timing);
        *scale = Scale::Hover(motion);
    }

    /// Plays the press feedback of `button` (C# `ButtonFeedback.PlayButtonPressAnimation` and the skip
    /// arrow slides).
    pub(crate) fn press(&self, button: Button) {
        let now = now_ms();
        *self.scales[button.index()].borrow_mut() = Scale::Press(now);
        match button {
            Button::Previous => self.skips[0].set(Some(now)),
            Button::Next => self.skips[1].set(Some(now)),
            Button::PlayPause => {}
        }
    }

    /// Shows the glyph for `playing`, morphing from the other one (C# `PresentPlayback`).
    pub(crate) fn present(&self, playing: bool) {
        if self.presented.replace(Some(playing)) == Some(playing) {
            return;
        }
        let (from, to) = if playing {
            (&self.play, &self.pause)
        } else {
            (&self.pause, &self.play)
        };
        let now = now_ms();
        let (from_glyph, to_glyph) = (from.get(), to.get());
        let from_opacity = if from_glyph.visible(now) {
            from_glyph.opacity.value(now)
        } else {
            0.0
        };
        let to_visible = to_glyph.visible(now);
        let to_opacity = if to_visible {
            to_glyph.opacity.value(now)
        } else {
            0.0
        };
        let to_scale = if to_visible {
            to_glyph.scale.value(now)
        } else {
            0.3
        };
        let mut out = Glyph::shown();
        out.scale.play(now, morph(from_glyph.scale.value(now), 0.3));
        out.opacity.play(now, morph(from_opacity, 0.0));
        out.hidden_from = Some(now + MORPH.0);
        let mut into = Glyph::shown();
        into.scale.play(now, morph(to_scale, 1.0));
        into.opacity.play(now, morph(to_opacity, 1.0));
        from.set(out);
        to.set(into);
    }

    /// The row's geometry and opacities at `now`, for a page drawn with Slint (the native [`Self::draw`] draws the
    /// same numbers).
    #[allow(
        clippy::too_many_lines,
        reason = "the arrows, the disc and both glyphs are one snapshot of the row"
    )]
    pub(crate) fn view(&self, now: f64) -> TransportView {
        let arrow = |button: Button| {
            let (slot, direction) = if button == Button::Next {
                (1, 1.0)
            } else {
                (0, -1.0)
            };
            let center = (CENTERS[button.index()], ROW_Y);
            let scale = self.scale_of(button, now);
            let zoom = Zoom { center, scale };
            let origin = (center.0 - ARROW_BOX / 2.0, center.1 - ARROW_BOX / 2.0);
            let (x, y) = zoom.point(origin);
            let unit = ARROW_BOX / ARROW_CANVAS;
            let ink = f32::from(theme::ink_dim().3) / 255.0;
            let progress = self.skips[slot]
                .get()
                .map(|t| (now - t) / SKIP_MS)
                .filter(|p| *p < 1.0);
            let copies = match progress {
                None => [(0.0, ink), (0.0, 0.0)],
                Some(p) => {
                    let eased = Ease::QuadOut.apply(p) as f32;
                    [
                        (
                            direction * SKIP_SLIDE * eased * unit * scale,
                            (1.0 - eased) * ink,
                        ),
                        (
                            -direction * SKIP_SLIDE * (1.0 - eased) * unit * scale,
                            eased * ink,
                        ),
                    ]
                }
            };
            ArrowView {
                clip: (x, y, ARROW_BOX * scale),
                copies,
            }
        };
        let center = (CENTERS[1], ROW_Y);
        let zoom = Zoom {
            center,
            scale: self.scale_of(Button::PlayPause, now),
        };
        let (dx, dy) = zoom.point((center.0 - DISC / 2.0, center.1 - DISC / 2.0));
        let glyph = |glyph: Glyph, size: (f32, f32)| {
            let opacity = glyph.opacity.value(now) as f32;
            if !glyph.visible(now) || opacity <= 0.0 {
                return None;
            }
            let rect = glyph_rect(center, size, glyph.scale.value(now) as f32);
            let (x, y) = zoom.point((rect.0, rect.1));
            Some(GlyphView {
                rect: (x, y, rect.2 * zoom.scale, rect.3 * zoom.scale),
                opacity: opacity.clamp(0.0, 1.0),
            })
        };
        let moving = |glyph: Glyph| !glyph.scale.done(now) || !glyph.opacity.done(now);
        let scales = Button::ALL.map(|b| match &*self.scales[b.index()].borrow() {
            Scale::Hover(motion) => !motion.done(now),
            Scale::Press(start) => now - start < PRESS_FRAMES[1].0,
        });
        let skipping = self
            .skips
            .iter()
            .any(|s| s.get().is_some_and(|t| now - t < SKIP_MS));
        TransportView {
            arrows: [arrow(Button::Previous), arrow(Button::Next)],
            disc: (dx, dy, DISC * zoom.scale),
            pause: glyph(self.pause.get(), PAUSE_SIZE),
            play: glyph(self.play.get(), PLAY_SIZE),
            animating: scales.into_iter().any(|m| m)
                || skipping
                || moving(self.pause.get())
                || moving(self.play.get()),
        }
    }

    fn scale_of(&self, button: Button, now: f64) -> f32 {
        self.scales[button.index()].borrow().value(now) as f32
    }
}

/// The glyph morph animation from `from` to `to`.
fn morph(from: f64, to: f64) -> Anim {
    Anim::new(from, to, MORPH.0, MORPH.1)
}

/// A button's `ScaleTransform` about its centre.
#[derive(Debug, Clone, Copy)]
struct Zoom {
    center: (f32, f32),
    scale: f32,
}

impl Zoom {
    fn point(self, p: (f32, f32)) -> (f32, f32) {
        (
            self.center.0 + (p.0 - self.center.0) * self.scale,
            self.center.1 + (p.1 - self.center.1) * self.scale,
        )
    }
}

/// The DIP box of a play/pause `Path`: the 46-unit canvas fitted in its `Viewbox`, the path at (0, 1)
/// with `size`, scaled by `glyph_scale` about the canvas centre.
fn glyph_rect(center: (f32, f32), size: (f32, f32), glyph_scale: f32) -> (f32, f32, f32, f32) {
    let fit = (GLYPH_BOX.0 / GLYPH_CANVAS).min(GLYPH_BOX.1 / GLYPH_CANVAS);
    let canvas_origin = (
        center.0 - GLYPH_CANVAS * fit / 2.0,
        center.1 - GLYPH_CANVAS * fit / 2.0,
    );
    let half = GLYPH_CANVAS / 2.0;
    let left = half + (0.0 - half) * glyph_scale;
    let top = half + (1.0 - half) * glyph_scale;
    (
        canvas_origin.0 + left * fit,
        canvas_origin.1 + top * fit,
        size.0 * glyph_scale * fit,
        size.1 * glyph_scale * fit,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_are_drawn_on_their_pointer_centres() {
        let view = Transport::new().view(now_ms());
        let (x, y, d) = view.disc;
        assert!((x + d / 2.0 - CENTERS[1]).abs() < 1e-4 && (y + d / 2.0 - ROW_Y).abs() < 1e-4);
        assert!((y + d - 136.0).abs() < 1e-4, "the disc's bottom meets the cover's");
        for (arrow, centre) in view.arrows.iter().zip([CENTERS[0], CENTERS[2]]) {
            let (cx, cy, side) = arrow.clip;
            assert!((cx + side / 2.0 - centre).abs() < 1e-4 && (cy + side / 2.0 - ROW_Y).abs() < 1e-4);
        }
    }
}
