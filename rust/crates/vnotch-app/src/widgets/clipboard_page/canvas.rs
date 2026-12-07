//! Drawing helpers in page DIPs: fills, outlines, symbols, single-line and wrapped text, bitmaps and
//! the hit regions each frame records.

use std::cell::RefCell;

#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_ROUNDED_RECT, ID2D1Bitmap1, ID2D1StrokeStyle,
};
#[cfg(windows)]
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_WRAP, IDWriteTextLayout,
};
#[cfg(windows)]
use windows::core::{Result, w};
#[cfg(windows)]
use windows_numerics::Vector2;

#[cfg(windows)]
use super::super::shell::{NotchSpace, text};
use super::layout::Region;
use crate::draw::Color;
#[cfg(windows)]
use super::layout::{Hit, Rect};
#[cfg(windows)]
use crate::draw::Anchor;
#[cfg(windows)]
use crate::draw::DrawCx;

/// Drawing context for one frame: the Direct2D context, the notch coordinate space and the hit
/// regions the frame records.
pub struct Canvas<'a, 'b> {
    #[cfg(windows)]
    pub cx: &'a DrawCx<'b>,
    #[cfg(windows)]
    pub space: &'a NotchSpace,
    pub regions: &'a RefCell<Vec<Region>>,
    #[cfg(not(windows))]
    _draw: std::marker::PhantomData<&'b ()>,
}

/// A line of text in one style.
pub struct Label<'s> {
    pub text: &'s str,
    pub size: f32,
    pub color: Color,
}

/// A paragraph wrapped into a box.
pub struct Paragraph<'s> {
    pub text: &'s str,
    pub size: f32,
    pub line_height: f32,
    pub color: Color,
    pub centered: bool,
}

/// A stroked rounded outline.
#[derive(Clone, Copy)]
pub struct Edge {
    pub width: f32,
    pub color: Color,
}

#[cfg(windows)]
impl Canvas<'_, '_> {
    /// Records `rect` as the target `hit`; later regions win.
    pub fn region(&self, rect: Rect, hit: Hit) {
        self.regions.borrow_mut().push(Region { rect, hit });
    }

    fn px(&self, rect: Rect) -> D2D_RECT_F {
        let (left, top, w, h) = self.space.rect((rect.0, rect.1), (rect.2, rect.3));
        D2D_RECT_F {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    pub fn fill(&self, rect: Rect, radius: f32, color: Color) -> Result<()> {
        let px = self.space.rect((rect.0, rect.1), (rect.2, rect.3));
        self.cx.rounded_rect(px, radius * self.cx.scale, color)
    }

    pub fn circle(&self, center: (f32, f32), radius: f32, color: Color) -> Result<()> {
        let at = (self.space.x(center.0), self.space.y(center.1));
        self.cx.circle(at, radius * self.cx.scale, color)
    }

    pub fn icon(&self, symbol: &str, rect: Rect, color: Color) -> Result<()> {
        let px = self.space.rect((rect.0, rect.1), (rect.2, rect.3));
        self.cx.icon(symbol, px, color)
    }

    /// A symbol `size` DIPs square centred on `center`.
    #[allow(
        clippy::too_many_arguments,
        reason = "self plus a point, a size and a colour; every caller passes them inline"
    )]
    pub fn glyph(&self, symbol: &str, center: (f32, f32), size: f32, color: Color) -> Result<()> {
        let half = size / 2.0;
        self.icon(
            symbol,
            (center.0 - half, center.1 - half, size, size),
            color,
        )
    }

    /// Draws `label` at `at` (DIPs) and returns its width in DIPs.
    pub fn label(&self, label: &Label<'_>, at: (f32, f32), anchor: Anchor) -> Result<f32> {
        let block = text(label.text, label.size, label.color, self.cx);
        let width = self.cx.text_width(&block)? / self.cx.scale;
        let at = (self.space.x(at.0), self.space.y(at.1));
        self.cx.text_anchored(&block, at, anchor)?;
        Ok(width)
    }

    /// Width of `label` in DIPs.
    pub fn measure(&self, label: &Label<'_>) -> Result<f32> {
        let block = text(label.text, label.size, label.color, self.cx);
        Ok(self.cx.text_width(&block)? / self.cx.scale)
    }

    fn layout(&self, p: &Paragraph<'_>, size: (f32, f32)) -> Result<IDWriteTextLayout> {
        let units: Vec<u16> = p.text.encode_utf16().collect();
        let scale = self.cx.scale;
        // SAFETY: plain DirectWrite calls on live factories; the units outlive the layout creation.
        unsafe {
            let format = self.cx.dwrite.CreateTextFormat(
                self.cx.fonts.family(),
                self.cx.fonts.collection(),
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                p.size * scale,
                w!("en-us"),
            )?;
            format.SetTextAlignment(if p.centered {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            })?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            format.SetLineSpacing(
                DWRITE_LINE_SPACING_METHOD_UNIFORM,
                p.line_height * scale,
                p.line_height * scale * 0.8,
            )?;
            let sign = self.cx.dwrite.CreateEllipsisTrimmingSign(&format)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            format.SetTrimming(&raw const trimming, &sign)?;
            self.cx
                .dwrite
                .CreateTextLayout(&units, &format, size.0 * scale, size.1 * scale)
        }
    }

