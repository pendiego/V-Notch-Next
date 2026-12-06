//! Shapes and controls of the wizard, drawn in content DIPs through the frame's draw context.

use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;
use windows::core::Result;

use crate::draw::{Color, DrawCx, Stroke, TextStyle};
use crate::theme;

use super::geom::{ACCENT, GREEN, Rect, SURFACE, View};
use super::text::{self, Face, Style};

/// Glyph of a checked mark.
const CHECK_GLYPH: char = '\u{E73E}';
/// Ink of an enabled primary button.
const PRIMARY_INK: Color = Color(16, 16, 18, 255);
/// Fill of an enabled primary button.
const PRIMARY_FILL: Color = Color(255, 255, 255, 255);
/// Ink of an enabled secondary button.
const SECONDARY_INK: Color = Color(200, 200, 200, 255);
/// Fill of a secondary button.
const SECONDARY_FILL: Color = Color(38, 38, 42, 255);
/// Fill of an unchecked checkbox.
const BOX_FILL: Color = Color(30, 30, 34, 255);
/// Outline of an unchecked checkbox.
const BOX_EDGE: Color = Color(255, 255, 255, 110);
/// Fill of a card.
const CARD_FILL: Color = theme::CARD;
/// Ink of the success badge check.
const BADGE_FILL: Color = Color(16, 34, 22, 255);
/// Halo of the success badge.
const BADGE_HALO: Color = Color(48, 209, 88, 110);

/// Fills `rect` with rounded corners of `radius` DIPs.
///
/// # Errors
/// Returns the failing brush creation.
#[allow(
    clippy::too_many_arguments,
    reason = "the draw context, the view, the box, the radius and the colour"
)]
pub fn fill(cx: &DrawCx<'_>, view: View, rect: Rect, radius: f32, color: Color) -> Result<()> {
    cx.rounded_rect(view.px_rect(rect), view.px(radius), color)
}

/// Fills `rect` and outlines it with `border`, a hairline inside the edge.
///
/// # Errors
/// Returns the failing brush creation.
#[allow(
    clippy::too_many_arguments,
    reason = "the draw context, the view, the box, the radius and both colours"
)]
pub fn outlined(
    cx: &DrawCx<'_>,
    view: View,
    rect: Rect,
    radius: f32,
    (border, color): (Color, Color),
) -> Result<()> {
    fill(cx, view, rect, radius, border)?;
    fill(cx, view, rect.inset(1.0), (radius - 1.0).max(0.0), color)
}

/// Draws one icon glyph centered on the DIP point `center`.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn glyph(
    cx: &DrawCx<'_>,
    view: View,
    (glyph, center): (char, (f32, f32)),
    (size, color): (f32, Color),
) -> Result<()> {
    let (x, y) = view.point(center.0, center.1);
    cx.glyph(
        glyph,
        (x, y),
        TextStyle {
            size: view.px(size),
            color,
        },
    )
}

/// Strokes a line between two DIP points with round caps.
///
/// # Errors
/// Returns the failing brush creation.
pub fn line(
    cx: &DrawCx<'_>,
    view: View,
    (from, to): ((f32, f32), (f32, f32)),
    (width, color): (f32, Color),
) -> Result<()> {
    cx.line(
        view.point(from.0, from.1),
        view.point(to.0, to.1),
        Stroke {
            width: view.px(width),
            color,
        },
    )
}

