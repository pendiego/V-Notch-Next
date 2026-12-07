//! Invisible mode for the app's windows other than the notch (C# `WindowAnimationPolicy.Attach` and
//! `SetInvisibleMode`): settings, changelog, setup, translation and the other popups. While the mode is on, each
//! window leaves screen captures and the taskbar; turning it off restores the shell style the window was created with.

#[cfg(windows)]
use std::sync::{Mutex, MutexGuard, PoisonError};

#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW, IsWindow, IsWindowVisible, SW_HIDE,
    SW_SHOWNOACTIVATE, SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongW, ShowWindow,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

#[cfg(windows)]
use crate::settings_ui;
#[cfg(not(windows))]
use crate::settings_ui::HWND;

/// The extended-style bits that decide taskbar membership.
#[cfg(windows)]
const SHELL_BITS: u32 = WS_EX_TOOLWINDOW | WS_EX_APPWINDOW;

/// An open app window and the shell bits it was created with.
#[derive(Clone, Copy)]
#[cfg(windows)]
struct Open {
    hwnd: usize,
    shell: u32,
}

/// Windows opened by the app; closed ones are dropped on every change.
#[cfg(windows)]
static OPEN: Mutex<Vec<Open>> = Mutex::new(Vec::new());

#[cfg(windows)]
fn open_windows() -> MutexGuard<'static, Vec<Open>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Registers a window the app just created and applies the current Invisible mode to it.
#[cfg(windows)]
pub fn track(hwnd: HWND) {
    let shell = shell_bits(hwnd);
    {
        let mut open = open_windows();
        open.retain(|w| is_live(w.hwnd));
        open.push(Open {
            hwnd: hwnd as usize,
            shell,
        });
    }
    apply(hwnd, shell, settings_ui::live::current().invisible_mode);
}

/// Applies Invisible mode to every open app window, called when the setting changes.
#[cfg(windows)]
pub fn set_invisible(invisible: bool) {
    let windows: Vec<Open> = {
        let mut open = open_windows();
        open.retain(|w| is_live(w.hwnd));
        open.clone()
    };
    for w in windows {
        apply(w.hwnd as HWND, w.shell, invisible);
    }
}

#[cfg(windows)]
fn is_live(hwnd: usize) -> bool {
    // SAFETY: `IsWindow` only inspects the handle; a stale handle yields `false`.
    unsafe { IsWindow(hwnd as HWND) != 0 }
}

/// The taskbar bits `hwnd` has now, before Invisible mode changes them.
#[cfg(windows)]
fn shell_bits(hwnd: HWND) -> u32 {
    // SAFETY: `hwnd` is a window the app created; the style is only read.
    let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    style & SHELL_BITS
}

/// Puts `hwnd` into or out of Invisible mode: capture exclusion, then the taskbar.
#[cfg(windows)]
fn apply(hwnd: HWND, shell: u32, invisible: bool) {
    let affinity = if invisible {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    // SAFETY: `hwnd` is a window the app created; the call only sets its capture affinity.
    if unsafe { SetWindowDisplayAffinity(hwnd, affinity) } == 0 {
        crate::log::error(
            "WINDOW",
            "SetWindowDisplayAffinity failed; this window may show in captures",
        );
    }
    set_taskbar(hwnd, shell, invisible);
}

/// Hides `hwnd` from the taskbar (`WS_EX_TOOLWINDOW`) or restores its shell bits. A visible window is re-shown
/// so the shell rebuilds its taskbar button, keeping focus where it was.
#[cfg(windows)]
fn set_taskbar(hwnd: HWND, shell: u32, invisible: bool) {
    // SAFETY: `hwnd` is a window the app created; every call only reads or restyles it on its own thread.
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let on = if invisible { WS_EX_TOOLWINDOW } else { shell };
        let wanted = (style & !SHELL_BITS) | on;
        if wanted == style {
            return;
        }
        let visible = IsWindowVisible(hwnd) != 0;
        let focused = GetForegroundWindow() == hwnd;
        SetWindowLongW(hwnd, GWL_EXSTYLE, wanted as i32);
        if visible {
            ShowWindow(hwnd, SW_HIDE);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            if focused {
                SetForegroundWindow(hwnd);
            }
        }
    }
}

/// Registers a window the app created: Windows-only; this platform has no taskbar or capture affinity to set.
#[cfg(not(windows))]
pub fn track(_hwnd: HWND) {}

/// Applies Invisible mode to open app windows: Windows-only; this platform has no capture affinity to set.
#[cfg(not(windows))]
pub fn set_invisible(_invisible: bool) {}
