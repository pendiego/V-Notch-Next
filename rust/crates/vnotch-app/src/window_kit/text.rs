//! DirectWrite text layouts for popup windows: wrapped paragraphs, single lines trimmed with an
//! ellipsis, caret and selection geometry, and hit testing. Layouts are measured in DIPs; positions
//! in them are UTF-16 offsets.
//!
//! Text uses the app's bundled SF Pro Display (the C# windows' `SFProDisplay` resource) and falls
//! back to the system's Segoe UI Variable when the bundled faces cannot be installed.

use std::cell::RefCell;

use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_HIT_TEST_METRICS, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
    IDWriteTextLayout,
};
use windows::core::{HRESULT, PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::draw::{Color, DrawCx};
use crate::fonts::Fonts;

/// Layouts are unbounded in height; popups clip what they cannot show.
const UNBOUNDED: f32 = 1.0e6;
/// Weight of the C# windows' text (`FontWeight="Bold"`).
const BOLD: i32 = 700;

/// The family of a [`Face`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// SF Pro Display, the app's UI face.
    Display,
}

/// A font family, size and weight used by text layouts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face {
    /// Family.
    pub family: Family,
    /// Em size in DIPs.
    pub size: f32,
    /// Numeric font weight (400 normal, 500 medium, 600 semibold, 700 bold).
    pub weight: i32,
}

impl Face {
    /// The UI face at `size` DIPs, bold like the C# popup windows.
    #[must_use]
    pub const fn body(size: f32) -> Self {
        Self {
            family: Family::Display,
            size,
            weight: BOLD,
        }
    }

    /// The same face at a different weight.
    #[must_use]
    pub const fn weighted(self, weight: i32) -> Self {
        Self { weight, ..self }
    }
}

thread_local! {
    static FACTORY: RefCell<Option<IDWriteFactory>> = const { RefCell::new(None) };
    static FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
    static FORMATS: RefCell<Vec<(Face, IDWriteTextFormat)>> = const { RefCell::new(Vec::new()) };
}

/// The shared `DirectWrite` factory of the UI thread, created on first use.
///
/// # Errors
/// Returns the failing `DWriteCreateFactory` call.
pub fn factory() -> Result<IDWriteFactory> {
    FACTORY.with(|cell| {
        if let Some(f) = cell.borrow().as_ref() {
            return Ok(f.clone());
        }
        // SAFETY: plain factory creation with a valid factory type; no pointers are passed.
        let f: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        *cell.borrow_mut() = Some(f.clone());
        Ok(f)
    })
}

/// The collection and family name of the display face, installing the bundled faces on first use.
fn display_family(factory: &IDWriteFactory) -> (Option<IDWriteFontCollection>, PCWSTR) {
    FONTS.with(|cell| {
        let mut fonts = cell.borrow_mut();
        let fonts = fonts.get_or_insert_with(|| Fonts::load(factory));
        (fonts.collection().cloned(), fonts.family())
    })
}

fn format(face: Face) -> Result<IDWriteTextFormat> {
    if let Some(found) = FORMATS.with(|cache| {
        cache
            .borrow()
            .iter()
            .find(|(f, _)| *f == face)
            .map(|(_, format)| format.clone())
    }) {
        return Ok(found);
    }
    let factory = factory()?;
    let (collection, family) = match face.family {
        Family::Display => display_family(&factory),
    };
    // SAFETY: the family name is a static or collection-owned NUL-terminated string; the locale is a
    // static literal; the collection outlives the call.
    let format = unsafe {
        factory.CreateTextFormat(
            family,
            collection.as_ref(),
            DWRITE_FONT_WEIGHT(face.weight),
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            face.size,
            w!("en-us"),
        )?
    };
    FORMATS.with(|cache| cache.borrow_mut().push((face, format.clone())));
    Ok(format)
}

/// A laid-out run of text with its measured size.
pub struct Layout {
    inner: IDWriteTextLayout,
    width: f32,
    height: f32,
}

