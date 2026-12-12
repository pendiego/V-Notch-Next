//! Win32 support for the uninstaller window: the dark caption it is painted with, and the user's UI language lookup.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};

/// Paints the caption and title text of the window `hwnd` dark, to match the uninstaller's theme.
///
/// `hwnd` is a Win32 window handle of this process; a stale handle makes the call a no-op.
pub fn apply_dark_caption(hwnd: isize) {
    let hwnd = hwnd as HWND;
    let dark: u32 = 1;
    let caption: u32 = 0x000A_0A0A;
    let text: u32 = 0x00F2_F2F2;
    for (attr, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, dark),
        (DWMWA_CAPTION_COLOR, caption),
        (DWMWA_TEXT_COLOR, text),
    ] {
        // SAFETY: `value` is a live `u32` and the byte size passed matches it.
        unsafe {
            DwmSetWindowAttribute(hwnd, attr as u32, (&raw const value).cast::<c_void>(), 4);
        }
    }
}

/// Resolves the current Windows user's two-letter UI language tag (falling back to `"en"`).
#[must_use]
pub fn get_user_default_ui_language_code() -> String {
    // SAFETY: `GetUserDefaultUILanguage` has no preconditions.
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    let mut buf = [0u16; 85];
    let cap = i32::try_from(buf.len()).unwrap_or(85);
    // SAFETY: `buf` has `cap` writable `u16` elements for `LCIDToLocaleName`.
    let len = unsafe { LCIDToLocaleName(u32::from(lang_id), buf.as_mut_ptr(), cap, 0) };
    let Ok(u16_len) = usize::try_from(len.saturating_sub(1)) else {
        return "en".to_owned();
    };
    if u16_len == 0 {
        return "en".to_owned();
    }
    let tag = String::from_utf16_lossy(&buf[..u16_len]);
    tag.split('-').next().unwrap_or("en").to_ascii_lowercase()
}
