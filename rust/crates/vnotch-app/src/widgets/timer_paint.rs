//! Drawing helpers of the Timer page: gradients, glows and transformed icons for the countdown panel,
//! and the countdown-complete overlay drawn on the collapsed pill.

#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT, ID2D1RenderTarget,
};
#[cfg(windows)]
use windows::core::Result;
#[cfg(windows)]
use windows_numerics::{Matrix3x2, Vector2};

#[cfg(windows)]
use super::completion_motion::{Button, Overlay, Part, TEXT_LEFT, button_center};
#[cfg(windows)]
use super::shell::text;
use super::timer_motion::Argb;
use crate::draw::{Color};
#[cfg(windows)]
use crate::draw::{Anchor};
#[cfg(windows)]
use crate::draw::DrawCx;
#[cfg(windows)]
use crate::theme;

/// `#FF9B3D`: the completion overlay's text.
const COMPLETE_ORANGE: Color = Color(0xFF, 0x9B, 0x3D, 255);
/// `UiPalette.IconBrush`.
pub const ICON_INK: Color = Color(255, 255, 255, 0x73);
/// Radius of a completion button's disc in DIPs.
const DISC_RADIUS: f32 = 12.0;
/// `TrayRestartIconGeometry` (a 512-unit canvas).
const RESTART_ICON: &str = "F1 M 85.3,85.3 L 85.3,192 L 192,192 L 153.6,153.6 C 180.8,128.8 216.8,113.8 256,113.8 C 334.5,113.8 398.2,177.5 398.2,256 C 398.2,334.5 334.5,398.2 256,398.2 C 192.6,398.2 138.9,356.7 120.5,299.2 L 56.4,299.2 C 76.2,392.8 159.2,462.2 256,462.2 C 369.9,462.2 462.2,369.9 462.2,256 C 462.2,142.1 369.9,49.8 256,49.8 C 199.5,49.8 148.3,72.6 111.1,111.1 Z";
/// The dismiss cross (a 512-unit canvas).
const DISMISS_ICON: &str = "F1 M 298.4,256 L 419.6,134.8 C 431.3,123.1 431.3,104.1 419.6,92.4 C 407.9,80.7 388.9,80.7 377.2,92.4 L 256,213.6 L 134.8,92.4 C 123.1,80.7 104.1,80.7 92.4,92.4 C 80.7,104.1 80.7,123.1 92.4,134.8 L 213.6,256 L 92.4,377.2 C 80.7,388.9 80.7,407.9 92.4,419.6 C 104.1,431.3 123.1,431.3 134.8,419.6 L 256,298.4 L 377.2,419.6 C 388.9,431.3 407.9,431.3 419.6,419.6 C 431.3,407.9 431.3,388.9 419.6,377.2 Z";
/// Drawn size (DIPs) of the restart path's bounds in its 15-DIP, 512-unit viewbox.
const RESTART_SIZE: (f32, f32) = (405.8 * 15.0 / 512.0, 412.4 * 15.0 / 512.0);
/// Drawn size (DIPs) of the cross's bounds in its 14-DIP, 512-unit viewbox.
const DISMISS_SIZE: (f32, f32) = (350.6 * 14.0 / 512.0, 350.6 * 14.0 / 512.0);

/// A colour from `[a, r, g, b]` channels.
#[must_use]
pub const fn argb(c: Argb) -> Color {
    Color(c[1], c[2], c[3], c[0])
}

#[cfg(windows)]
fn color_f(c: Color, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(c.0) / 255.0,
        g: f32::from(c.1) / 255.0,
        b: f32::from(c.2) / 255.0,
        a: f32::from(c.3) / 255.0 * alpha,
    }
}

/// Which way a gradient runs across its rectangle.
#[derive(Clone, Copy)]
pub enum Direction {
    /// Top to bottom.
    Down,
    /// Left to right.
    Across,
}

/// Fills the rounded rectangle `at` (window pixels) with a two-stop linear gradient.
///
/// # Errors
/// Returns the failing Direct2D call.
#[cfg(windows)]
pub fn gradient(
    cx: &DrawCx<'_>,
    (at, radius): ((f32, f32, f32, f32), f32),
    (from, to): (Color, Color),
    direction: Direction,
) -> Result<()> {
    let stop = |position, c| D2D1_GRADIENT_STOP {
        position,
        color: color_f(c, cx.alpha),
    };
    let stops = [stop(0.0, from), stop(1.0, to)];
    let end = match direction {
        Direction::Down => Vector2 {
            X: at.0,
            Y: at.1 + at.3,
        },
        Direction::Across => Vector2 {
            X: at.0 + at.2,
            Y: at.1,
        },
    };
    let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2 { X: at.0, Y: at.1 },
        endPoint: end,
    };
    let shape = D2D1_ROUNDED_RECT {
        rect: super::audio_paint::rect(at),
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: plain COM calls on the live context between BeginDraw/EndDraw; `stops`, `line`, `shape` outlive the calls.
    unsafe {
        let rt: &ID2D1RenderTarget = cx.dc;
        let collection =
            rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        let brush = cx
            .dc
            .CreateLinearGradientBrush(&raw const line, None, &collection)?;
        cx.dc.FillRoundedRectangle(&raw const shape, &brush);
    }
    Ok(())
}

