//! Unix-second helpers for the AI page: .NET UTC ticks (the core's time base), local wall time and
//! culture-formatted clock text.

use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
pub use windows_sys::Win32::Foundation::SYSTEMTIME;
#[cfg(windows)]
use windows_sys::Win32::Foundation::FILETIME;
#[cfg(windows)]
use windows_sys::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
#[cfg(windows)]
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// Local wall-clock fields with the Win32 `SYSTEMTIME` names the callers read.
#[cfg(not(windows))]
#[allow(
    non_camel_case_types,
    non_snake_case,
    reason = "field names match the Win32 SYSTEMTIME that callers read"
)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SYSTEMTIME {
    /// Year.
    pub wYear: u16,
    /// Month, 1 to 12.
    pub wMonth: u16,
    /// Day of the week, 0 (Sunday) to 6.
    pub wDayOfWeek: u16,
    /// Day of the month.
    pub wDay: u16,
    /// Hour, 0 to 23.
    pub wHour: u16,
    /// Minute.
    pub wMinute: u16,
    /// Second.
    pub wSecond: u16,
    /// Millisecond.
    pub wMilliseconds: u16,
}

/// .NET `DateTime.UtcNow.Ticks` at the Unix epoch.
const DOTNET_UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
/// Windows `FILETIME` value at the Unix epoch (100 ns units since 1601).
#[cfg(windows)]
const FILETIME_UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: i64 = 10_000_000;

/// .NET UTC ticks of the Unix instant `unix_sec`.
#[must_use]
pub const fn dotnet_ticks(unix_sec: i64) -> i64 {
    DOTNET_UNIX_EPOCH_TICKS + unix_sec * TICKS_PER_SECOND
}

/// .NET UTC ticks of the current instant.
#[must_use]
pub fn now_dotnet_ticks() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = i64::try_from(since.as_secs()).unwrap_or(0);
    dotnet_ticks(secs) + i64::from(since.subsec_nanos() / 100)
}

/// Current Unix time in whole seconds.
#[must_use]
pub fn now_unix_sec() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// Local wall-clock components of the Unix instant `unix_sec`, or `None` when the OS rejects it.
#[cfg(windows)]
#[must_use]
pub fn local_parts(unix_sec: i64) -> Option<SYSTEMTIME> {
    let ticks = unix_sec
        .checked_mul(TICKS_PER_SECOND)?
        .checked_add(FILETIME_UNIX_EPOCH_TICKS)?;
    let ticks = u64::try_from(ticks).ok()?;
    let utc_ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc: SYSTEMTIME = zeroed_systemtime();
    let mut local: SYSTEMTIME = zeroed_systemtime();
    // SAFETY: `utc_ft` is a valid FILETIME and `utc` is a writable SYSTEMTIME out-parameter.
    let converted = unsafe { FileTimeToSystemTime(&raw const utc_ft, &raw mut utc) != 0 };
    if !converted {
        return None;
    }
    // SAFETY: a null time-zone pointer selects the current zone; `utc` and `local` are valid for the call.
    let shifted = unsafe {
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &raw const utc, &raw mut local) != 0
    };
    shifted.then_some(local)
}

/// Local wall-clock components of the Unix instant `unix_sec`, or `None` when the OS rejects it.
#[cfg(not(windows))]
#[must_use]
pub fn local_parts(unix_sec: i64) -> Option<SYSTEMTIME> {
    tm_parts(unix_sec, localtime_r)
}

/// UTC wall-clock components of the Unix instant `unix_sec`, or `None` when the OS rejects it.
#[cfg(not(windows))]
#[must_use]
pub fn utc_parts(unix_sec: i64) -> Option<SYSTEMTIME> {
    tm_parts(unix_sec, gmtime_r)
}

/// The leading fields and the GMT offset and zone of glibc's and musl's `struct tm` on LP64 targets.
#[cfg(not(windows))]
#[repr(C)]
struct Tm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
    tm_gmtoff: i64,
    tm_zone: *const std::ffi::c_char,
}

#[cfg(not(windows))]
unsafe extern "C" {
    fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
    fn gmtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
}

#[cfg(not(windows))]
fn tm_parts(
    unix_sec: i64,
    convert: unsafe extern "C" fn(*const i64, *mut Tm) -> *mut Tm,
) -> Option<SYSTEMTIME> {
    fn field(v: i32) -> Option<u16> {
        u16::try_from(v).ok()
    }
    let time = unix_sec;
    // SAFETY: `Tm` is plain integers and a pointer, so the all-zero value is valid; `convert` is
    // libc's `localtime_r` or `gmtime_r`, which writes only into `tm` and returns null on failure,
    // with `time` and `tm` valid for the call.
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    if unsafe { convert(&raw const time, &raw mut tm) }.is_null() {
        return None;
    }
    Some(SYSTEMTIME {
        wYear: field(tm.tm_year.checked_add(1900)?)?,
        wMonth: field(tm.tm_mon.checked_add(1)?)?,
        wDayOfWeek: field(tm.tm_wday)?,
        wDay: field(tm.tm_mday)?,
        wHour: field(tm.tm_hour)?,
        wMinute: field(tm.tm_min)?,
        wSecond: field(tm.tm_sec)?,
        wMilliseconds: 0,
    })
}

/// Short local time in `culture` without seconds, e.g. `3:45 PM` for `en-US` (.NET `"t"`).
#[cfg(windows)]
#[must_use]
pub fn short_time(unix_sec: i64, culture: &str) -> String {
    let Some(local) = local_parts(unix_sec) else {
        return String::new();
    };
    let locale = wide_nul(culture);
    let mut buf = [0u16; 64];
    // SAFETY: `local` and the NUL-terminated locale outlive the call; `buf` is writable for its length.
    let written = unsafe {
        GetTimeFormatEx(
            locale.as_ptr(),
            TIME_NOSECONDS,
            &raw const local,
            std::ptr::null(),
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    match usize::try_from(written) {
        Ok(n) if n > 1 => String::from_utf16_lossy(&buf[..n - 1]),
        _ => String::new(),
    }
}

/// Short local time without seconds: `3:45 PM` for `en-US` and 24-hour `15:45` elsewhere.
#[cfg(not(windows))]
#[must_use]
pub fn short_time(unix_sec: i64, culture: &str) -> String {
    let Some(local) = local_parts(unix_sec) else {
        return String::new();
    };
    if culture.starts_with("en-US") {
        let hour = match local.wHour % 12 {
            0 => 12,
            h => h,
        };
        let meridiem = if local.wHour < 12 { "AM" } else { "PM" };
        format!("{hour}:{:02} {meridiem}", local.wMinute)
    } else {
        format!("{:02}:{:02}", local.wHour, local.wMinute)
    }
}

#[cfg(windows)]
fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
const fn zeroed_systemtime() -> SYSTEMTIME {
    SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    }
}
