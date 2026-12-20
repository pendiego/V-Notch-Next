//! Drawing value types shared by the notch painters (colour, text options, local time and date names).

#[cfg(windows)]
use windows_sys::Win32::Foundation::SYSTEMTIME;
#[cfg(windows)]
use windows_sys::Win32::Globalization::GetDateFormatEx;
#[cfg(windows)]
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// Phosphor glyphs on a 256-unit canvas: copy and check.
pub(crate) const COPY_GLYPH: &str = "M216 32H88a8 8 0 0 0-8 8v40H40a8 8 0 0 0-8 8v128a8 8 0 0 0 8 8h128a8 8 0 0 0 8-8v-40h40a8 8 0 0 0 8-8V40a8 8 0 0 0-8-8m-56 176H48V96h112Zm48-48h-32V88a8 8 0 0 0-8-8H96V48h112Z";
pub(crate) const CHECK_GLYPH: &str = "M229.66 77.66l-128 128a8 8 0 0 1-11.32 0l-56-56a8 8 0 0 1 11.32-11.32L96 188.69L218.34 66.34a8 8 0 0 1 11.32 11.32";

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
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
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
