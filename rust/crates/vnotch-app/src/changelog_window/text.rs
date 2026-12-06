//! Wrapped DirectWrite text for the What's New body. `DrawCx` lays text out on one line only, so
//! the body is measured and wrapped here and painted through the same Direct2D context, clipped
//! to its region so long notes scroll inside it.

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_NONE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_HEAVY, DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS, IDWriteTextLayout,
};
use windows::core::{Result, w};
use windows_numerics::Vector2;

use crate::draw::{Color, DrawCx, FitText, Weight};

/// A laid-out text block, its height in pixels and its ink.
pub(super) struct Wrapped {
    layout: IDWriteTextLayout,
    color: Color,
    /// Height of the laid-out text in pixels.
    pub(super) height: f32,
}

/// Width large enough that a line never wraps.
const UNBOUNDED: f32 = 1.0e5;

/// Width in pixels of `block` on one line, and its height.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub(super) fn measure(cx: &DrawCx<'_>, block: &FitText<'_>) -> Result<(f32, f32)> {
    let (_, metrics) = build(cx, block, UNBOUNDED)?;
    Ok((metrics.widthIncludingTrailingWhitespace, metrics.height))
}

/// Lays `block` out wrapped at `width` pixels.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub(super) fn wrap(cx: &DrawCx<'_>, block: &FitText<'_>, width: f32) -> Result<Wrapped> {
    let (layout, metrics) = build(cx, block, width)?;
    Ok(Wrapped {
        layout,
        color: block.color,
        height: metrics.height,
    })
}

fn build(
    cx: &DrawCx<'_>,
    block: &FitText<'_>,
    width: f32,
) -> Result<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
    let units: Vec<u16> = block.text.encode_utf16().collect();
    let weight = match block.weight {
        Weight::Bold => DWRITE_FONT_WEIGHT_BOLD,
        Weight::Heavy => DWRITE_FONT_WEIGHT_HEAVY,
        Weight::Regular => windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL,
        Weight::PillText => windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_SEMI_BOLD,
    };
    let alignment = if block.centered {
        DWRITE_TEXT_ALIGNMENT_CENTER
    } else {
        DWRITE_TEXT_ALIGNMENT_LEADING
    };
    // SAFETY: plain COM calls on the shared factory; the font names are static NUL-terminated strings.
    unsafe {
        let format = cx.dwrite.CreateTextFormat(
            w!("Segoe UI Variable Display"),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            block.size,
            w!("en-us"),
        )?;
        format.SetTextAlignment(alignment)?;
        format.SetLineSpacing(
            DWRITE_LINE_SPACING_METHOD_UNIFORM,
            block.line_height,
            block.line_height * 0.8,
        )?;
        let layout = cx
            .dwrite
            .CreateTextLayout(&units, &format, width, UNBOUNDED)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&raw mut metrics)?;
        Ok((layout, metrics))
    }
}

/// Draws `text` with its top-left at `origin` (pixels), clipped to `clip`.
///
/// # Errors
/// Returns the failing brush creation or Direct2D call.
pub(super) fn paint(
    cx: &DrawCx<'_>,
    text: &Wrapped,
    clip: D2D_RECT_F,
    origin: (f32, f32),
) -> Result<()> {
    let brush = cx.brush(text.color)?;
    // SAFETY: drawing between BeginDraw/EndDraw on the live context; the clip pushed here is
    // popped before returning, on every path that got past the push.
    unsafe {
        cx.dc
            .PushAxisAlignedClip(&raw const clip, D2D1_ANTIALIAS_MODE_ALIASED);
        cx.dc.DrawTextLayout(
            Vector2 {
                X: origin.0,
                Y: origin.1,
            },
            &text.layout,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
        cx.dc.PopAxisAlignedClip();
    }
    Ok(())
}
