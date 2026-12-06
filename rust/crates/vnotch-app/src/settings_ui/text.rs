//! DirectWrite layouts for the settings window. Sizes and positions are DIPs; layouts are built in
//! pixels (DIP times the monitor scale) so glyphs stay sharp at every DPI.

use windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_HIT_TEST_METRICS, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    IDWriteFontCollection, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::core::{Result, w};
use windows_numerics::Vector2;

use crate::draw::{Color, DrawCx};
use crate::fonts::Fonts;

/// Horizontal placement of text inside its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// Start edge.
    Leading,
    /// Centered.
    Center,
    /// End edge.
    Trailing,
}

/// Typeface family of one text run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// The body face; long translations stay readable in it.
    Text,
    /// The display face of page titles.
    Display,
    /// The monospace face of eyebrows, values, chips and other meta text.
    Mono,
}

/// Typeface, size, wrapping and box width of one text run.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    /// Typeface family.
    pub face: Face,
    /// Font size in DIPs.
    pub size: f32,
    /// Semibold weight instead of regular (medium for the monospace face).
    pub semibold: bool,
    /// Horizontal placement.
    pub align: Align,
    /// Wrap at the box width; otherwise the text stays on one line.
    pub wrap: bool,
    /// Box width in DIPs that alignment and wrapping use.
    pub width: f32,
    /// Cut with an ellipsis at the box width when it does not fit on one line.
    pub ellipsis: bool,
}

impl Style {
    /// Regular body text in a box as wide as the text.
    #[must_use]
    pub const fn body(size: f32) -> Self {
        Self {
            face: Face::Text,
            size,
            semibold: false,
            align: Align::Leading,
            wrap: false,
            width: 4096.0,
            ellipsis: false,
        }
    }

    /// Semibold text.
    #[must_use]
    pub const fn strong(size: f32) -> Self {
        Self {
            semibold: true,
            ..Self::body(size)
        }
    }

    /// Display-face title.
    #[must_use]
    pub const fn title(size: f32) -> Self {
        Self {
            face: Face::Display,
            semibold: true,
            ..Self::body(size)
        }
    }

    /// The same style in the monospace face.
    #[must_use]
    pub const fn mono(self) -> Self {
        Self {
            face: Face::Mono,
            ..self
        }
    }

    /// The same style, wrapping at the box width.
    #[must_use]
    pub const fn wrapped(self) -> Self {
        Self { wrap: true, ..self }
    }

    /// The same style, cut with an ellipsis when it does not fit its box.
    #[must_use]
    pub const fn ellipsis(self) -> Self {
        Self {
            ellipsis: true,
            ..self
        }
    }

    /// The same style, placed at `align`.
    #[must_use]
    pub const fn aligned(self, align: Align) -> Self {
        Self { align, ..self }
    }

    /// The same style, laid out in a box `width` DIPs wide.
    #[must_use]
    pub const fn within(self, width: f32) -> Self {
        Self { width, ..self }
    }

    /// The same style, centered.
    #[must_use]
    pub const fn centered(self) -> Self {
        self.aligned(Align::Center)
    }
}

/// Lays `text` out in `style` at the scale of `cx` (pixels per DIP).
///
/// # Errors
/// Returns the failing DirectWrite call.
pub fn layout(cx: &DrawCx<'_>, text: &str, style: Style) -> Result<IDWriteTextLayout> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let format = text_format(cx, style)?;
    // SAFETY: plain COM call on live objects; `format` was created by this factory.
    unsafe {
        cx.dwrite
            .CreateTextLayout(&units, &format, (style.width * cx.scale).max(1.0), 1.0e5)
    }
}