    /// Draws `p` wrapped inside `rect`; lines past the bottom are cut with an ellipsis.
    pub fn paragraph(&self, p: &Paragraph<'_>, rect: Rect) -> Result<()> {
        let layout = self.layout(p, (rect.2, rect.3))?;
        let brush = self.cx.brush(p.color)?;
        let origin = Vector2 {
            X: self.space.x(rect.0),
            Y: self.space.y(rect.1),
        };
        // SAFETY: drawing between BeginDraw/EndDraw on a live context.
        unsafe {
            self.cx
                .dc
                .DrawTextLayout(origin, &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }

    /// Height in DIPs `p` takes when wrapped to `width`.
    pub fn paragraph_height(&self, p: &Paragraph<'_>, width: f32) -> Result<f32> {
        let layout = self.layout(p, (width, 4096.0))?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid out-pointer.
        unsafe { layout.GetMetrics(&raw mut metrics)? };
        Ok(metrics.height / self.cx.scale)
    }

    pub fn outline(&self, rect: Rect, radius: f32, edge: Edge) -> Result<()> {
        self.stroke(rect, radius, edge, None)
    }

    /// Strokes a rounded outline inset by half its width, optionally dashed.
    #[allow(
        clippy::too_many_arguments,
        reason = "self plus a point, a size and a colour; every caller passes them inline"
    )]
    pub fn stroke(
        &self,
        rect: Rect,
        radius: f32,
        edge: Edge,
        style: Option<&ID2D1StrokeStyle>,
    ) -> Result<()> {
        let mut px = self.px(rect);
        let width = edge.width * self.cx.scale;
        let half = width / 2.0;
        px.left += half;
        px.top += half;
        px.right -= half;
        px.bottom -= half;
        let shape = D2D1_ROUNDED_RECT {
            rect: px,
            radiusX: radius * self.cx.scale,
            radiusY: radius * self.cx.scale,
        };
        let brush = self.cx.brush(edge.color)?;
        // SAFETY: drawing between BeginDraw/EndDraw on a live context; `shape` outlives the call.
        unsafe {
            self.cx
                .dc
                .DrawRoundedRectangle(&raw const shape, &brush, width, style);
        }
        Ok(())
    }

    /// Draws a bitmap stretched over `rect` (DIPs).
    pub fn bitmap(&self, bitmap: &ID2D1Bitmap1, rect: Rect) {
        let dest = self.px(rect);
        // SAFETY: drawing between BeginDraw/EndDraw; `dest` outlives the call and the bitmap is live.
        unsafe {
            self.cx.dc.DrawBitmap(
                bitmap,
                Some(&raw const dest),
                self.cx.alpha,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        }
    }

    /// Draws a bitmap of `size` pixels fitted inside `rect` without distortion, centred.
    pub fn bitmap_fit(&self, bitmap: &ID2D1Bitmap1, size: (u32, u32), rect: Rect) {
        let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
        let fit = (rect.2 / w).min(rect.3 / h);
        let (dw, dh) = (w * fit, h * fit);
        let at = (rect.0 + (rect.2 - dw) / 2.0, rect.1 + (rect.3 - dh) / 2.0);
        self.bitmap(bitmap, (at.0, at.1, dw, dh));
    }

    /// Runs `draw` with drawing clipped to `rect` (DIPs).
    pub fn clip<T>(&self, rect: Rect, draw: impl FnOnce() -> Result<T>) -> Result<T> {
        let bounds = self.px(rect);
        // SAFETY: the clip rectangle is a local value and is popped before this function returns.
        unsafe {
            self.cx
                .dc
                .PushAxisAlignedClip(&raw const bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let result = draw();
        // SAFETY: balances the `PushAxisAlignedClip` above.
        unsafe {
            self.cx.dc.PopAxisAlignedClip();
        }
        result
    }

    /// A tray button: a rounded fill with a thin rim and a centred label (`TrayButton`).
    #[allow(
        clippy::too_many_arguments,
        reason = "self plus a point, a size and a colour; every caller passes them inline"
    )]
    pub fn button(&self, rect: Rect, label: &str, colors: (Color, Color), hit: Hit) -> Result<()> {
        self.fill(rect, rect.3 / 2.0, colors.0)?;
        self.outline(
            rect,
            rect.3 / 2.0,
            Edge {
                width: 1.0,
                color: super::layout::BUTTON_EDGE,
            },
        )?;
        let center = (rect.0 + rect.2 / 2.0, rect.1 + rect.3 / 2.0);
        self.label(
            &Label {
                text: label,
                size: 12.5,
                color: colors.1,
            },
            center,
            Anchor::Center,
        )?;
        self.region(rect, hit);
        Ok(())
    }

    /// Width of a tray button holding `label` with the `12,5` padding.
    pub fn button_width(&self, label: &str) -> Result<f32> {
        Ok(self.measure(&Label {
            text: label,
            size: 12.5,
            color: Color::WHITE,
        })? + 28.0)
    }
}