impl Layout {
    /// Lays out `text` in `face`, wrapped at `wrap_width` DIPs; `None` keeps each paragraph on one line.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` call.
    pub fn new(text: &str, face: Face, wrap_width: Option<f32>) -> Result<Self> {
        let inner = create(text, face, wrap_width.unwrap_or(UNBOUNDED))?;
        if wrap_width.is_none() {
            // SAFETY: the layout is live and owned here.
            unsafe { inner.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
        }
        Self::measured(inner)
    }

    /// Lays out `text` on one line no wider than `max_width` DIPs, cut with an ellipsis when longer
    /// (the C# `TextTrimming="CharacterEllipsis"`).
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` call.
    pub fn trimmed(text: &str, face: Face, max_width: f32) -> Result<Self> {
        let inner = create(text, face, max_width.max(1.0))?;
        let factory = factory()?;
        let format = format(face)?;
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        // SAFETY: the layout, format and sign are live; the trimming options are passed by reference.
        unsafe {
            inner.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let sign = factory.CreateEllipsisTrimmingSign(&format)?;
            inner.SetTrimming(&raw const trimming, &sign)?;
        }
        let mut layout = Self::measured(inner)?;
        layout.width = layout.width.min(max_width);
        Ok(layout)
    }

    fn measured(inner: IDWriteTextLayout) -> Result<Self> {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid out-pointer for the call.
        unsafe { inner.GetMetrics(&raw mut metrics)? };
        Ok(Self {
            inner,
            width: metrics.widthIncludingTrailingWhitespace,
            height: metrics.height,
        })
    }

    /// Measured width in DIPs.
    #[must_use]
    pub const fn width(&self) -> f32 {
        self.width
    }

    /// Measured height in DIPs.
    #[must_use]
    pub const fn height(&self) -> f32 {
        self.height
    }

    /// Caret rectangle `(x, top, height)` in DIPs for the UTF-16 offset `index`.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` call.
    pub fn caret(&self, index: usize) -> Result<(f32, f32, f32)> {
        let mut x = 0.0_f32;
        let mut y = 0.0_f32;
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        // SAFETY: all out-pointers are valid for the call.
        unsafe {
            self.inner.HitTestTextPosition(
                index as u32,
                false,
                &raw mut x,
                &raw mut y,
                &raw mut metrics,
            )?;
        }
        Ok((x, y, metrics.height))
    }

    /// The UTF-16 offset of the character nearest to `(x, y)` in DIPs (a point past the end maps to the end).
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` call.
    pub fn hit(&self, x: f32, y: f32) -> Result<usize> {
        let mut trailing = windows::core::BOOL(0);
        let mut inside = windows::core::BOOL(0);
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        // SAFETY: all out-pointers are valid for the call.
        unsafe {
            self.inner
                .HitTestPoint(x, y, &raw mut trailing, &raw mut inside, &raw mut metrics)?;
        }
        let after = if trailing.as_bool() {
            metrics.length
        } else {
            0
        };
        Ok((metrics.textPosition + after) as usize)
    }

    /// Rectangles `(left, top, width, height)` in DIPs covering the UTF-16 range `start..start+len`.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` call.
    pub fn selection_rects(&self, start: usize, len: usize) -> Result<Vec<(f32, f32, f32, f32)>> {
        let mut count = 0_u32;
        // SAFETY: a count query with no buffer; DirectWrite reports the size it needs.
        let probe = unsafe {
            self.inner
                .HitTestTextRange(start as u32, len as u32, 0.0, 0.0, None, &raw mut count)
        };
        match probe {
            Ok(()) => return Ok(Vec::new()),
            Err(e) if e.code() == HRESULT::from_win32(ERROR_INSUFFICIENT_BUFFER.0) => {}
            Err(e) => return Err(e),
        }
        let mut metrics = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
        // SAFETY: the buffer holds the `count` entries DirectWrite asked for.
        unsafe {
            self.inner.HitTestTextRange(
                start as u32,
                len as u32,
                0.0,
                0.0,
                Some(&mut metrics),
                &raw mut count,
            )?;
        }
        metrics.truncate(count as usize);
        Ok(metrics
            .iter()
            .map(|m| (m.left, m.top, m.width, m.height))
            .collect())
    }

    /// Draws the layout with its top-left corner at `origin` in `color`.
    ///
    /// # Errors
    /// Returns the failing brush or drawing call.
    pub fn draw(&self, cx: &DrawCx<'_>, origin: (f32, f32), color: Color) -> Result<()> {
        let brush = cx.brush(color)?;
        // SAFETY: drawing between BeginDraw/EndDraw on a live context with live resources.
        unsafe {
            cx.dc.DrawTextLayout(
                Vector2 {
                    X: origin.0,
                    Y: origin.1,
                },
                &self.inner,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    /// Applies `style` to the UTF-16 range `start..start + len`.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` call.
    pub fn style_range(&self, start: usize, len: usize, style: RangeStyle) -> Result<()> {
        let range = DWRITE_TEXT_RANGE {
            startPosition: start as u32,
            length: len as u32,
        };
        // SAFETY: the layout is live and the range is passed by value.
        unsafe {
            match style {
                RangeStyle::Underline => self.inner.SetUnderline(true, range)?,
            }
        }
        Ok(())
    }
}

fn create(text: &str, face: Face, width: f32) -> Result<IDWriteTextLayout> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let format = format(face)?;
    let factory = factory()?;
    // SAFETY: `units` and `format` outlive the call; the factory is live.
    unsafe { factory.CreateTextLayout(&units, &format, width, UNBOUNDED) }
}

/// Fills `rect` `(left, top, width, height)` with `color`, for selections and carets.
///
/// # Errors
/// Returns the failing brush call.
pub fn fill_rect(cx: &DrawCx<'_>, rect: (f32, f32, f32, f32), color: Color) -> Result<()> {
    let brush = cx.brush(color)?;
    let shape = D2D_RECT_F {
        left: rect.0,
        top: rect.1,
        right: rect.0 + rect.2,
        bottom: rect.1 + rect.3,
    };
    // SAFETY: drawing between BeginDraw/EndDraw on a live context.
    unsafe { cx.dc.FillRectangle(&raw const shape, &brush) };
    Ok(())
}

/// Styling applied to a sub-range of a [`Layout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeStyle {
    /// Underlined (an input method's composition).
    Underline,
}