/// The collection, family name and weight of `style`'s face.
fn face_font(
    fonts: &Fonts,
    style: Style,
) -> (
    Option<&IDWriteFontCollection>,
    windows::core::PCWSTR,
    DWRITE_FONT_WEIGHT,
) {
    let semi_or_normal = |semi, normal| if style.semibold { semi } else { normal };
    match style.face {
        Face::Mono => {
            let (collection, family) = fonts.mono();
            (
                collection,
                family,
                semi_or_normal(DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL),
            )
        }
        Face::Display => (
            None,
            w!("Segoe UI Variable Display"),
            semi_or_normal(DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_WEIGHT_NORMAL),
        ),
        Face::Text => (
            None,
            w!("Segoe UI Variable Text"),
            semi_or_normal(DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_WEIGHT_NORMAL),
        ),
    }
}

/// The text format of `style` at the scale of `cx`: face, size, alignment, wrapping and trimming.
fn text_format(cx: &DrawCx<'_>, style: Style) -> Result<IDWriteTextFormat> {
    let (collection, font, weight) = face_font(cx.fonts, style);
    // SAFETY: plain COM calls on live objects; `font` and the locale are static NUL-terminated strings.
    unsafe {
        let format = cx.dwrite.CreateTextFormat(
            font,
            collection,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            style.size * cx.scale,
            w!("en-us"),
        )?;
        format.SetTextAlignment(match style.align {
            Align::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Trailing => DWRITE_TEXT_ALIGNMENT_TRAILING,
        })?;
        format.SetWordWrapping(if style.wrap {
            DWRITE_WORD_WRAPPING_WRAP
        } else {
            DWRITE_WORD_WRAPPING_NO_WRAP
        })?;
        if style.ellipsis {
            let sign = cx.dwrite.CreateEllipsisTrimmingSign(&format)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            format.SetTrimming(&raw const trimming, &sign)?;
        }
        Ok(format)
    }
}

/// Height of a laid-out block, in DIPs.
///
/// # Errors
/// Returns the failing DirectWrite call.
pub fn height(layout: &IDWriteTextLayout, scale: f32) -> Result<f32> {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    // SAFETY: `metrics` is a valid out-pointer for the call.
    unsafe { layout.GetMetrics(&raw mut metrics)? };
    Ok(metrics.height / scale)
}

/// Draws a laid-out block with its top-left corner at `origin` (DIPs) in `color`.
///
/// # Errors
/// Returns the failing brush or DirectWrite call.
pub fn draw(
    cx: &DrawCx<'_>,
    layout: &IDWriteTextLayout,
    origin: (f32, f32),
    color: Color,
) -> Result<()> {
    let brush = cx.brush(color)?;
    // SAFETY: drawing between BeginDraw and EndDraw on a live context.
    unsafe {
        cx.dc.DrawTextLayout(
            Vector2 {
                X: origin.0 * cx.scale,
                Y: origin.1 * cx.scale,
            },
            layout,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
    }
    Ok(())
}

/// Horizontal offset in DIPs (from the layout origin) of the caret before character `chars`.
///
/// # Errors
/// Returns the failing DirectWrite call.
pub fn caret_x(layout: &IDWriteTextLayout, text: &str, chars: usize, scale: f32) -> Result<f32> {
    let index: u32 = text.chars().take(chars).map(|c| c.len_utf16() as u32).sum();
    let mut x = 0.0_f32;
    let mut y = 0.0_f32;
    let mut metrics = DWRITE_HIT_TEST_METRICS::default();
    // SAFETY: the out-pointers and `metrics` are valid for the call.
    unsafe {
        layout.HitTestTextPosition(index, false, &raw mut x, &raw mut y, &raw mut metrics)?;
    }
    Ok(x / scale)
}

/// Width of a laid-out block's text, in DIPs.
///
/// # Errors
/// Returns the failing DirectWrite call.
pub fn width(layout: &IDWriteTextLayout, scale: f32) -> Result<f32> {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    // SAFETY: `metrics` is a valid out-pointer for the call.
    unsafe { layout.GetMetrics(&raw mut metrics)? };
    Ok(metrics.widthIncludingTrailingWhitespace / scale)
}