/// Runs `draw` with drawing clipped to `rect`.
///
/// # Errors
/// Returns the error of `draw`, or of the clip pop.
pub fn clipped(
    cx: &DrawCx<'_>,
    view: View,
    rect: Rect,
    draw: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let bounds = view.d2d(rect);
    // SAFETY: the rectangle outlives the call and every push is matched by the pop below on
    // the same live context.
    unsafe {
        cx.dc
            .PushAxisAlignedClip(&raw const bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
    let drawn = draw();
    // SAFETY: pops the clip pushed above on the same context.
    unsafe { cx.dc.PopAxisAlignedClip() };
    drawn
}

/// A footer or inline button: a filled rounded rectangle with a centered label.
///
/// # Errors
/// Returns the failing brush or `DirectWrite` call.
pub fn button(
    cx: &DrawCx<'_>,
    view: View,
    rect: Rect,
    (label, primary, enabled): (&str, bool, bool),
) -> Result<()> {
    let (fill_color, ink) = match (primary, enabled) {
        (true, true) => (PRIMARY_FILL, PRIMARY_INK),
        (true, false) => (Color(255, 255, 255, 90), Color(0, 0, 0, 160)),
        (false, true) => (SECONDARY_FILL, SECONDARY_INK),
        (false, false) => (Color(38, 38, 42, 110), Color(200, 200, 200, 90)),
    };
    fill(cx, view, rect, rect.h / 2.0, fill_color)?;
    let style = Style::new(13.0, 16.0, Face::Bold, ink).centered();
    let height = text::measure(cx, view, label, style, rect.w)?;
    let top = rect.y + (rect.h - height) / 2.0;
    text::draw(cx, view, label, style, (rect.x, top), rect.w).map(|_| ())
}

/// A checkbox of `rect` with its check mark when `checked`.
///
/// # Errors
/// Returns the failing brush or glyph call.
pub fn checkbox(
    cx: &DrawCx<'_>,
    view: View,
    rect: Rect,
    (checked, enabled): (bool, bool),
) -> Result<()> {
    let alpha = if enabled { 255 } else { 90 };
    if checked {
        fill(
            cx,
            view,
            rect,
            5.0,
            Color(ACCENT.0, ACCENT.1, ACCENT.2, alpha),
        )?;
        let center = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        glyph(
            cx,
            view,
            (CHECK_GLYPH, center),
            (11.0, Color(255, 255, 255, alpha)),
        )
    } else {
        let edge = Color(BOX_EDGE.0, BOX_EDGE.1, BOX_EDGE.2, alpha.min(BOX_EDGE.3));
        outlined(cx, view, rect, 5.0, (edge, BOX_FILL))
    }
}

/// A progress bar: a fraction of the track, or a sliding segment when `fraction` is `None`.
///
/// # Errors
/// Returns the failing brush creation.
pub fn progress(
    cx: &DrawCx<'_>,
    view: View,
    rect: Rect,
    (fraction, phase, color): (Option<f32>, f32, Color),
) -> Result<()> {
    fill(cx, view, rect, rect.h / 2.0, SURFACE)?;
    if let Some(value) = fraction {
        let width = rect.w * value.clamp(0.0, 1.0);
        if width > 0.0 {
            fill(
                cx,
                view,
                Rect::new(rect.x, rect.y, width, rect.h),
                rect.h / 2.0,
                color,
            )?;
        }
        Ok(())
    } else {
        let segment = rect.w * 0.3;
        let travel = rect.w - segment;
        let x = rect.x + travel * phase;
        fill(
            cx,
            view,
            Rect::new(x, rect.y, segment, rect.h),
            rect.h / 2.0,
            color,
        )
    }
}

/// A rounded card of `rect` with a hairline edge.
///
/// # Errors
/// Returns the failing brush creation.
pub fn card(cx: &DrawCx<'_>, view: View, rect: Rect) -> Result<()> {
    outlined(
        cx,
        view,
        rect,
        theme::RADIUS_TILE,
        (Color(255, 255, 255, 34), CARD_FILL),
    )
}

/// The success badge: a halo, a green-edged disc and a check mark, centered on `center`.
///
/// # Errors
/// Returns the failing brush creation.
pub fn badge(cx: &DrawCx<'_>, view: View, center: (f32, f32)) -> Result<()> {
    let (ox, oy) = center;
    let disc = |radius: f32, color: Color| -> Result<()> {
        let (x, y) = view.point(ox, oy);
        cx.circle((x, y), view.px(radius), color)
    };
    disc(38.0, BADGE_HALO)?;
    disc(36.0, GREEN)?;
    disc(34.5, BADGE_FILL)?;
    let at = |dx: f32, dy: f32| (ox + dx, oy + dy);
    let stroke = 5.5;
    let check = [at(-18.0, 1.0), at(-6.0, 13.0), at(18.0, -13.0)];
    line(cx, view, (check[0], check[1]), (stroke, GREEN))?;
    line(cx, view, (check[1], check[2]), (stroke, GREEN))
}
