//! Immediate-mode drawing helpers handed to widgets, plus the widget contract.

#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
    ID2D1DeviceContext, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
#[cfg(windows)]
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_TEXT_RANGE,
};
#[cfg(windows)]
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_HEAVY, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_LINE_SPACING_METHOD_UNIFORM,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteFactory,
    IDWriteTextFormat, IDWriteTextLayout,
};
#[cfg(windows)]
use windows::core::{PCWSTR, Result, w};

#[cfg(windows)]
use crate::fonts::Fonts;
#[cfg(windows)]
use crate::icons::PathCache;
#[cfg(windows)]
use windows_numerics::{Matrix3x2, Vector2};
#[cfg(windows)]
use windows_sys::Win32::Foundation::SYSTEMTIME;
#[cfg(windows)]
use windows_sys::Win32::Globalization::GetDateFormatEx;
#[cfg(windows)]
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// 8-bit RGBA ink; alpha composes with the widget's fade.
#[derive(Debug, Clone, Copy)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);

impl Color {
    /// Opaque white (`UiPalette.PrimaryColor`).
    pub const WHITE: Self = Self(255, 255, 255, 255);
}

/// Stroke width and ink of a line.
#[derive(Debug, Clone, Copy)]
pub struct Stroke {
    /// Width in pixels.
    pub width: f32,
    /// Ink.
    pub color: Color,
}

/// Font size and ink of a text run.
#[derive(Debug, Clone, Copy)]
pub struct TextStyle {
    /// Font size in pixels.
    pub size: f32,
    /// Ink.
    pub color: Color,
}

/// Font weights the widgets use.
#[derive(Debug, Clone, Copy)]
pub enum Weight {
    /// `FontWeights.Bold`.
    Bold,
    /// `FontWeights.Heavy`.
    Heavy,
    /// `FontWeights.Normal`, for running text such as the note body.
    Regular,
    /// Pill text: the "Segoe UI" family at Bold, which matches the reference's text weight and idle clock width.
    PillText,
}

#[cfg(windows)]
impl Weight {
    const fn dwrite(self) -> DWRITE_FONT_WEIGHT {
        match self {
            Self::Bold | Self::PillText => DWRITE_FONT_WEIGHT_BOLD,
            Self::Heavy => DWRITE_FONT_WEIGHT_HEAVY,
            Self::Regular => DWRITE_FONT_WEIGHT_NORMAL,
        }
    }
}

/// Placement and layout options for [`DrawCx::text_with`].
#[derive(Debug, Clone, Copy)]
pub struct TextOptions {
    /// Which side of the anchor point the block grows toward.
    pub anchor: Anchor,
    /// `FontStyle="Italic"` (synthesized when the family has no italic face).
    pub italic: bool,
    /// `MaxWidth` in pixels with `TextTrimming="CharacterEllipsis"`.
    pub max_width: Option<f32>,
}

/// A block of (possibly multi-line) text that is shrunk, never enlarged, to fit a box.
#[derive(Debug, Clone, Copy)]
pub struct FitText<'a> {
    /// Text; lines separated by `\n`.
    pub text: &'a str,
    /// Font size in pixels.
    pub size: f32,
    /// Uniform line height in pixels.
    pub line_height: f32,
    /// Font weight.
    pub weight: Weight,
    /// Ink.
    pub color: Color,
    /// Center each line (otherwise left-aligned).
    pub centered: bool,
}

/// Horizontal anchor of a text block at its anchor point.
#[derive(Debug, Clone, Copy)]
pub enum Anchor {
    /// The block starts at the point.
    Left,
    /// The block is centered on the point.
    Center,
    /// The block ends at the point.
    Right,
}

/// Wall-clock time of the current frame.
#[derive(Debug, Clone, Copy)]
pub struct LocalTime {
    /// Hour `0..=23`.
    pub hour: i32,
    /// Minute `0..=59`.
    pub minute: i32,
    /// Second `0..=59`.
    pub second: i32,
    /// Millisecond `0..=999`.
    pub millisecond: i32,
    /// Day of month `1..=31`.
    pub day: i32,
    /// Month `1..=12`.
    pub month: i32,
    /// Year.
    pub year: i32,
}

