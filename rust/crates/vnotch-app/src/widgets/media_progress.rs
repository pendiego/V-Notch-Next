//! The progress row of the Media page (`ProgressSection` in `MediaPlaybackView.xaml`): the bar, its
//! hover growth, the live (indeterminate) bar, and the elapsed and duration labels. The behaviour lives in
//! [`crate::media_progress_model`].

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Matrix3x2, Result, Vector2};
use std::cell::{Cell, RefCell};

use vnotch_core::foundation::math::{ProgressSpringState, progress_spring_step};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BRUSH_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT, ID2D1LinearGradientBrush, ID2D1RenderTarget,
};
#[cfg(windows)]
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_EXTRA_BOLD, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, IDWriteTextLayout,
};
#[cfg(windows)]
use windows::core::{Result, w};
#[cfg(windows)]
use windows_numerics::{Matrix3x2, Vector2};

use super::effects::{self, Effects, Shadow};
use super::media_transport::Look;
use super::shell::NotchSpace;
use crate::draw::Color;
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::easing::{Ease, Motion, now_ms};
use crate::media_progress_model::{Frame, Media, Model, SpringState};
use crate::theme;

const BAR_LEFT: f32 = 122.0;
const BAR_WIDTH: f32 = 179.0;
const BAR_CENTER_Y: f32 = 85.5;
/// `ProgressBarContainer` height in the compact layout.
const CONTAINER_HEIGHT: f32 = 10.0;
const TIMES_Y: f32 = 100.5;
const TIME_SIZE: f32 = 10.5;
const TIME_INK: Color = theme::INK_DIM;
const TRACK: Color = Color(0x26, 0x26, 0x26, 255);
/// Duration in milliseconds and curve of the bar's hover growth.
const HOVER_IN: (f64, Ease) = (350.0, Ease::ExpOut(6.0));
const HOVER_OUT: (f64, Ease) = (250.0, Ease::CubicOut);
/// The time labels' `DropShadowEffect`.
const TIME_SHADOW: Shadow = Shadow {
    blur: 4.0,
    depth: 1.0,
    opacity: 0.55,
};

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

/// The bar at one moment, for a page drawn with Slint (the Direct2D [`ProgressView::draw`] draws the same numbers).
#[derive(Debug, Clone, Copy)]
pub(crate) struct BarView {
    /// Left, top, width and height of the drawn track in DIPs (it grows with the hover).
    pub track: (f32, f32, f32, f32),
    /// The filled share, `0..=1`.
    pub ratio: f32,
    /// The live bar's white opacity, `None` for the normal bar.
    pub live: Option<f32>,
    /// The time labels' baseline: scale about their edge and drop in DIPs.
    pub times: (f32, f32),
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
            times: (1.0 + 0.22 * h, 3.0 * h),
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

    /// Pointer movement without a press; returns whether the hover changed.
    pub(crate) fn hover(&self, x: f32, y: f32) -> bool {
        let inside = self.contains(x, y);
        if !inside && self.model.borrow().is_pressed() {
            return false;
        }
        self.set_hover(inside)
    }

    /// The pointer left the notch.
    pub(crate) fn leave(&self) -> bool {
        !self.model.borrow().is_pressed() && self.set_hover(false)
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

    /// Whether a drag past the threshold is in progress (the visualizer shows its seeking bars).
    pub(crate) fn is_dragging(&self) -> bool {
        self.model.borrow().is_dragging()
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

    #[cfg(windows)]
    /// Draws the bar and the two labels, tinted with `(accent, dark_end)`.
    pub(crate) fn draw(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        tint: (Color, Color),
    ) -> Result<()> {
        let now = now_ms();
        let h = self.hover_amount(now);
        let model = self.model.borrow();
        self.draw_bar((cx, space), &model, tint)?;
        let scale = 1.0 + 0.22 * h;
        let dy = 3.0 * h;
        let effects = Effects {
            shadow: Some(TIME_SHADOW),
            blur: 0.0,
        };
        effects::draw_with(cx, effects, |cx| {
            let at = |x: f32, right_aligned: bool| TimeAt {
                x,
                y: TIMES_Y + dy,
                scale,
                right_aligned,
            };
            draw_time(cx, space, model.current_text(), at(BAR_LEFT, false))?;
            draw_time(
                cx,
                space,
                model.remaining_text(),
                at(BAR_LEFT + BAR_WIDTH, true),
            )
        })
    }

    #[cfg(windows)]
    fn draw_bar(
        &self,
        (cx, space): (&DrawCx<'_>, &NotchSpace),
        model: &Model,
        tint: (Color, Color),
    ) -> Result<()> {
        let now = now_ms();
        let h = self.hover_amount(now);
        let height = 4.0 + 6.0 * h;
        let (left, _, width, _) = self.container(now);
        let (x, y, w, hh) = space.rect((left, BAR_CENTER_Y - height / 2.0), (width, height));
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + hh,
        };
        let radius = hh / 2.0;
        cx.rounded_rect((x, y, w, hh), radius, TRACK)?;
        if let Some(opacity) = model.indeterminate_opacity(now) {
            let faded = cx.faded(opacity as f32);
            return faded.rounded_rect((x, y, w, hh), radius, Color::WHITE);
        }
        let ratio = model.ratio(now) as f32;
        if ratio <= 0.0 {
            return Ok(());
        }
        fill_progress(cx, rect, radius, (ratio, tint))
    }
}

#[cfg(windows)]
/// Fills the first `ratio` of the rounded bar `rect` with the `accent -> dark_end` gradient, cut square at
/// its end (the C# fill is clipped by the bar's rounded clip).
fn fill_progress(
    cx: &DrawCx<'_>,
    rect: D2D_RECT_F,
    radius: f32,
    (ratio, tint): (f32, (Color, Color)),
) -> Result<()> {
    let end = rect.left + (rect.right - rect.left) * ratio.min(1.0);
    let clip = D2D_RECT_F { right: end, ..rect };
    let brush = progress_brush(cx, (rect.left, end, rect.top), tint)?;
    let shape = D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: plain COM calls on live objects between BeginDraw/EndDraw; the clip is popped before
    // returning and every struct outlives its call.
    unsafe {
        cx.dc
            .PushAxisAlignedClip(&raw const clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        cx.dc.FillRoundedRectangle(&raw const shape, &brush);
        cx.dc.PopAxisAlignedClip();
    }
    Ok(())
}

#[cfg(windows)]
/// The `accent -> dark_end` gradient along the bar from `start` to `end` at height `y`, faded with the context.
fn progress_brush(
    cx: &DrawCx<'_>,
    (start, end, y): (f32, f32, f32),
    (from, to): (Color, Color),
) -> Result<ID2D1LinearGradientBrush> {
    let alpha = cx.alpha;
    let color = |c: Color| D2D1_COLOR_F {
        r: f32::from(c.0) / 255.0,
        g: f32::from(c.1) / 255.0,
        b: f32::from(c.2) / 255.0,
        a: f32::from(c.3) / 255.0 * alpha,
    };
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: color(from),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: color(to),
        },
    ];
    let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2 { X: start, Y: y },
        endPoint: Vector2 { X: end, Y: y },
    };
    let props = D2D1_BRUSH_PROPERTIES {
        opacity: 1.0,
        transform: Matrix3x2::identity(),
    };
    // The device context's own gradient-stop call takes the D2D 1.1 arguments; the base interface takes these.
    let target: &ID2D1RenderTarget = cx.dc;
    // SAFETY: plain COM calls on live objects; every struct outlives its call.
    unsafe {
        let collection =
            target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        target.CreateLinearGradientBrush(&raw const line, Some(&raw const props), &collection)
    }
}

