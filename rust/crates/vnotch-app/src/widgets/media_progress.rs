//! The progress row of the Media page (`ProgressSection` in `MediaPlaybackView.xaml`): the bar, its
//! hover growth, the live (indeterminate) bar, and the elapsed and duration labels. The behaviour lives in
//! [`crate::media_progress_model`].

use std::cell::{Cell, RefCell};

use vnotch_core::foundation::math::{ProgressSpringState, progress_spring_step};

use super::media_transport::Look;
use crate::easing::{Ease, Motion, now_ms};
use crate::media_progress_model::{Frame, Media, Model, SpringState};

/// The bar spans the Media page's text column, midway between the artist row and the transport row.
const BAR_LEFT: f32 = 128.0;
pub(crate) const BAR_WIDTH: f32 = 196.0;
const BAR_CENTER_Y: f32 = 95.0;
/// `ProgressBarContainer` height in the compact layout.
const CONTAINER_HEIGHT: f32 = 10.0;
/// Duration in milliseconds and curve of the bar's hover growth.
const HOVER_IN: (f64, Ease) = (350.0, Ease::ExpOut(6.0));
const HOVER_OUT: (f64, Ease) = (250.0, Ease::CubicOut);

/// The core spring step adapted to the model's injected signature.
fn spring_step(state: &mut SpringState, dt: f64, rate: f64, elapsed_ms: f64) -> bool {
    let mut core = ProgressSpringState {
        display_ratio: state.display,
        target_ratio: state.target,
        spring_target_ratio: state.spring_target,
        velocity: state.velocity,
        settle_frames: state.settle_frames,
    };
    let settled = progress_spring_step(&mut core, dt, rate, elapsed_ms);
    *state = SpringState {
        display: core.display_ratio,
        target: core.target_ratio,
        spring_target: core.spring_target_ratio,
        velocity: core.velocity,
        settle_frames: core.settle_frames,
    };
    settled
}

/// The bar at one moment, for a page drawn with Slint (the native [`ProgressView::draw`] draws the same numbers).
#[derive(Debug, Clone, Copy)]
pub(crate) struct BarView {
    /// Left, top, width and height of the drawn track in DIPs (it grows with the hover).
    pub track: (f32, f32, f32, f32),
    /// The filled share, `0..=1`.
    pub ratio: f32,
    /// The live bar's white opacity, `None` for the normal bar.
    pub live: Option<f32>,
    pub time_scale: f32,
    /// Whether the bar, its hover or a label still moves.
    pub animating: bool,
}

/// The progress row.
pub(crate) struct ProgressView {
    model: RefCell<Model>,
    hover: Cell<Motion>,
    hovered: Cell<bool>,
    blur_effects: Cell<bool>,
}

impl ProgressView {
    /// A bar at zero; `blur_effects` is the `EnableBlurEffects` setting (blurs the controls on hover).
    pub(crate) fn new(blur_effects: bool) -> Self {
        Self {
            model: RefCell::new(Model::new(spring_step)),
            hover: Cell::new(Motion::at(0.0)),
            hovered: Cell::new(false),
            blur_effects: Cell::new(blur_effects),
        }
    }

    /// Applies the `EnableBlurEffects` setting.
    pub(crate) fn set_blur_effects(&self, on: bool) {
        self.blur_effects.set(on);
    }

    /// A media update arrived.
    pub(crate) fn on_media(&self, media: &Media<'_>, visible: bool) {
        self.model.borrow_mut().on_media(media, visible, now_ms());
    }

    /// Advances the bar to the engine's frame.
    pub(crate) fn render(&self, frame: Option<Frame>) {
        self.model.borrow_mut().render(frame, now_ms());
    }

    /// The page appeared.
    pub(crate) fn catch_up(&self, frame: Option<Frame>) {
        self.model.borrow_mut().catch_up(frame, now_ms());
    }

    /// The page was hidden.
    pub(crate) fn hidden(&self) {
        self.model.borrow_mut().on_hidden();
        self.hovered.set(false);
        self.hover.set(Motion::at(0.0));
    }

    /// Previous was pressed.
    pub(crate) fn prepare_previous(&self, frame: Option<Frame>) {
        self.model.borrow_mut().prepare_previous(frame, now_ms());
    }

    /// Next was pressed.
    pub(crate) fn prepare_next(&self) {
        self.model.borrow_mut().prepare_next(now_ms());
    }

    fn hover_amount(&self, now: f64) -> f32 {
        self.hover.get().value(now) as f32
    }

    /// The bar container scaled by the hover growth, in DIPs: `(left, top, width, height)`.
    fn container(&self, now: f64) -> (f32, f32, f32, f32) {
        let scale_x = 1.0 + 0.04 * self.hover_amount(now);
        let width = BAR_WIDTH * scale_x;
        let left = BAR_LEFT + BAR_WIDTH / 2.0 - width / 2.0;
        (
            left,
            BAR_CENTER_Y - CONTAINER_HEIGHT / 2.0,
            width,
            CONTAINER_HEIGHT,
        )
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        let (left, top, width, height) = self.container(now_ms());
        (left..=left + width).contains(&x) && (top..=top + height).contains(&y)
    }