#[cfg(windows)]
impl LocalTime {
    /// Reads the local time from the OS.
    #[must_use]
    pub fn now() -> Self {
        // SAFETY: SYSTEMTIME is plain data and `GetLocalTime` fills it completely.
        let t = unsafe {
            let mut t = std::mem::zeroed();
            GetLocalTime(&raw mut t);
            t
        };
        Self {
            hour: i32::from(t.wHour),
            minute: i32::from(t.wMinute),
            second: i32::from(t.wSecond),
            millisecond: i32::from(t.wMilliseconds),
            day: i32::from(t.wDay),
            month: i32::from(t.wMonth),
            year: i32::from(t.wYear),
        }
    }

    fn first_of_month(&self) -> DateParts {
        DateParts {
            year: self.year,
            month: self.month,
            day: 1,
            weekday: 0,
        }
    }

    /// Abbreviated month name (`MMM`) in `culture`, e.g. `Dec` for `en-US`.
    #[must_use]
    pub fn month_abbreviation(&self, culture: &str) -> String {
        format_date(culture, self.first_of_month(), &wide_nul("MMM"))
    }

    /// Full month name (`MMMM`) in `culture`, e.g. `December` for `en-US`.
    #[must_use]
    pub fn month_name(&self, culture: &str) -> String {
        format_date(culture, self.first_of_month(), &wide_nul("MMMM"))
    }
}

#[cfg(not(windows))]
impl LocalTime {
    /// Reads the local time through the C library, so the zone and DST match the desktop's.
    #[must_use]
    pub fn now() -> Self {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let secs = since.as_secs() as i64;
        // SAFETY: `Tm` is plain C data and all-zero bits are a valid value of it.
        let mut tm: Tm = unsafe { std::mem::zeroed() };
        // SAFETY: `secs` and `tm` outlive the call; `localtime_r` writes the whole `tm` when it returns non-null.
        let filled = unsafe { localtime_r(&raw const secs, &raw mut tm) };
        assert!(!filled.is_null(), "localtime_r failed for the current time");
        Self {
            hour: tm.hour,
            minute: tm.min,
            second: tm.sec,
            millisecond: since.subsec_millis() as i32,
            day: tm.mday,
            month: tm.mon + 1,
            year: tm.year + 1900,
        }
    }

    /// Abbreviated month name; the Linux build uses English names.
    #[must_use]
    pub fn month_abbreviation(&self, _culture: &str) -> String {
        name(&MONTH_ABBREVIATIONS, self.month - 1)
    }

    /// Full month name; the Linux build uses English names.
    #[must_use]
    pub fn month_name(&self, _culture: &str) -> String {
        name(&MONTH_NAMES, self.month - 1)
    }
}

/// `struct tm` of the C library, laid out as glibc and musl do on Linux.
#[cfg(not(windows))]
#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    _wday: i32,
    _yday: i32,
    _isdst: i32,
    _gmtoff: std::ffi::c_long,
    _zone: *const std::ffi::c_char,
}

#[cfg(not(windows))]
unsafe extern "C" {
    fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
}

/// English names for the Linux build, which has no culture-aware date formatter.
#[cfg(not(windows))]
const MONTH_NAMES: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

#[cfg(not(windows))]
const MONTH_ABBREVIATIONS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[cfg(not(windows))]
const WEEKDAY_ABBREVIATIONS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// The `index`-th entry of a name table, empty when out of range.
#[cfg(not(windows))]
fn name(names: &[&str], index: i32) -> String {
    usize::try_from(index)
        .ok()
        .and_then(|i| names.get(i))
        .map_or_else(String::new, |s| (*s).to_owned())
}

