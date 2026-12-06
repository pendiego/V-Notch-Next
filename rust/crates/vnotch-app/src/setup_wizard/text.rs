//! Word-wrapped DirectWrite text for the wizard pages. Sizes are DIPs; the view maps positions.

use windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_SPACING_METHOD_UNIFORM,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
    IDWriteTextLayout,
};
use windows::core::{Result, w};
use windows_numerics::Vector2;

use crate::draw::{Color, DrawCx};

use super::geom::View;

/// Width given to layouts that must not wrap.
const UNBOUNDED: f32 = 100_000.0;

/// Weight of a text run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// Semibold labels.
    Semibold,
    /// Headlines and emphasis.
    Bold,
}

impl Face {
    fn weight(self) -> DWRITE_FONT_WEIGHT {
        match self {
            Self::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            Self::Bold => DWRITE_FONT_WEIGHT_BOLD,
        }
    }
}

/// Size, line height, weight, ink and alignment of a text block; sizes in DIPs.
#[derive(Debug, Clone, Copy)]
pub struct Style {
    /// Font size.
    pub size: f32,
    /// Uniform line height.
    pub line: f32,
    /// Font weight.
    pub face: Face,
    /// Ink.
    pub color: Color,
    /// Center each line in the block's width (otherwise left-aligned).
    pub center: bool,
}

impl Style {
    /// A left-aligned style.
    #[must_use]
    pub const fn new(size: f32, line: f32, face: Face, color: Color) -> Self {
        Self {
            size,
            line,
            face,
            color,
            center: false,
        }
    }

    /// The same style with centered lines.
    #[must_use]
    pub const fn centered(self) -> Self {
        Self {
            center: true,
            ..self
        }
    }
}

/// A laid-out block in pixels.
struct Laid {
    layout: IDWriteTextLayout,
    height: f32,
}

#[allow(
    clippy::too_many_arguments,
    reason = "text layout takes the factory, style, scale and box"
)]
fn lay_out(cx: &DrawCx<'_>, text: &str, style: Style, scale: f32, width: f32) -> Result<Laid> {
    let units: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: plain COM calls on the live shared factory; the family name is a static,
    // NUL-terminated string and the layout is returned to the caller that drops it.
    unsafe {
        let format = cx.dwrite.CreateTextFormat(
            w!("Segoe UI Variable Display"),
            None,
            style.face.weight(),
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            style.size * scale,
            w!("en-us"),
        )?;
        let alignment = if style.center {
            DWRITE_TEXT_ALIGNMENT_CENTER
        } else {
            DWRITE_TEXT_ALIGNMENT_LEADING
        };
        format.SetTextAlignment(alignment)?;
        let line = style.line * scale;
        format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.8)?;
        let layout = cx
            .dwrite
            .CreateTextLayout(&units, &format, width, UNBOUNDED)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&raw mut metrics)?;
        Ok(Laid {
            layout,
            height: metrics.height,
        })
    }
}

/// Height in DIPs of `text` wrapped to `width` DIPs.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
#[allow(
    clippy::too_many_arguments,
    reason = "measuring takes the view, text, style and wrap width"
)]
pub fn measure(cx: &DrawCx<'_>, view: View, text: &str, style: Style, width: f32) -> Result<f32> {
    let laid = lay_out(cx, text, style, view.scale, view.px(width))?;
    Ok(laid.height / view.scale)
}

/// Width in DIPs of `text` on one line.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn line_width(cx: &DrawCx<'_>, view: View, text: &str, style: Style) -> Result<f32> {
    let units: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: plain COM calls on the live shared factory with a static family name.
    unsafe {
        let format = cx.dwrite.CreateTextFormat(
            w!("Segoe UI Variable Display"),
            None,
            style.face.weight(),
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            style.size * view.scale,
            w!("en-us"),
        )?;
        let layout = cx
            .dwrite
            .CreateTextLayout(&units, &format, UNBOUNDED, UNBOUNDED)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&raw mut metrics)?;
        Ok(metrics.widthIncludingTrailingWhitespace / view.scale)
    }
}

/// Draws `text` wrapped to `width` DIPs with its top-left at the DIP point `(x, y)`.
/// Returns the height drawn, in DIPs.
///
/// # Errors
/// Returns the failing `DirectWrite` / brush call.
#[allow(
    clippy::too_many_arguments,
    reason = "drawing takes the view, text, style, position and width"
)]
pub fn draw(
    cx: &DrawCx<'_>,
    view: View,
    text: &str,
    style: Style,
    (x, y): (f32, f32),
    width: f32,
) -> Result<f32> {
    let laid = lay_out(cx, text, style, view.scale, view.px(width))?;
    let (left, top) = view.point(x, y);
    let brush = cx.brush(style.color)?;
    // SAFETY: drawing between BeginDraw/EndDraw on the live context with a layout created above.
    unsafe {
        cx.dc.DrawTextLayout(
            Vector2 { X: left, Y: top },
            &laid.layout,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
    }
    Ok(laid.height / view.scale)
}
