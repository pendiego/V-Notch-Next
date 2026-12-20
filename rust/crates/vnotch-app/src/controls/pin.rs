//! Always on top: pins the window that had focus before the notch opened, and unpins it on the next press.

#[cfg(windows)]
use std::sync::atomic::{AtomicIsize, Ordering};

#[cfg(windows)]
static LAST_FOREIGN: AtomicIsize = AtomicIsize::new(0);

/// A window this app pinned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    /// Raw `HWND` value.
    pub hwnd: isize,
    /// Owning process id, checked before unpinning.
    pub pid: u32,
    /// Owning thread id, checked before unpinning.
    pub thread: u32,
    /// Window title shown on the tile.
    pub title: String,
}

impl Pinned {
    /// Whether the pinned window still exists and belongs to the same process and thread.
    #[cfg(windows)]
    #[must_use]
    pub fn still_exists(&self) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        let hwnd = self.hwnd as windows_sys::Win32::Foundation::HWND;
        let mut pid = 0u32;
        // SAFETY: `pid` is valid stack memory and `hwnd` is checked by the call.
        let thread = unsafe { GetWindowThreadProcessId(hwnd, &raw mut pid) };
        thread != 0 && thread == self.thread && pid == self.pid
    }

    /// Linux has no window pinning backend; a pinned window never outlives the request there.
    #[cfg(not(windows))]
    #[must_use]
    pub fn still_exists(&self) -> bool {
        false
    }
}

/// Remembers the current foreground window when it belongs to another process.
pub fn capture_foreground() {
    #[cfg(windows)]
    {
        let Some(hwnd) = raw_foreground() else {
            return;
        };
        if !is_own(hwnd) {
            LAST_FOREIGN.store(hwnd, Ordering::Relaxed);
        }
    }
}

#[cfg(not(windows))]
pub fn capture_foreground() {}

#[cfg(windows)]
fn raw_foreground() -> Option<isize> {
    let hwnd = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    (!hwnd.is_null()).then(|| hwnd as isize)
}

#[cfg(windows)]
fn pid_of(hwnd: isize) -> u32 {
    let mut pid = 0u32;
    // SAFETY: `pid` is valid stack memory and `hwnd` is checked by the call.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(
            hwnd as windows_sys::Win32::Foundation::HWND,
            &raw mut pid,
        );
    }
    pid
}

#[cfg(windows)]
fn is_own(hwnd: isize) -> bool {
    pid_of(hwnd) == std::process::id()
}

/// The window that had focus before the notch opened, as a raw `HWND`: the current foreground window when it is not
/// this app's, else the last foreign foreground window remembered by [`capture_foreground`].
#[cfg(windows)]
#[must_use]
pub fn foreground_target() -> Option<isize> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
    capture_foreground();
    if let Some(hwnd) = raw_foreground().filter(|&hwnd| !is_own(hwnd)) {
        return Some(hwnd);
    }
    let last = LAST_FOREIGN.load(Ordering::Relaxed);
    // SAFETY: `IsWindow` only inspects the handle.
    (last != 0 && unsafe { IsWindow(last as HWND) } != 0).then_some(last)
}

/// Linux has no foreground window.
#[cfg(not(windows))]
#[must_use]
pub fn foreground_target() -> Option<isize> {
    None
}

/// Window title, empty when Windows refuses it.
#[cfg(windows)]
fn title_of(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut buf = [0u16; 256];
    // SAFETY: `buf` is valid stack memory for the length passed.
    let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), i32::try_from(buf.len()).unwrap_or(256)) };
    let len = usize::try_from(len).unwrap_or(0).min(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Window class, empty when Windows refuses it.
#[cfg(windows)]
fn class_of(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 64];
    // SAFETY: `buf` is valid stack memory for the length passed.
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), i32::try_from(buf.len()).unwrap_or(64)) };
    let len = usize::try_from(len).unwrap_or(0).min(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Unpins or pins `target`, or unpins the window in `pinned` when it still exists. Returns the new pin, `None` when
/// the press unpinned; an error message when the window cannot be pinned.
///
/// # Errors
/// Returns a message when `target` is not a normal top-level window.
#[cfg(windows)]
pub fn toggle(pinned: &Option<Pinned>, target: isize) -> Result<Option<Pinned>, String> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongW, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST,
        IsWindow, IsWindowVisible, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
        WS_EX_TOPMOST,
    };

    if let Some(current) = pinned
        && current.still_exists()
    {
        let hwnd = current.hwnd as HWND;
        // SAFETY: the window handle came from a tracked window checked by `still_exists`.
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        return Ok(None);
    }
    if target == 0 {
        return Err("no foreground window".to_owned());
    }
    let hwnd = target as HWND;
    // SAFETY: `IsWindow` and `IsWindowVisible` only inspect the handle.
    if unsafe { IsWindow(hwnd) } == 0 || unsafe { IsWindowVisible(hwnd) } == 0 {
        return Err("the window is not visible".to_owned());
    }
    let mut pid = 0u32;
    // SAFETY: `pid` is valid stack memory.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, &raw mut pid) };
    if pid == std::process::id() {
        return Err("cannot pin a window of this app".to_owned());
    }
    if matches!(
        class_of(hwnd).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd"
    ) {
        return Err("the desktop and taskbar cannot be pinned".to_owned());
    }
    // SAFETY: reading the extended style of an existing window.
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    let make_topmost = ex_style & WS_EX_TOPMOST == 0;
    let insert_after = if make_topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    // SAFETY: the handle is a live top-level window; the call changes only the z-order.
    if unsafe {
        SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    } == 0
    {
        return Err("SetWindowPos failed".to_owned());
    }
    if !make_topmost {
        return Ok(None);
    }
    Ok(Some(Pinned {
        hwnd: target,
        pid,
        thread,
        title: title_of(hwnd),
    }))
}

/// Linux has no window pinning backend.
///
/// # Errors
/// Always fails on this platform.
#[cfg(not(windows))]
pub fn toggle(_pinned: &Option<Pinned>, _target: isize) -> Result<Option<Pinned>, String> {
    Err("unsupported on this platform".to_owned())
}
