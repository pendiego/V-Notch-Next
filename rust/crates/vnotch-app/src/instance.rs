//! Per-user single-instance guard, compatible with the legacy .NET shell's mutex name.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken};

use crate::wide::wide;

/// Holds the named mutex for the lifetime of the process.
pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful `CreateMutexW` and is closed exactly once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Returns `Ok(None)` when another instance of the same user already owns the mutex.
///
/// # Errors
/// Returns a message when the user SID or the mutex cannot be obtained.
pub fn acquire() -> Result<Option<InstanceGuard>, String> {
    let name = wide(&format!(
        "Local\\VNotch_SingleInstance_{}",
        current_user_sid()?
    ));
    // SAFETY: `name` is a NUL-terminated UTF-16 buffer that outlives the call.
    let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return Err("CreateMutexW failed".to_owned());
    }
    // SAFETY: reads the calling thread's last-error value immediately after `CreateMutexW`.
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let guard = InstanceGuard(handle);
    Ok(if already { None } else { Some(guard) })
}

fn current_user_sid() -> Result<String, String> {
    let mut token: HANDLE = null_mut();
    // SAFETY: `token` is a valid out-pointer; the pseudo-handle needs no closing.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
        return Err("OpenProcessToken failed".to_owned());
    }
    let result = token_user_sid_string(token);
    // SAFETY: `token` was opened above and is closed once.
    unsafe {
        CloseHandle(token);
    }
    result
}

fn token_user_sid_string(token: HANDLE) -> Result<String, String> {
    let mut needed = 0u32;
    // SAFETY: a null buffer with length 0 asks only for the required size.
    unsafe {
        GetTokenInformation(token, TokenUser, null_mut(), 0, &raw mut needed);
    }
    if needed == 0 {
        return Err("token size query failed".to_owned());
    }
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: `buf` is at least `needed` bytes and writable.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            needed,
            &raw mut needed,
        )
    };
    if ok == 0 {
        return Err("GetTokenInformation failed".to_owned());
    }
    // SAFETY: the buffer now holds an initialized, aligned TOKEN_USER.
    let sid = unsafe { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut raw: *mut u16 = null_mut();
    // SAFETY: `sid` points into `buf`, which is alive; `raw` receives a LocalAlloc'd string.
    if unsafe { ConvertSidToStringSidW(sid, &raw mut raw) } == 0 || raw.is_null() {
        return Err("ConvertSidToStringSidW failed".to_owned());
    }
    let mut len = 0usize;
    // SAFETY: `raw` is NUL-terminated by the API.
    while unsafe { *raw.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `raw[..len]` was just measured as valid initialized memory.
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(raw, len) });
    // SAFETY: ConvertSidToStringSidW documents LocalFree as the release call.
    unsafe {
        LocalFree(raw.cast());
    }
    Ok(text)
}
