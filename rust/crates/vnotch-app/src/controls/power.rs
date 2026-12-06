//! Power actions: lock, sleep, restart and shut down. The page asks for a confirming second click before restart and
//! shutdown (see [`super::confirm`]); this module only performs the action.

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, LUID};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::System::Power::SetSuspendState;
use windows_sys::Win32::System::Shutdown::{
    EWX_REBOOT, EWX_SHUTDOWN, ExitWindowsEx, LockWorkStation, SHTDN_REASON_FLAG_PLANNED,
    SHTDN_REASON_MAJOR_APPLICATION,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Locks the workstation.
///
/// # Errors
/// Returns a message when Windows refuses the lock.
pub fn lock() -> Result<(), String> {
    // SAFETY: `LockWorkStation` takes no arguments.
    if unsafe { LockWorkStation() } == 0 {
        return Err("LockWorkStation failed".to_owned());
    }
    Ok(())
}

/// Suspends the system to sleep. Hibernation is not requested.
///
/// # Errors
/// Returns a message when Windows refuses the suspend.
pub fn sleep() -> Result<(), String> {
    // SAFETY: plain flags; the call only requests the power transition.
    if !unsafe { SetSuspendState(false, false, false) } {
        return Err("SetSuspendState failed".to_owned());
    }
    Ok(())
}

/// Restarts the system.
///
/// # Errors
/// Returns a message when the shutdown privilege or the request fails.
pub fn restart() -> Result<(), String> {
    exit_windows(EWX_REBOOT)
}

/// Shuts the system down.
///
/// # Errors
/// Returns a message when the shutdown privilege or the request fails.
pub fn shutdown() -> Result<(), String> {
    exit_windows(EWX_SHUTDOWN)
}

/// Requests `flags` (restart or shutdown) for the whole session.
fn exit_windows(flags: u32) -> Result<(), String> {
    enable_shutdown_privilege()?;
    let reason = SHTDN_REASON_MAJOR_APPLICATION | SHTDN_REASON_FLAG_PLANNED;
    // SAFETY: the process holds `SeShutdownPrivilege` (enabled above); the flags and reason are plain values.
    if unsafe { ExitWindowsEx(flags, reason) } == 0 {
        return Err("ExitWindowsEx failed".to_owned());
    }
    Ok(())
}

/// Enables `SeShutdownPrivilege` on the process token, which restart and shutdown need.
fn enable_shutdown_privilege() -> Result<(), String> {
    let mut token: HANDLE = null_mut();
    // SAFETY: the pseudo-handle from `GetCurrentProcess` is always valid; `token` is a live out-pointer.
    if unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &raw mut token,
        )
    } == 0
    {
        return Err("OpenProcessToken failed".to_owned());
    }
    let result = adjust_shutdown_privilege(token);
    // SAFETY: `token` came from a successful `OpenProcessToken` and is closed once here.
    unsafe { CloseHandle(token) };
    result
}

/// Sets the shutdown privilege on `token` to enabled.
fn adjust_shutdown_privilege(token: HANDLE) -> Result<(), String> {
    let mut luid = LUID {
        LowPart: 0,
        HighPart: 0,
    };
    // SAFETY: `SE_SHUTDOWN_NAME` is a static NUL-terminated name and `luid` is a live out-pointer.
    if unsafe { LookupPrivilegeValueW(std::ptr::null(), SE_SHUTDOWN_NAME, &raw mut luid) } == 0 {
        return Err("LookupPrivilegeValueW failed".to_owned());
    }
    let privileges = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    // SAFETY: `privileges` lives across the call; no previous-state buffer is requested.
    let ok = unsafe {
        AdjustTokenPrivileges(token, 0, &raw const privileges, 0, null_mut(), null_mut())
    };
    // SAFETY: `GetLastError` reads the calling thread's error value.
    if ok == 0 || unsafe { GetLastError() } != 0 {
        return Err("AdjustTokenPrivileges failed".to_owned());
    }
    Ok(())
}
