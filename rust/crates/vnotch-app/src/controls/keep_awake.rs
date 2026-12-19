//! Keep awake: asks Windows to stay awake and keep the display on until turned off. The execution state belongs to
//! the calling thread, so [`set`] must run on the long-lived controls worker.

/// Turns the keep-awake request on or off for the calling thread.
///
/// # Errors
/// Returns a message when Windows refuses the request.
#[cfg(windows)]
pub fn set(on: bool) -> Result<(), String> {
    let flags = if on {
        windows_sys::Win32::System::Power::ES_CONTINUOUS
            | windows_sys::Win32::System::Power::ES_SYSTEM_REQUIRED
            | windows_sys::Win32::System::Power::ES_DISPLAY_REQUIRED
    } else {
        windows_sys::Win32::System::Power::ES_CONTINUOUS
    };
    // SAFETY: `SetThreadExecutionState` takes the flags and returns the previous state.
    if unsafe { windows_sys::Win32::System::Power::SetThreadExecutionState(flags) } == 0 {
        Err("SetThreadExecutionState failed".to_owned())
    } else {
        Ok(())
    }
}

/// Linux has no keep-awake backend yet.
///
/// # Errors
/// Always fails on this platform.
#[cfg(not(windows))]
pub fn set(_on: bool) -> Result<(), String> {
    Err("unsupported on this platform".to_owned())
}
