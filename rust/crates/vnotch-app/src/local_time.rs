//! Unix-second helpers for the AI page: .NET UTC ticks (the core's time base), local wall time and
//! culture-formatted clock text.

use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// .NET `DateTime.UtcNow.Ticks` at the Unix epoch.
const DOTNET_UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
/// Windows `FILETIME` value at the Unix epoch (100 ns units since 1601).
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

/// Short local time in `culture` without seconds, e.g. `3:45 PM` for `en-US` (.NET `"t"`).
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

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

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
