//! Auto-hide of the notch. It hides while a fullscreen window covers its monitor (C#
//! `FullscreenAutoHideController`) and while it sits empty and idle (C# `IdleAutoHideController`), and it
//! shows again when that ends or the pointer reaches the reveal zone. Screen-capture tools freeze both
//! (C# `ScreenCaptureActivity`); an open Clipboard page keeps fullscreen hiding off (C# `isAutoHideSuppressed`).

#[cfg(windows)]
use std::path::Path;

#[cfg(not(windows))]
use super::HWND;
use vnotch_core::platform::FullscreenType;
#[cfg(windows)]
use vnotch_core::privacy::indicator::{is_capture_overlay, is_capture_process_name};
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use vnotch_rust::sys::m04::desktop_probe::{
    fullscreen_classify_for_hwnd, fullscreen_detect_type, fullscreen_get_window_monitor,
};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, HWND, POINT};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, WindowFromPoint,
};

/// Longest class name read from a window.
#[cfg(windows)]
const CLASS_CAP: usize = 128;
/// Longest executable path read from a process.
#[cfg(windows)]
const PATH_CAP: usize = 512;

/// The fullscreen class of the foreground window on the notch's monitor (C# `FullscreenDetector`).
#[cfg(windows)]
pub(crate) fn foreground_kind(notch: HWND) -> FullscreenType {
    // SAFETY: a plain query for the foreground window handle.
    let fg = unsafe { GetForegroundWindow() };
    let monitor = fullscreen_get_window_monitor(notch as isize);
    fullscreen_classify_for_hwnd(fg as isize, notch as isize, monitor)
}

/// Whether a screen-capture tool holds the foreground, the pointer or the capture keys right now, before the
/// handoff gate.
#[cfg(windows)]
pub(crate) fn capture_observed() -> bool {
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: plain queries; `cursor` is a valid out-pointer.
    let (fg, under) = unsafe {
        GetCursorPos(&raw mut cursor);
        (GetForegroundWindow(), WindowFromPoint(cursor))
    };
    capture_key_down() || capture_window(fg) || capture_window(under)
}

/// `PrintScreen`, or Win+Shift+S (C# `IsCaptureKeyDown`).
#[cfg(windows)]
fn capture_key_down() -> bool {
    let down = |vk: i32| -> bool {
        // SAFETY: a plain key-state query; the high bit is set while the key is down.
        unsafe { GetAsyncKeyState(vk) < 0 }
    };
    down(0x2C) || (down(0x10) && down(0x53) && (down(0x5B) || down(0x5C)))
}

/// Whether `hwnd` belongs to a screen-capture tool (C# `ScreenCaptureActivity.IsCaptureWindow`).
#[cfg(windows)]
fn capture_window(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let class = class_name(hwnd);
    if is_capture_overlay(&class, "", false) {
        return true;
    }
    let name = process_stem(hwnd);
    if !is_capture_process_name(&name) {
        return false;
    }
    let borderless = fullscreen_detect_type(hwnd as isize, 0, 0) == FullscreenType::Exclusive;
    is_capture_overlay(&class, &name, borderless)
}

/// The Win32 class name of `hwnd`, empty when it has none.
#[cfg(windows)]
fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; CLASS_CAP];
    let cap = i32::try_from(CLASS_CAP).unwrap_or(0);
    // SAFETY: `buf` holds `CLASS_CAP` UTF-16 units and the count passed is that capacity.
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), cap) };
    let count = usize::try_from(len).unwrap_or(0).min(CLASS_CAP);
    String::from_utf16_lossy(&buf[..count])
}

/// The executable file stem of the process that owns `hwnd` (`snippingtool` for `SnippingTool.exe`), or
/// empty when the process cannot be read.
#[cfg(windows)]
fn process_stem(hwnd: HWND) -> String {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out-pointer for the owning process id.
    unsafe { GetWindowThreadProcessId(hwnd, &raw mut pid) };
    // SAFETY: opens a process handle for a limited query; closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return String::new();
    }
    let mut buf = [0u16; PATH_CAP];
    let mut len = u32::try_from(PATH_CAP).unwrap_or(0);
    // SAFETY: `buf` holds `PATH_CAP` units and `len` carries that capacity in and the length out.
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &raw mut len) };
    // SAFETY: `process` is the handle opened above and is closed exactly once.
    unsafe { CloseHandle(process) };
    if ok == 0 {
        return String::new();
    }
    let count = usize::try_from(len).unwrap_or(0).min(PATH_CAP);
    let path = String::from_utf16_lossy(&buf[..count]);
    Path::new(&path)
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

/// Whether the auto-hide settings want the fullscreen timer.
#[must_use]
pub fn fullscreen_wanted(cfg: &NotchSettings) -> bool {
    cfg.hide_on_exclusive_fullscreen || cfg.hide_on_windowed_fullscreen
}

/// The foreground window's fullscreen class relative to `notch`; this platform has no probe yet.
#[cfg(not(windows))]
pub(crate) fn foreground_kind(_notch: HWND) -> FullscreenType {
    FullscreenType::None
}

/// Whether the screen-capture guard sees a capture tool; this platform has no capture probe yet.
#[cfg(not(windows))]
pub(crate) fn capture_observed() -> bool {
    false
}
