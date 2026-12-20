//! Shared notch glue for the shell: the entry points other modules call from any thread, the primary monitor's
//! geometry, and the Win32 message loop that keeps the settings host alive. The notch itself is drawn by
//! [`crate::notch_ui`] on Slint; its submodules hold the tray commands, hotkeys, auto-hide, hover, drag and pin logic.

#[cfg(windows)]
use std::mem::{size_of, zeroed};
#[cfg(windows)]
use std::ptr::null_mut;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{POINT, RECT};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
#[cfg(windows)]
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::settings_ui;
#[cfg(windows)]
use crate::tray::CMD_QUIT;
#[cfg(windows)]
use crate::updates;

pub(crate) mod autohide;
pub(crate) mod commands;
pub(crate) mod drag;
pub(crate) mod hotkey;
pub(crate) mod hover;
pub(crate) mod lone_key;
pub(crate) mod pill_flow;
pub(crate) mod pin;
pub(crate) mod status;

/// Ticks the notch now, so a coding agent's status or request shows without waiting for the idle timer. Safe from any
/// thread.
#[cfg(windows)]
pub fn wake() {
    crate::notch_ui::wake();
}

/// Asks the shell to close, ending the message loop. Used once an accepted update's installer
/// has been started, so the installer can replace the running files.
#[cfg(windows)]
pub fn request_quit() {
    post_command(CMD_QUIT);
}

/// Runs tray menu command `command` on the notch from any thread. Safe from any thread.
#[cfg(windows)]
pub fn post_command(command: usize) {
    crate::notch_ui::post_command(command);
}

/// Starts an update check with the live prerelease preference.
#[cfg(windows)]
pub(crate) fn check_for_updates() {
    let cfg = settings_ui::live::current();
    if cfg.enable_local_only_mode {
        log::info("UPDATE", "check blocked by local-only mode");
        return;
    }
    match updates::init() {
        Ok(service) => service.check(cfg.include_prerelease_updates),
        Err(e) => log::error("UPDATE", &e),
    }
}

/// The primary monitor's rectangle in screen pixels and its effective DPI (at least 96).
#[cfg(windows)]
pub(crate) fn primary_monitor() -> (RECT, u32) {
    // SAFETY: Win32 monitor queries with valid out-pointers; MONITORINFO is plain data.
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &raw mut info);
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y);
        (info.rcMonitor, dpi_x.max(96))
    }
}

/// Runs the Win32 message loop until `WM_QUIT`.
#[cfg(windows)]
pub fn run_message_loop() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, PM_QS_INPUT, PM_REMOVE, PeekMessageW, TranslateMessage,
        WM_PAINT, WM_QUIT, WM_TIMER,
    };
    // SAFETY: MSG is plain data; the loop runs on the thread that owns the window.
    unsafe {
        let mut msg: MSG = zeroed();
        loop {
            // The frame loop re-posts WM_FRAME; posted messages outrank input, timers and paint in
            // the queue, so without this drain the pointer, hit-testing, the cursor and the hover
            // timer starve while it runs.
            let mut drained = true;
            while drained {
                drained = PeekMessageW(&raw mut msg, null_mut(), 0, 0, PM_REMOVE | PM_QS_INPUT)
                    != 0
                    || PeekMessageW(&raw mut msg, null_mut(), WM_TIMER, WM_TIMER, PM_REMOVE) != 0
                    || PeekMessageW(&raw mut msg, null_mut(), WM_PAINT, WM_PAINT, PM_REMOVE) != 0;
                if drained {
                    // PeekMessageW hands out WM_QUIT through any filter; GetMessageW below would then block forever.
                    if msg.message == WM_QUIT {
                        return;
                    }
                    TranslateMessage(&raw const msg);
                    DispatchMessageW(&raw const msg);
                }
            }
            if GetMessageW(&raw mut msg, null_mut(), 0, 0) <= 0 {
                break;
            }
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}

#[cfg(not(windows))]
type HWND = *mut core::ffi::c_void;

/// Monitor rectangle of the Win32 placement; only the fields the placement reads.
#[cfg(not(windows))]
#[derive(Clone, Copy, Debug, Default)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Screen point in pixels, the Linux stand-in for the `windows_sys` `POINT`.
#[cfg(not(windows))]
#[derive(Clone, Copy, Debug, Default)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

/// Wakes the notch window; there is none on this platform.
#[cfg(not(windows))]
pub fn wake() {}

/// Asks the notch to quit; there is no notch window on this platform.
#[cfg(not(windows))]
pub fn request_quit() {}

/// Runs tray menu command `command` on the notch; there is no notch window on this platform.
#[cfg(not(windows))]
pub fn post_command(_command: usize) {}

/// Update checks are started from the Windows tray menu only.
#[cfg(not(windows))]
pub(crate) fn check_for_updates() {}

/// No notch monitor exists on this platform: a zero rectangle at the default 96 DPI.
#[cfg(not(windows))]
pub(crate) fn primary_monitor() -> (RECT, u32) {
    (RECT::default(), 96)
}

/// There is no Win32 message loop on this platform.
#[cfg(not(windows))]
pub fn run_message_loop() {}