/// Where a time label sits: its anchor edge `x` and vertical centre `y` in DIPs, and the scale about the edge.
#[derive(Debug, Clone, Copy)]
struct TimeAt {
    x: f32,
    y: f32,
    scale: f32,
    right_aligned: bool,
}

#[cfg(windows)]
/// One time label: `ExtraBold` 10.5 DIP with tabular figures at `at`, scaled about its left (or, right-aligned,
/// right) edge.
fn draw_time(cx: &DrawCx<'_>, space: &NotchSpace, text: &str, at: TimeAt) -> Result<()> {
    let TimeAt {
        x,
        y,
        scale,
        right_aligned,
    } = at;
    if text.is_empty() {
        return Ok(());
    }
    let (layout, width, height) = time_layout(cx, text)?;
    let brush = cx.brush(TIME_INK)?;
    let (ax, ay) = (space.x(x), space.y(y));
    let left = if right_aligned {
        ax - width * scale
    } else {
        ax
    };
    let matrix = Matrix3x2 {
        M11: scale,
        M22: scale,
        M31: left,
        M32: ay - height * scale / 2.0,
        ..Matrix3x2::identity()
    };
    draw_layout(cx, &layout, &brush, matrix);
    Ok(())
}

#[cfg(windows)]
/// Draws `layout` at the origin of `matrix`'s space and restores the identity transform.
fn draw_layout(
    cx: &DrawCx<'_>,
    layout: &IDWriteTextLayout,
    brush: &ID2D1SolidColorBrush,
    matrix: Matrix3x2,
) {
    let identity = Matrix3x2::identity();
    // SAFETY: drawing between BeginDraw/EndDraw on a live context; the transform is restored.
    unsafe {
        cx.dc.SetTransform(&raw const matrix);
        cx.dc.DrawTextLayout(
            Vector2 { X: 0.0, Y: 0.0 },
            layout,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
        cx.dc.SetTransform(&raw const identity);
    }
}

#[cfg(windows)]
/// The label's layout and its `(width, height)` in pixels.
fn time_layout(cx: &DrawCx<'_>, text: &str) -> Result<(IDWriteTextLayout, f32, f32)> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let size = TIME_SIZE * cx.scale;
    let tabular = DWRITE_FONT_FEATURE {
        nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
        parameter: 1,
    };
    let range = DWRITE_TEXT_RANGE {
        startPosition: 0,
        length: u32::try_from(units.len()).unwrap_or(u32::MAX),
    };
    // SAFETY: plain COM calls on live DirectWrite objects; every argument outlives its call.
    unsafe {
        let format = cx.dwrite.CreateTextFormat(
            cx.fonts.family(),
            cx.fonts.collection(),
            DWRITE_FONT_WEIGHT_EXTRA_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-us"),
        )?;
        let layout = cx
            .dwrite
            .CreateTextLayout(&units, &format, 4096.0, 4096.0)?;
        let typography = cx.dwrite.CreateTypography()?;
        typography.AddFontFeature(tabular)?;
        layout.SetTypography(&typography, range)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&raw mut metrics)?;
        Ok((
            layout,
            metrics.widthIncludingTrailingWhitespace,
            metrics.height,
        ))
    }
}