/// Abbreviated month name for `month` (1 to 12); the Linux build uses English names.
#[cfg(not(windows))]
#[must_use]
pub fn month_abbreviation(_culture: &str, month: i32) -> String {
    name(&MONTH_ABBREVIATIONS, month - 1)
}

/// Abbreviated month name (`MMM`) in `culture` for `month` (1 to 12).
#[cfg(windows)]
#[must_use]
pub fn month_abbreviation(culture: &str, month: i32) -> String {
    let date = DateParts {
        year: 2001,
        month,
        day: 1,
        weekday: 0,
    };
    format_date(culture, date, &wide_nul("MMM"))
}

/// Abbreviated weekday name; `weekday` is `0` for Sunday. The Linux build uses English names.
#[cfg(not(windows))]
#[must_use]
pub fn weekday_abbreviation(_culture: &str, weekday: i32) -> String {
    name(&WEEKDAY_ABBREVIATIONS, weekday)
}

/// Abbreviated weekday name (`ddd`) in `culture`; `weekday` is `0` for Sunday.
#[cfg(windows)]
#[must_use]
pub fn weekday_abbreviation(culture: &str, weekday: i32) -> String {
    let date = DateParts {
        day: SUNDAY.day + weekday,
        weekday,
        ..SUNDAY
    };
    format_date(culture, date, &wide_nul("ddd"))
}

#[cfg(windows)]
fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A known Sunday; adding `n` to its day gives weekday `n`.
#[cfg(windows)]
const SUNDAY: DateParts = DateParts {
    year: 2023,
    month: 1,
    day: 1,
    weekday: 0,
};

/// A calendar date for `GetDateFormatEx`.
#[cfg(windows)]
#[derive(Clone, Copy)]
struct DateParts {
    year: i32,
    month: i32,
    day: i32,
    weekday: i32,
}

#[cfg(windows)]
fn format_date(culture: &str, parts: DateParts, format: &[u16]) -> String {
    let locale = wide_nul(culture);
    let field = |v: i32| u16::try_from(v).unwrap_or(1);
    let date = SYSTEMTIME {
        wYear: field(parts.year),
        wMonth: field(parts.month),
        wDayOfWeek: field(parts.weekday),
        wDay: field(parts.day),
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    let mut buf = [0u16; 48];
    // SAFETY: `date`, the NUL-terminated locale and format outlive the call; `buf` is writable for its length.
    let written = unsafe {
        GetDateFormatEx(
            locale.as_ptr(),
            0,
            &raw const date,
            format.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as i32,
            std::ptr::null(),
        )
    };
    match usize::try_from(written) {
        Ok(n) if n > 1 => String::from_utf16_lossy(&buf[..n - 1]),
        _ => String::new(),
    }
}

/// A font family and weight; `text` selects the notch's text font rather than an icon font.
#[cfg(windows)]
#[derive(Clone, Copy)]
struct Face {
    font: PCWSTR,
    weight: DWRITE_FONT_WEIGHT,
    text: bool,
}

/// A text run drawn centered on a point.
#[cfg(windows)]
struct CenteredRun<'a> {
    text: &'a str,
    center: (f32, f32),
    style: TextStyle,
    face: Face,
}

/// Everything a widget needs to draw one frame. Lengths are physical pixels.
#[cfg(windows)]
pub struct DrawCx<'a> {
    /// Direct2D context, already between `BeginDraw` and `EndDraw`.
    pub dc: &'a ID2D1DeviceContext,
    /// Shared `DirectWrite` factory.
    pub dwrite: &'a IDWriteFactory,
    /// Stroke style with round caps.
    pub round: &'a ID2D1StrokeStyle,
    /// Geometries of the icons drawn so far.
    pub paths: &'a PathCache,
    /// The notch's text font (SF Pro Display when bundled).
    pub fonts: &'a Fonts,
    /// DIP to pixel scale of the monitor.
    pub scale: f32,
    /// Fade applied to everything the widget draws, `0..=1`.
    pub alpha: f32,
}

