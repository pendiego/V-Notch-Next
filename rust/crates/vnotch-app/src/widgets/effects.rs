//! WPF bitmap effects on a group of drawings: `DropShadowEffect` and `BlurEffect`, applied with Direct2D
//! effects on a command list the group is recorded into.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::Result;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D1_COMPOSITE_MODE_SOURCE_OVER;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, CLSID_D2D1Shadow, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_PROPERTY_TYPE_UNKNOWN,
    D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION, D2D1_SHADOW_PROP_COLOR, ID2D1Effect, ID2D1Image,
};
#[cfg(windows)]
use windows::core::{Interface, Result};
#[cfg(windows)]
use windows_numerics::{Vector2, Vector4};

use crate::draw::Color;
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::theme;

/// A WPF `DropShadowEffect` offset by `depth` DIPs; a negative `depth` casts it up, as `Direction="270"` does.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shadow {
    /// `BlurRadius`.
    pub blur: f32,
    /// `ShadowDepth`.
    pub depth: f32,
    /// `Opacity` of the black shadow.
    pub opacity: f32,
}

/// Effects on one group of drawings.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Effects {
    /// Drop shadow under the group.
    pub shadow: Option<Shadow>,
    /// WPF `BlurEffect.Radius` in DIPs; `0` draws the group sharp.
    pub blur: f32,
}