    /// `x` in the bar's own (unscaled) space, and its ratio along the bar.
    fn local(&self, x: f32) -> (f64, f64) {
        let scale_x = 1.0 + 0.04 * self.hover_amount(now_ms());
        let center = BAR_LEFT + BAR_WIDTH / 2.0;
        let local = (center + (x - center) / scale_x - BAR_LEFT).clamp(0.0, BAR_WIDTH);
        (f64::from(local), f64::from(local / BAR_WIDTH))
    }

    fn set_hover(&self, on: bool) -> bool {
        if self.hovered.replace(on) == on {
            return false;
        }
        let now = now_ms();
        let mut motion = self.hover.get();
        motion.retarget(
            now,
            if on { 1.0 } else { 0.0 },
            if on { HOVER_IN } else { HOVER_OUT },
        );
        self.hover.set(motion);
        true
    }

    /// The bar at `now`, in page DIPs.
    pub(crate) fn view(&self, now: f64) -> BarView {
        let h = self.hover_amount(now);
        let model = self.model.borrow();
        let height = 4.0 + 6.0 * h;
        let (left, _, width, _) = self.container(now);
        BarView {
            track: (left, BAR_CENTER_Y - height / 2.0, width, height),
            ratio: model.ratio(now) as f32,
            live: model.indeterminate_opacity(now).map(|o| o as f32),
            time_scale: 1.0 + 0.22 * h,
            animating: !self.hover.get().done(now) || model.animating(now),
        }
    }

    /// Runs `f` on the elapsed and duration labels.
    pub(crate) fn texts<T>(&self, f: impl FnOnce(&str, &str) -> T) -> T {
        let model = self.model.borrow();
        f(model.current_text(), model.remaining_text())
    }

    /// The bar container's pointer box `(left, top, width, height)` in DIPs at `now`.
    pub(crate) fn pointer_box(&self, now: f64) -> (f32, f32, f32, f32) {
        self.container(now)
    }

    /// The pointer entered or left the bar's box; returns whether the hover changed. A held press keeps it.
    pub(crate) fn hover_to(&self, on: bool) -> bool {
        if !on && self.model.borrow().is_pressed() {
            return false;
        }
        self.set_hover(on)
    }

    /// A press at `(x, y)`; returns whether it landed on the bar of a seekable track (the window then
    /// captures the mouse until the release).
    pub(crate) fn press(&self, x: f32, y: f32, can_seek: bool) -> bool {
        if !can_seek || !self.contains(x, y) {
            return false;
        }
        let (local, ratio) = self.local(x);
        self.model.borrow_mut().press(local, ratio, now_ms());
        true
    }

    /// The held pointer moved to `x`.
    pub(crate) fn drag(&self, x: f32) {
        let (local, ratio) = self.local(x);
        self.model.borrow_mut().drag(local, ratio);
    }

    /// Whether a press is held.
    pub(crate) fn is_pressed(&self) -> bool {
        self.model.borrow().is_pressed()
    }

    /// The press ended at `(x, y)`; returns the position to seek to, in seconds.
    pub(crate) fn release(&self, x: f32, y: f32) -> Option<f64> {
        let seek = self.model.borrow_mut().release(now_ms());
        if !self.contains(x, y) {
            self.set_hover(false);
        }
        seek
    }

    /// The press was cancelled (capture lost).
    pub(crate) fn cancel(&self) {
        self.model.borrow_mut().cancel_press();
        self.set_hover(false);
    }

    /// How the transport controls look under the bar's hover (dimmed, optionally blurred).
    pub(crate) fn controls_look(&self) -> Look {
        let h = self.hover_amount(now_ms());
        Look {
            opacity: 1.0 - 0.55 * h,
            blur: if self.blur_effects.get() {
                4.0 * h
            } else {
                0.0
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seek_box_is_the_drawn_bar_on_the_text_column() {
        let bar = ProgressView::new(false);
        let (left, top, width, height) = bar.pointer_box(now_ms());
        assert!((left - 128.0).abs() < 1e-4 && (left + width - 324.0).abs() < 1e-4);
        assert!(((top + height / 2.0) - 95.0).abs() < 1e-4);
        let view = bar.view(now_ms());
        assert!((view.track.0 - left).abs() < 1e-4 && (view.track.2 - width).abs() < 1e-4);
        assert!(((view.track.1 + view.track.3 / 2.0) - 95.0).abs() < 1e-4);
    }

    #[test]
    fn a_press_lands_inside_the_bar_only() {
        let bar = ProgressView::new(false);
        assert!(bar.contains(128.0, 95.0) && bar.contains(324.0, 95.0));
        assert!(!bar.contains(127.0, 95.0) && !bar.contains(325.0, 95.0));
        assert!(!bar.contains(200.0, 89.0) && !bar.contains(200.0, 101.0));
    }
}