/// Something that draws itself inside the expanded notch.
#[cfg(windows)]
pub trait Widget {
    /// Draws into `area` (window pixels).
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<()>;

    /// Draws what stays visible while the notch is collapsed (the compact pill); draws nothing by default.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    fn draw_collapsed(&self, _cx: &DrawCx<'_>, _area: D2D_RECT_F, _time: &LocalTime) -> Result<()> {
        Ok(())
    }
}

#[cfg(windows)]
impl DrawCx<'_> {
    pub(crate) fn brush(&self, c: Color) -> Result<ID2D1SolidColorBrush> {
        let color = D2D1_COLOR_F {
            r: f32::from(c.0) / 255.0,
            g: f32::from(c.1) / 255.0,
            b: f32::from(c.2) / 255.0,
            a: f32::from(c.3) / 255.0 * self.alpha,
        };
        // SAFETY: `color` outlives the call; no brush properties are supplied.
        unsafe { self.dc.CreateSolidColorBrush(&raw const color, None) }
    }

    /// Strokes a line with round caps.
    ///
    /// # Errors
    /// Returns the failing brush creation.
    pub fn line(&self, from: (f32, f32), to: (f32, f32), stroke: Stroke) -> Result<()> {
        let brush = self.brush(stroke.color)?;
        // SAFETY: drawing between BeginDraw/EndDraw on a live context.
        unsafe {
            self.dc.DrawLine(
                Vector2 {
                    X: from.0,
                    Y: from.1,
                },
                Vector2 { X: to.0, Y: to.1 },
                &brush,
                stroke.width,
                self.round,
            );
        }
        Ok(())
    }

    /// Fills a rounded rectangle given as `(left, top, width, height)`.
    ///
    /// # Errors
    /// Returns the failing brush creation.
    pub fn rounded_rect(
        &self,
        rect: (f32, f32, f32, f32),
        radius: f32,
        color: Color,
    ) -> Result<()> {
        let brush = self.brush(color)?;
        let shape = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.0,
                top: rect.1,
                right: rect.0 + rect.2,
                bottom: rect.1 + rect.3,
            },
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: drawing between BeginDraw/EndDraw on a live context.
        unsafe { self.dc.FillRoundedRectangle(&raw const shape, &brush) };
        Ok(())
    }

    /// Fills a circle.
    ///
    /// # Errors
    /// Returns the failing brush creation.
    pub fn circle(&self, center: (f32, f32), radius: f32, color: Color) -> Result<()> {
        let brush = self.brush(color)?;
        let shape = D2D1_ELLIPSE {
            point: Vector2 {
                X: center.0,
                Y: center.1,
            },
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: drawing between BeginDraw/EndDraw on a live context.
        unsafe { self.dc.FillEllipse(&raw const shape, &brush) };
        Ok(())
    }

    /// Fills an ellipse with radii `radii` (`x`, `y`) around `center`.
    ///
    /// # Errors
    /// Returns the failing brush creation.
    pub fn ellipse(&self, center: (f32, f32), radii: (f32, f32), color: Color) -> Result<()> {
        let brush = self.brush(color)?;
        let shape = D2D1_ELLIPSE {
            point: Vector2 {
                X: center.0,
                Y: center.1,
            },
            radiusX: radii.0,
            radiusY: radii.1,
        };
        // SAFETY: drawing between BeginDraw/EndDraw on a live context.
        unsafe { self.dc.FillEllipse(&raw const shape, &brush) };
        Ok(())
    }

    /// Scales everything drawn by `f` by `factor` around `center`.
    ///
    /// # Errors
    /// Propagates the error of `f`; the transform is reset to identity either way.
    pub fn scaled(
        &self,
        factor: f32,
        center: (f32, f32),
        f: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        if (factor - 1.0).abs() < 1e-6 {
            return f();
        }
        let matrix = Matrix3x2 {
            M11: factor,
            M12: 0.0,
            M21: 0.0,
            M22: factor,
            M31: center.0 * (1.0 - factor),
            M32: center.1 * (1.0 - factor),
        };
        // SAFETY: setting the transform on a live context; restored below.
        unsafe { self.dc.SetTransform(&raw const matrix) };
        let result = f();
        let identity = Matrix3x2::identity();
        // SAFETY: live context between BeginDraw/EndDraw; the matrix outlives the call.
        unsafe { self.dc.SetTransform(&raw const identity) };
        result
    }

    /// Rotates everything drawn by `f` clockwise by `degrees` around `center`.
    ///
    /// # Errors
    /// Propagates the error of `f`; the transform is reset to identity either way.
    pub fn rotated(
        &self,
        degrees: f32,
        center: (f32, f32),
        f: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let matrix = Matrix3x2 {
            M11: cos,
            M12: sin,
            M21: -sin,
            M22: cos,
            M31: center.0 - center.0 * cos + center.1 * sin,
            M32: center.1 - center.0 * sin - center.1 * cos,
        };
        // SAFETY: setting the transform on a live context; restored below.
        unsafe { self.dc.SetTransform(&raw const matrix) };
        let result = f();
        let identity = Matrix3x2::identity();
        // SAFETY: live context between BeginDraw/EndDraw; the matrix outlives the call.
        unsafe { self.dc.SetTransform(&raw const identity) };
        result
    }

    /// Draws `text` bold and centered on `center`.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` / brush call.
    pub fn text_centered(&self, text: &str, center: (f32, f32), style: TextStyle) -> Result<()> {
        let face = Face {
            font: self.fonts.family(),
            weight: DWRITE_FONT_WEIGHT_BOLD,
            text: true,
        };
        self.draw_centered(&CenteredRun {
            text,
            center,
            style,
            face,
        })
    }

    /// Draws one `Segoe Fluent Icons` glyph centered on `center`.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` / brush call.
    pub fn glyph(&self, glyph: char, center: (f32, f32), style: TextStyle) -> Result<()> {
        let mut buf = [0u8; 4];
        let face = Face {
            font: w!("Segoe Fluent Icons"),
            weight: DWRITE_FONT_WEIGHT_NORMAL,
            text: false,
        };
        self.draw_centered(&CenteredRun {
            text: glyph.encode_utf8(&mut buf),
            center,
            style,
            face,
        })
    }

    /// A centred text format for `face` at `size` pixels; the notch's text face uses the bundled collection.
    fn centred_format(&self, face: Face, size: f32) -> Result<IDWriteTextFormat> {
        let collection = if face.text {
            self.fonts.collection()
        } else {
            None
        };
        // SAFETY: plain COM calls on live objects with static, NUL-terminated font names.
        unsafe {
            let format = self.dwrite.CreateTextFormat(
                face.font,
                collection,
                face.weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            Ok(format)
        }
    }

    fn draw_centered(&self, run: &CenteredRun<'_>) -> Result<()> {
        let brush = self.brush(run.style.color)?;
        let size = run.style.size;
        let units: Vec<u16> = run.text.encode_utf16().collect();
        let half = size * 3.0;
        let bounds = D2D_RECT_F {
            left: run.center.0 - half,
            top: run.center.1 - half,
            right: run.center.0 + half,
            bottom: run.center.1 + half,
        };
        let format = self.centred_format(run.face, size)?;
        // SAFETY: plain COM calls on live objects; the units and bounds outlive the call.
        unsafe {
            self.dc.DrawText(
                &units,
                &format,
                &raw const bounds,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    /// Advance width of `block` in pixels, before any fit scaling.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` call.
    pub fn text_width(&self, block: &FitText<'_>) -> Result<f32> {
        Ok(self.layout_text(block, None)?.1)
    }

    /// Lays `block` out at `wrap_width` pixels (or unwrapped) and returns the layout with its width and height.
    pub(crate) fn layout_text(
        &self,
        block: &FitText<'_>,
        wrap_width: Option<f32>,
    ) -> Result<(IDWriteTextLayout, f32, f32)> {
        self.layout_styled(block, DWRITE_FONT_STYLE_NORMAL, wrap_width)
    }

    /// Draws a layout from [`Self::layout_text`] with its top-left corner at `at` in `color`.
    pub(crate) fn draw_layout(
        &self,
        at: (f32, f32),
        layout: &IDWriteTextLayout,
        color: Color,
    ) -> Result<()> {
        let brush = self.brush(color)?;
        // SAFETY: drawing between BeginDraw/EndDraw on a live context; the layout and brush outlive the call.
        unsafe {
            self.dc.DrawTextLayout(
                Vector2 { X: at.0, Y: at.1 },
                layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    fn layout_styled(
        &self,
        block: &FitText<'_>,
        style: DWRITE_FONT_STYLE,
        wrap_width: Option<f32>,
    ) -> Result<(IDWriteTextLayout, f32, f32)> {
        let units: Vec<u16> = block.text.encode_utf16().collect();
        let format = self.text_format(block, style)?;
        // SAFETY: plain COM calls on live objects.
        unsafe {
            let layout = self.dwrite.CreateTextLayout(
                &units,
                &format,
                wrap_width.unwrap_or(4096.0),
                4096.0,
            )?;
            if matches!(block.weight, Weight::PillText) {
                // The reference's pill numerals are tabular, so `15:48` and `24:59` share their digit widths.
                let typography = self.dwrite.CreateTypography()?;
                typography.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                })?;
                let length = u32::try_from(units.len()).unwrap_or(u32::MAX);
                layout.SetTypography(
                    Some(&typography),
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length,
                    },
                )?;
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&raw mut metrics)?;
            if wrap_width.is_none() {
                layout.SetMaxWidth(metrics.widthIncludingTrailingWhitespace)?;
            }
            Ok((
                layout,
                metrics.widthIncludingTrailingWhitespace,
                metrics.height,
            ))
        }
    }

    /// The text format for `block`: font, size, weight, alignment and uniform line spacing.
    fn text_format(
        &self,
        block: &FitText<'_>,
        style: DWRITE_FONT_STYLE,
    ) -> Result<IDWriteTextFormat> {
        // SAFETY: plain COM calls on live objects with a static, NUL-terminated font name.
        unsafe {
            let (family, collection) = match block.weight {
                Weight::PillText => (w!("Segoe UI"), None),
                _ => (self.fonts.family(), self.fonts.collection()),
            };
            let format = self.dwrite.CreateTextFormat(
                family,
                collection,
                block.weight.dwrite(),
                style,
                DWRITE_FONT_STRETCH_NORMAL,
                block.size,
                w!("en-us"),
            )?;
            format.SetTextAlignment(if block.centered {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            })?;
            format.SetLineSpacing(
                DWRITE_LINE_SPACING_METHOD_UNIFORM,
                block.line_height,
                block.line_height * 0.8,
            )?;
            Ok(format)
        }
    }

    /// Draws `block` scaled down to fit `max` `(width, height)` and centered on `center`.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` / brush call.
    pub fn text_fit(&self, block: &FitText<'_>, center: (f32, f32), max: (f32, f32)) -> Result<()> {
        let brush = self.brush(block.color)?;
        let (layout, width, height) = self.layout_text(block, None)?;
        if width <= 0.0 || height <= 0.0 {
            return Ok(());
        }
        let fit = (max.0 / width).min(max.1 / height).min(1.0);
        let matrix = Matrix3x2 {
            M11: fit,
            M12: 0.0,
            M21: 0.0,
            M22: fit,
            M31: center.0 - width * fit / 2.0,
            M32: center.1 - height * fit / 2.0,
        };
        let identity = Matrix3x2::identity();
        // SAFETY: drawing between BeginDraw/EndDraw on a live context; the transform is restored.
        unsafe {
            self.dc.SetTransform(&raw const matrix);
            self.dc.DrawTextLayout(
                Vector2 { X: 0.0, Y: 0.0 },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            self.dc.SetTransform(&raw const identity);
        }
        Ok(())
    }

    /// Draws `block` wrapped at `width` with its top-left corner at `at`; returns the drawn height.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` / brush call.
    pub fn text_wrapped(&self, block: &FitText<'_>, at: (f32, f32), width: f32) -> Result<f32> {
        let brush = self.brush(block.color)?;
        let (layout, _, height) = self.layout_text(block, Some(width))?;
        // SAFETY: drawing between BeginDraw/EndDraw on a live context.
        unsafe {
            self.dc.DrawTextLayout(
                Vector2 { X: at.0, Y: at.1 },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(height)
    }

    /// A context whose ink is scaled by `factor` on top of the current fade.
    #[must_use]
    pub fn faded(&self, factor: f32) -> DrawCx<'_> {
        DrawCx {
            dc: self.dc,
            dwrite: self.dwrite,
            round: self.round,
            paths: self.paths,
            fonts: self.fonts,
            scale: self.scale,
            alpha: self.alpha * factor,
        }
    }

    /// Runs `f` with drawing clipped to `rect` (window pixels).
    ///
    /// # Errors
    /// Propagates the error of `f`; the clip is popped either way.
    pub fn clipped(&self, rect: D2D_RECT_F, f: impl FnOnce() -> Result<()>) -> Result<()> {
        // SAFETY: the clip is pushed and popped on the live context between BeginDraw/EndDraw.
        unsafe {
            self.dc
                .PushAxisAlignedClip(&raw const rect, D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let result = f();
        // SAFETY: pairs the push above on the same context.
        unsafe { self.dc.PopAxisAlignedClip() };
        result
    }

    /// Draws `block` unscaled with its vertical center on `at.1` and horizontally placed by `anchor`.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` / brush call.
    pub fn text_anchored(&self, block: &FitText<'_>, at: (f32, f32), anchor: Anchor) -> Result<()> {
        let brush = self.brush(block.color)?;
        let (layout, width, height) = self.layout_text(block, None)?;
        let left = match anchor {
            Anchor::Left => at.0,
            Anchor::Center => at.0 - width / 2.0,
            Anchor::Right => at.0 - width,
        };
        // SAFETY: drawing between BeginDraw/EndDraw on a live context.
        unsafe {
            self.dc.DrawTextLayout(
                Vector2 {
                    X: left,
                    Y: at.1 - height / 2.0,
                },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    /// Lays `block` out with `options`; returns the layout and its `(width, height)` after trimming.
    fn layout_with(
        &self,
        block: &FitText<'_>,
        options: TextOptions,
    ) -> Result<(IDWriteTextLayout, f32, f32)> {
        let style = if options.italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let (layout, width, height) = self.layout_styled(block, style, None)?;
        let Some(max) = options.max_width.filter(|max| width > *max) else {
            return Ok((layout, width, height));
        };
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        // SAFETY: plain COM calls on live objects; `trimming` outlives the call.
        unsafe {
            let sign = self.dwrite.CreateEllipsisTrimmingSign(&layout)?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            layout.SetTrimming(&raw const trimming, &sign)?;
            layout.SetMaxWidth(max)?;
        }
        Ok((layout, max, height))
    }

    /// Draws `block` like [`Self::text_anchored`], placed, styled and trimmed by `options`; returns the
    /// drawn width.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` / brush call.
    pub fn text_with(
        &self,
        block: &FitText<'_>,
        at: (f32, f32),
        options: TextOptions,
    ) -> Result<f32> {
        let brush = self.brush(block.color)?;
        let (layout, width, height) = self.layout_with(block, options)?;
        let left = match options.anchor {
            Anchor::Left => at.0,
            Anchor::Center => at.0 - width / 2.0,
            Anchor::Right => at.0 - width,
        };
        // SAFETY: drawing between BeginDraw/EndDraw on a live context.
        unsafe {
            self.dc.DrawTextLayout(
                Vector2 {
                    X: left,
                    Y: at.1 - height / 2.0,
                },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(width)
    }
}
