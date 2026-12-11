//! The global shortcuts on the Slint notch's window: the registrations and ids of the legacy notch
//! ([`crate::notch::hotkey`]) — Invisible mode, Notes, and the settings' Clipboard, screen capture, plain-text paste,
//! screen recording and Spotlight shortcuts. `host.rs` routes `WM_HOTKEY` to [`crate::notch::hotkey::action`].

use vnotch_core::settings::model::NotchSettings;
use windows_sys::Win32::Foundation::HWND;

use crate::notch::hotkey::{self, Hotkeys};

/// Registers every shortcut on the notch window. Call on its UI thread once the window exists.
pub(super) fn register(hwnd: HWND, keys: &Hotkeys, cfg: &NotchSettings) {
    // SAFETY: `hwnd` is the live notch window and this runs on its UI thread; released in `release`.
    unsafe {
        hotkey::register_invisible(hwnd);
        hotkey::register_notes(hwnd);
        keys.apply(hwnd, cfg);
    }
}

/// Re-registers the settings' shortcuts whose text changed.
pub(super) fn apply(hwnd: HWND, keys: &Hotkeys, cfg: &NotchSettings) {
    // SAFETY: `hwnd` is the live notch window and this runs on its UI thread.
    unsafe { keys.apply(hwnd, cfg) };
}

/// Releases every shortcut before the window closes.
pub(super) fn release(hwnd: HWND) {
    // SAFETY: releases this window's own registrations on its UI thread.
    unsafe { hotkey::release(hwnd) };
}