#[cfg(windows)]
/// Draws what `f` draws with `effects`. Without effects `f` draws directly.
///
/// # Errors
/// Returns the failing Direct2D call or the error of `f`; the render target is restored either way.
pub(super) fn draw_with(
    cx: &DrawCx<'_>,
    effects: Effects,
    f: impl FnOnce(&DrawCx<'_>) -> Result<()>,
) -> Result<()> {
    if effects.shadow.is_none() && effects.blur <= 0.0 {
        return f(cx);
    }
    let image = record(cx, f)?;
    let blurred = if effects.blur > 0.0 {
        let blur = blur_effect(cx, &image, effects.blur * cx.scale)?;
        // SAFETY: plain COM call on a live effect.
        unsafe { blur.GetOutput()? }
    } else {
        image
    };
    if let Some(shadow) = effects.shadow {
        draw_shadow(cx, &blurred, shadow)?;
    }
    draw_image(cx, &blurred, (0.0, 0.0));
    Ok(())
}

#[cfg(windows)]
/// Draws only the drop shadow of what `f` draws; the caller draws the group itself.
///
/// # Errors
/// Returns the failing Direct2D call or the error of `f`.
pub(crate) fn shadow_only(
    cx: &DrawCx<'_>,
    shadow: Shadow,
    f: impl FnOnce(&DrawCx<'_>) -> Result<()>,
) -> Result<()> {
    let image = record(cx, f)?;
    draw_shadow(cx, &image, shadow)
}

#[cfg(windows)]
/// Records what `f` draws into a closed command list.
fn record(cx: &DrawCx<'_>, f: impl FnOnce(&DrawCx<'_>) -> Result<()>) -> Result<ID2D1Image> {
    // SAFETY: the target is swapped for a fresh command list and always restored before returning.
    unsafe {
        let target = cx.dc.GetTarget()?;
        let list = cx.dc.CreateCommandList()?;
        cx.dc.SetTarget(&list);
        let drawn = f(cx);
        cx.dc.SetTarget(&target);
        drawn?;
        list.Close()?;
        list.cast()
    }
}

/// WPF blur radius to Direct2D standard deviation (WPF's kernel spans about three deviations).
fn deviation(radius_px: f32) -> f32 {
    radius_px / 3.0
}

#[cfg(windows)]
fn blur_effect(cx: &DrawCx<'_>, input: &ID2D1Image, radius_px: f32) -> Result<ID2D1Effect> {
    // SAFETY: plain COM calls on live objects; the property bytes outlive the call.
    unsafe {
        let effect = cx.dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        effect.SetInput(0, input, true);
        effect.SetValue(
            D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
            D2D1_PROPERTY_TYPE_UNKNOWN,
            &deviation(radius_px).to_le_bytes(),
        )?;
        Ok(effect)
    }
}

#[cfg(windows)]
fn draw_shadow(cx: &DrawCx<'_>, input: &ID2D1Image, shadow: Shadow) -> Result<()> {
    let color = Vector4 {
        X: 0.0,
        Y: 0.0,
        Z: 0.0,
        W: shadow.opacity,
    };
    let color_bytes: Vec<u8> = [color.X, color.Y, color.Z, color.W]
        .iter()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    // SAFETY: plain COM calls on live objects; the property bytes outlive the calls.
    let output = unsafe {
        let effect = cx.dc.CreateEffect(&CLSID_D2D1Shadow)?;
        effect.SetInput(0, input, true);
        effect.SetValue(
            D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
            D2D1_PROPERTY_TYPE_UNKNOWN,
            &deviation(shadow.blur * cx.scale).to_le_bytes(),
        )?;
        effect.SetValue(
            D2D1_SHADOW_PROP_COLOR.0 as u32,
            D2D1_PROPERTY_TYPE_UNKNOWN,
            &color_bytes,
        )?;
        effect.GetOutput()?
    };
    draw_image(cx, &output, (0.0, shadow.depth * cx.scale));
    Ok(())
}

#[cfg(windows)]
fn draw_image(cx: &DrawCx<'_>, image: &ID2D1Image, offset: (f32, f32)) {
    let at = Vector2 {
        X: offset.0,
        Y: offset.1,
    };
    // SAFETY: drawing a live image between BeginDraw/EndDraw; `at` outlives the call.
    unsafe {
        cx.dc.DrawImage(
            image,
            Some(&raw const at),
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
    }
}

/// Where the folded pill's inner line runs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PillLine {
    /// The pill's bottom edge.
    pub edge: crate::gfx::PillEdge,
    /// Bottom of the pill in pixels.
    pub bottom: f32,
    /// Ink.
    pub color: Color,
}

#[cfg(windows)]
/// Strokes the thin line inside the folded pill's bottom edge: it follows the silhouette's wave, and the music
/// ripple that rides on the edge.
///
/// # Errors
/// Returns the failing brush creation.
pub(super) fn pill_line(cx: &DrawCx<'_>, line: &PillLine) -> Result<()> {
    const STEP_DIP: f32 = 2.0;
    let brush = cx.brush(line.color)?;
    let s = cx.scale;
    let edge = line.edge;
    // The music line runs from a tenth of the pill's width in from each side (as Island's); the plain line stops short of the corners.
    let inset = if edge.motion.ripple.is_some() {
        edge.width * 0.1
    } else {
        edge.radius * 1.75
    };
    let (x0, x1) = (edge.left + inset, edge.left + edge.width - inset);
    let at = |x: f32| Vector2 {
        X: x,
        Y: line.bottom - edge.line_rise(x),
    };
    let mut from = at(x0);
    let mut x = x0;
    while x < x1 {
        let next = (x + STEP_DIP * s).min(x1);
        let to = at(next);
        // SAFETY: drawing between BeginDraw/EndDraw on a live context; the brush and stroke style outlive the call.
        unsafe {
            cx.dc
                .DrawLine(from, to, &brush, theme::PILL_LINE_STROKE * s, cx.round);
        };
        from = to;
        x = next;
    }
    Ok(())
}

/// [`pill_line`] on a [`Canvas`] as one polyline (the Slint notch), so the wave is a single path rather than a
/// segment per step.
///
/// # Errors
/// Returns the failing canvas call.
pub(crate) fn pill_line_path(cx: &dyn super::canvas::Canvas, line: &PillLine) -> Result<()> {
    use std::fmt::Write as _;
    const STEP_DIP: f32 = 2.0;
    let s = cx.scale();
    let edge = line.edge;
    let inset = if edge.motion.ripple.is_some() {
        edge.width * 0.1
    } else {
        edge.radius * 1.75
    };
    let (x0, x1) = (edge.left + inset, edge.left + edge.width - inset);
    let mut data = String::new();
    let mut x = x0;
    let _ = write!(data, "M{x:.2},{:.2}", line.bottom - edge.line_rise(x));
    while x < x1 {
        x = (x + STEP_DIP * s).min(x1);
        let _ = write!(data, " L{x:.2},{:.2}", line.bottom - edge.line_rise(x));
    }
    let paint = crate::icons::PathPaint {
        fill: None,
        stroke: Some(crate::icons::PathStroke {
            width: theme::PILL_LINE_STROKE * s,
            color: line.color,
            round_join: true,
        }),
    };
    cx.path(&data, super::canvas::shim::Matrix3x2::identity(), &paint)
}
