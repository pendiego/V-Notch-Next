//! The previous / play-pause / next buttons of the Media page (`MediaControls` in `MediaPlaybackView.xaml`):
//! hover growth, the press squish and bounce, the arrows sliding on a skip, and the play/pause glyph morph.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Result};
use std::cell::{Cell, RefCell};

#[cfg(windows)]
use vnotch_rust::sys::m10::smtc::TransportAction;
#[cfg(not(windows))]
use crate::media_feed::TransportAction;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

use super::effects::{self, Effects, Shadow};
use super::shell::NotchSpace;
use crate::draw::Color;
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::easing::{Anim, Ease, Motion, keyframes, now_ms};
use crate::icon_data;
use crate::theme;

/// Vertical centre of the buttons.
const ROW_Y: f32 = 122.25;
/// Horizontal centres of previous, play/pause and next (`MediaControls` spans the 179-DIP progress row).
const CENTERS: [f32; 3] = [138.0, 211.5, 285.0];
/// `ActionBorder` size.
const BUTTON: (f32, f32) = (32.0, 26.0);
/// The play/pause disc: a white circle of `DISC` diameter, inside the `PLAY_HIT` pointer box.
const DISC: f32 = 28.0;
const PLAY_HIT: (f32, f32) = (32.0, 32.0);
/// The skip arrows' `Viewbox` side, holding a 512-unit `Canvas`.
const ARROW_BOX: f32 = 16.0;
const ARROW_CANVAS: f32 = 512.0;
/// Distance the skip arrows slide, in canvas units.
const SKIP_SLIDE: f32 = 220.0;
const SKIP_MS: f64 = 250.0;
/// The play/pause `Viewbox` (12.8 × 13) holding a 46-unit `Canvas`; the glyph `Path` sits at (0, 1).
const GLYPH_BOX: (f32, f32) = (12.8, 13.0);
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
/// The controls' `DropShadowEffect`.
const SHADOW: Shadow = Shadow {
    blur: 6.0,
    depth: 1.2,
    opacity: 0.55,
};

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

    /// The pointer box of `button` in DIPs, as `(left, top, width, height)`: the box [`Transport::hit`] tests.
    fn bounds(button: Button) -> (f32, f32, f32, f32) {
        let center = CENTERS[button.index()];
        let (width, height) = if button == Button::PlayPause {
            PLAY_HIT
        } else {
            BUTTON
        };
        (center - width / 2.0, ROW_Y - height / 2.0, width, height)
    }

    /// The pointer boxes of the previous, play/pause and next buttons, in DIPs.
    pub(crate) fn rects() -> [(f32, f32, f32, f32); 3] {
        Button::ALL.map(Self::bounds)
    }

    /// The button under `(x, y)`.
    pub(crate) fn hit(x: f32, y: f32) -> Option<Button> {
        Button::ALL.into_iter().find(|b| {
            let (left, top, width, height) = Self::bounds(*b);
            (left..=left + width).contains(&x) && (top..=top + height).contains(&y)
        })
    }

    /// Tracks the hovered button; returns whether it changed.
    pub(crate) fn hover(&self, x: f32, y: f32) -> bool {
        self.set_hovered(Self::hit(x, y))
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

    #[cfg(windows)]
    /// Draws the three buttons with the group's `look` and drop shadow.
    pub(crate) fn draw(&self, cx: &DrawCx<'_>, space: &NotchSpace, look: Look) -> Result<()> {
        if look.opacity <= 0.0 {
            return Ok(());
        }
        let effects = Effects {
            shadow: Some(SHADOW),
            blur: look.blur,
        };
        let faded = cx.faded(look.opacity);
        effects::draw_with(&faded, effects, |cx| {
            self.draw_arrow(cx, space, Button::Previous)?;
            self.draw_play_pause(cx, space, now_ms())?;
            self.draw_arrow(cx, space, Button::Next)
        })
    }

    /// The row's geometry and opacities at `now`, for a page drawn with Slint (the Direct2D [`Self::draw`] draws the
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
            let ink = f32::from(theme::INK_DIM.3) / 255.0;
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

    #[cfg(windows)]
    /// One skip button: three copies of the arrow in a clipped canvas, two of them sliding on a skip.
    fn draw_arrow(&self, cx: &DrawCx<'_>, space: &NotchSpace, button: Button) -> Result<()> {
        let now = now_ms();
        let (data, slot, direction) = match button {
            Button::Next => (icon_data::NEXT, 1, 1.0),
            _ => (icon_data::PREV, 0, -1.0),
        };
        let center = (CENTERS[button.index()], ROW_Y);
        let view = Zoom {
            center,
            scale: self.scale_of(button, now),
        };
        let unit = ARROW_BOX / ARROW_CANVAS;
        let origin = (center.0 - ARROW_BOX / 2.0, center.1 - ARROW_BOX / 2.0);
        let clip = view.rect(space, origin, (ARROW_BOX, ARROW_BOX));
        let progress = self.skips[slot]
            .get()
            .map(|t| (now - t) / SKIP_MS)
            .filter(|p| *p < 1.0);
        cx.clipped(clip, || {
            let Some(p) = progress else {
                return draw_arrow_copy(cx, space, (view, data), (origin, 0.0, 1.0));
            };
            let eased = Ease::QuadOut.apply(p) as f32;
            let leaving = direction * SKIP_SLIDE * eased * unit;
            let arriving = -direction * SKIP_SLIDE * (1.0 - eased) * unit;
            draw_arrow_copy(cx, space, (view, data), (origin, leaving, 1.0 - eased))?;
            draw_arrow_copy(cx, space, (view, data), (origin, arriving, eased))
        })
    }

    #[cfg(windows)]
    /// The play and pause glyphs, each stretched into its `Path` box and scaled about the canvas centre.
    fn draw_play_pause(&self, cx: &DrawCx<'_>, space: &NotchSpace, now: f64) -> Result<()> {
        let center = (CENTERS[1], ROW_Y);
        let view = Zoom {
            center,
            scale: self.scale_of(Button::PlayPause, now),
        };
        draw_disc(cx, space, view)?;
        for (glyph, data, size) in [
            (self.pause.get(), icon_data::PAUSE, PAUSE_SIZE),
            (self.play.get(), icon_data::PLAY, PLAY_SIZE),
        ] {
            if !glyph.visible(now) {
                continue;
            }
            let opacity = glyph.opacity.value(now) as f32;
            if opacity <= 0.0 {
                continue;
            }
            let rect = glyph_rect(center, size, glyph.scale.value(now) as f32);
            let dest = view.rect(space, (rect.0, rect.1), (rect.2, rect.3));
            let ink = Color(0, 0, 0, alpha(opacity));
            cx.icon_stretched(
                data,
                (
                    dest.left,
                    dest.top,
                    dest.right - dest.left,
                    dest.bottom - dest.top,
                ),
                ink,
            )?;
        }
        Ok(())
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

    /// The pixel rectangle of the DIP rectangle at `origin` with `size`, scaled about the centre.
    fn rect(self, space: &NotchSpace, origin: (f32, f32), size: (f32, f32)) -> D2D_RECT_F {
        let (x, y) = self.point(origin);
        let (left, top, width, height) =
            space.rect((x, y), (size.0 * self.scale, size.1 * self.scale));
        D2D_RECT_F {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }
}

#[cfg(windows)]
/// One copy of a skip arrow, moved by `slide` DIPs inside its canvas, at `opacity`.
fn draw_arrow_copy(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    (view, data): (Zoom, &str),
    (origin, slide, opacity): ((f32, f32), f32, f32),
) -> Result<()> {
    if opacity <= 0.0 {
        return Ok(());
    }
    let (x, y) = view.point((origin.0 + slide, origin.1));
    let unit = ARROW_BOX / ARROW_CANVAS * view.scale * cx.scale;
    cx.icon_in_canvas(
        data,
        (space.x(x), space.y(y), unit),
        Color(
            255,
            255,
            255,
            alpha(opacity * f32::from(theme::INK_DIM.3) / 255.0),
        ),
    )
}

#[cfg(windows)]
/// The white disc behind the play/pause glyph, scaled with the button about its centre.
fn draw_disc(cx: &DrawCx<'_>, space: &NotchSpace, view: Zoom) -> Result<()> {
    let (x, y) = (view.center.0 - DISC / 2.0, view.center.1 - DISC / 2.0);
    let disc = view.rect(space, (x, y), (DISC, DISC));
    let diameter = disc.right - disc.left;
    cx.rounded_rect(
        (disc.left, disc.top, diameter, diameter),
        diameter / 2.0,
        Color::WHITE,
    )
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

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The opacity is clamped to 0..=1, so the product is inside 0..=255"
)]
fn alpha(opacity: f32) -> u8 {
    (opacity.clamp(0.0, 1.0) * 255.0).round() as u8
}