/// A soft glow of `color` around a circle of `radius` at `center` (window pixels), spreading `spread`
/// pixels: the WPF `DropShadowEffect` with no depth, built from fading rings.
///
/// # Errors
/// Returns the failing brush creation.
#[cfg(windows)]
pub fn glow(
    cx: &DrawCx<'_>,
    (center, radius): ((f32, f32), f32),
    color: Color,
    spread: f32,
) -> Result<()> {
    const RINGS: u8 = 5;
    for ring in (1..=RINGS).rev() {
        let t = f32::from(ring) / f32::from(RINGS);
        let alpha = (f32::from(color.3) / f32::from(RINGS) * (1.0 - t * 0.8)) as u8;
        cx.circle(
            center,
            radius + spread * t,
            Color(color.0, color.1, color.2, alpha),
        )?;
    }
    Ok(())
}

/// Fills `data` fitted into `size` (window pixels) centered on `center`, scaled by `scale` and turned
/// clockwise by `degrees` around that center.
///
/// # Errors
/// Returns the failing brush creation.
#[cfg(windows)]
pub fn turned_icon(
    cx: &DrawCx<'_>,
    (data, color): (&str, Color),
    (center, size): ((f32, f32), (f32, f32)),
    (scale, degrees): (f32, f32),
) -> Result<()> {
    let pivot = Vector2 {
        X: center.0,
        Y: center.1,
    };
    let post =
        Matrix3x2::scale_around(scale, scale, pivot) * Matrix3x2::rotation_around(degrees, pivot);
    let dest = (
        center.0 - size.0 / 2.0,
        center.1 - size.1 / 2.0,
        size.0,
        size.1,
    );
    cx.icon_with((data, color), dest, &post)
}

/// The corner radius of the collapsed pill and whether its top corners are rounded too (dynamic
/// island) rather than hidden past the top of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillShape {
    /// Corner radius in DIPs.
    pub radius: f32,
    /// Whether all four corners are rounded.
    pub island: bool,
}

#[cfg(windows)]
fn pill_surface(
    cx: &DrawCx<'_>,
    area: D2D_RECT_F,
    (surface, shift): (f32, f32),
    pill: PillShape,
) -> Result<()> {
    if surface <= 0.001 {
        return Ok(());
    }
    let s = cx.scale;
    let top = if pill.island {
        area.top
    } else {
        area.top - pill.radius * s
    };
    let rect = (
        area.left,
        top + shift,
        area.right - area.left,
        area.bottom - top,
    );
    cx.rounded_rect(
        rect,
        pill.radius * s,
        Color(0, 0, 0, (surface * 255.0) as u8),
    )
}

/// Draws the countdown-complete overlay on the collapsed pill `area` (window pixels) at `now`.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
#[cfg(windows)]
pub fn completion(
    cx: &DrawCx<'_>,
    area: D2D_RECT_F,
    (overlay, now): (&Overlay, f64),
    pill: PillShape,
) -> Result<()> {
    let look = overlay.overlay(now);
    if look.alpha <= 0.001 {
        return Ok(());
    }
    let s = cx.scale;
    let cx = cx.faded(look.alpha);
    let size = ((area.right - area.left) / s, (area.bottom - area.top) / s);
    let shift = look.dy * s;
    pill_surface(&cx, area, (overlay.surface(now), shift), pill)?;
    let text_look = overlay.part(Part::Text, now);
    let label = text("00:00", 15.0 * text_look.scale, COMPLETE_ORANGE, &cx);
    let at = (
        area.left + TEXT_LEFT * s,
        area.top + shift + (size.1 / 2.0 + text_look.dy) * s,
    );
    cx.faded(text_look.alpha)
        .text_anchored(&label, at, Anchor::Left)?;
    completion_buttons(&cx, area, (overlay, now), (size, shift))
}

#[cfg(windows)]
fn completion_buttons(
    cx: &DrawCx<'_>,
    area: D2D_RECT_F,
    (overlay, now): (&Overlay, f64),
    (size, shift): ((f32, f32), f32),
) -> Result<()> {
    let s = cx.scale;
    for (part, button) in [
        (Part::Restart, Button::Restart),
        (Part::Dismiss, Button::Dismiss),
    ] {
        let part_look = overlay.part(part, now);
        let (swing, degrees) = overlay.button(button, now);
        let (x, y) = button_center(button, size);
        let center = (area.left + x * s, area.top + shift + (y + part_look.dy) * s);
        let (data, color, dims, disc) = match button {
            Button::Restart => (RESTART_ICON, theme::PANEL, RESTART_SIZE, Color::WHITE),
            Button::Dismiss => (DISMISS_ICON, theme::INK, DISMISS_SIZE, theme::TAB_ACTIVE),
        };
        let part_cx = cx.faded(part_look.alpha);
        part_cx.circle(center, DISC_RADIUS * s * part_look.scale, disc)?;
        turned_icon(
            &part_cx,
            (data, color),
            (center, (dims.0 * s, dims.1 * s)),
            (part_look.scale * swing, degrees),
        )?;
    }
    Ok(())
}
