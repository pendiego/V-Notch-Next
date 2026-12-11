//! Native window dressing for the Slint windows: the dark caption, the application icon, centring,
//! and the wait for a Slint window's native handle, which Slint creates on a later loop turn.

use std::ffi::c_void;
#[cfg(windows)]
use std::mem::{size_of, zeroed};
#[cfg(windows)]
use std::ptr::{null, null_mut};
#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
use slint::winit_030::winit;
use slint::{ComponentHandle, Weak};
#[cfg(windows)]
use slint::Timer;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, POINT, RECT};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, ICON_BIG, ICON_SMALL, LoadIconW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SendMessageW, SetForegroundWindow, SetWindowPos, WM_SETICON,
};
#[cfg(windows)]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(windows)]
use crate::log;

#[cfg(windows)]
/// Polling interval while waiting for a native handle.
const POLL: Duration = Duration::from_millis(20);
#[cfg(windows)]
/// Polls before a window without a native handle is given up on (about a second).
const MAX_POLLS: u32 = 50;

#[cfg(windows)]
/// Applies the native parts of a new Slint window: dark caption, tracking, icons, centring, focus.
pub(crate) fn dress(hwnd: HWND) {
    apply_dark_caption(hwnd);
    crate::app_window::track(hwnd);
    set_icons(hwnd);
    centre(hwnd);
    // SAFETY: `hwnd` is the live window handed over by `when_native`.
    unsafe { SetForegroundWindow(hwnd) };
}

#[cfg(windows)]
/// Calls `ready` with the native handle of `window` once Slint has created it. Stops silently when the
/// window is dropped first; logs under `tag` when no handle appears.
pub(crate) fn when_native<C: ComponentHandle + 'static>(
    window: Weak<C>,
    tag: &'static str,
    ready: impl FnOnce(HWND) + 'static,
) {
    poll(window, tag, Box::new(ready), 0);
}

#[cfg(windows)]
fn poll<C: ComponentHandle + 'static>(
    window: Weak<C>,
    tag: &'static str,
    ready: Box<dyn FnOnce(HWND)>,
    attempt: u32,
) {
    Timer::single_shot(POLL, move || {
        let Some(view) = window.upgrade() else {
            return;
        };
        let hwnd = native_handle(view.window());
        if !hwnd.is_null() {
            ready(hwnd);
        } else if attempt + 1 < MAX_POLLS {
            drop(view);
            poll(window, tag, ready, attempt + 1);
        } else {
            log::error(tag, "no native handle: caption, icon and centring skipped");
        }
    });
}

#[cfg(windows)]
/// The native handle of `window`, or null when the backend has no window yet.
pub(crate) fn native_handle(window: &slint::Window) -> HWND {
    match window.window_handle().window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as HWND,
        _ => null_mut(),
    }
}

#[cfg(windows)]
/// Sets the application icon as the window's small and big icon.
fn set_icons(hwnd: HWND) {
    // SAFETY: a null name asks for this executable's module handle.
    let icon = app_icon(unsafe { GetModuleHandleW(null()) });
    for size in [ICON_SMALL, ICON_BIG] {
        // SAFETY: `hwnd` is the live window; the icon belongs to the module.
        unsafe { SendMessageW(hwnd, WM_SETICON, size as usize, icon as isize) };
    }
}

#[cfg(windows)]
/// Moves the window to the centre of the primary monitor's work area.
fn centre(hwnd: HWND) {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `rect` is a valid out-rectangle for the call, and `hwnd` is live.
    unsafe { GetWindowRect(hwnd, &raw mut rect) };
    let (x, y) = centered_on_primary(rect.right - rect.left, rect.bottom - rect.top);
    // SAFETY: a live window; the flags keep its size and z-order.
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[cfg(windows)]
/// The application icon embedded by build.rs (resource id 1); null when the exe has none.
pub(crate) fn app_icon(hinst: HINSTANCE) -> *mut c_void {
    // SAFETY: integer resource id passed as MAKEINTRESOURCE, as LoadIconW expects.
    unsafe { LoadIconW(hinst, std::ptr::without_provenance(1)) }
}

#[cfg(windows)]
/// Paints the title bar black with white text to match the content. Dark mode works on Windows
/// 10 20H1+, the caption colors on Windows 11 only; unsupported calls are ignored.
pub(crate) fn apply_dark_caption(hwnd: HWND) {
    let dark: u32 = 1;
    let caption: u32 = 0x000A_0A0A;
    let text: u32 = 0x00F2_F2F2;
    for (attr, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, dark),
        (DWMWA_CAPTION_COLOR, caption),
        (DWMWA_TEXT_COLOR, text),
    ] {
        // SAFETY: `value` is a live u32 of the size passed.
        unsafe {
            DwmSetWindowAttribute(hwnd, attr as u32, (&raw const value).cast(), 4);
        }
    }
}

#[cfg(windows)]
/// Top-left corner that centres a `w` by `h` window on the primary monitor's work area.
pub(crate) fn centered_on_primary(w: i32, h: i32) -> (i32, i32) {
    // SAFETY: MONITORINFO is plain data and is fully initialized by the call.
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &raw mut info);
        let work = info.rcWork;
        (
            work.left + (work.right - work.left - w) / 2,
            work.top + (work.bottom - work.top - h) / 2,
        )
    }
}

/// Stands in for the Win32 window handle: Slint windows on Linux have none.
#[cfg(not(windows))]
pub(crate) type HWND = *mut c_void;

/// Applies the native parts of a new Slint window; nothing to apply on Linux.
#[cfg(not(windows))]
pub(crate) fn dress(_hwnd: HWND) {}

/// Linux Slint windows have no Win32 handle, so `ready` is never called.
#[cfg(not(windows))]
pub(crate) fn when_native<C: ComponentHandle + 'static>(
    _window: Weak<C>,
    _tag: &'static str,
    _ready: impl FnOnce(HWND) + 'static,
) {
}

/// Always null on Linux: Slint windows there expose no Win32 handle.
#[cfg(not(windows))]
pub(crate) fn native_handle(_window: &slint::Window) -> HWND {
    std::ptr::null_mut()
}
