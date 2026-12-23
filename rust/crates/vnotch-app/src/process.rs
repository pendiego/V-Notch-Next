//! Whether a process with a given executable name is running.

/// Whether a process named `exe` is running.
#[cfg(windows)]
#[must_use]
pub fn running(exe: &str) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    // SAFETY: takes a process snapshot; the handle is closed below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return false;
    }
    // SAFETY: PROCESSENTRY32W is plain data; `dwSize` is set as the API requires.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0);
    // SAFETY: `snap` is a valid snapshot and `entry` a valid, sized out-buffer.
    let mut ok = unsafe { Process32FirstW(snap, &raw mut entry) };
    let mut found = false;
    while ok != 0 {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(exe) {
            found = true;
            break;
        }
        // SAFETY: advances the Toolhelp32 enumeration.
        ok = unsafe { Process32NextW(snap, &raw mut entry) };
    }
    // SAFETY: `snap` is the handle opened above and is closed exactly once.
    unsafe { CloseHandle(snap) };
    found
}

/// Whether a process named `exe` is running; never on this platform.
#[cfg(not(windows))]
#[must_use]
pub fn running(_exe: &str) -> bool {
    false
}
