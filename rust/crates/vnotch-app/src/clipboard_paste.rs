//! Plain-text paste: the clipboard's text is written alone, then Ctrl+V is sent to the window the
//! user was in before the notch took focus.

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::ptr::null_mut;
#[cfg(windows)]
use std::sync::atomic::{AtomicPtr, Ordering};

#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_CONTROL, VK_MENU,
    VK_SHIFT, VK_V,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

use crate::clipboard_win32::Payload;
#[cfg(windows)]
use crate::log;

/// `EVENT_SYSTEM_FOREGROUND`: the foreground window changed.
#[cfg(windows)]
const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
/// `WINEVENT_OUTOFCONTEXT`: the callback runs on the installing thread's message loop.
#[cfg(windows)]
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
/// `WINEVENT_SKIPOWNPROCESS`: foreground changes made by this process are not reported.
#[cfg(windows)]
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

/// The last foreground window of another process: the window a paste goes to.
#[cfg(windows)]
static PASTE_TARGET: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// Paste targets are not tracked on this platform.
#[cfg(not(windows))]
pub fn track_paste_target() {}

/// Starts recording the foreground window whenever another process takes it. Call once on the UI
/// thread, whose message loop delivers the events.
#[cfg(windows)]
pub fn track_paste_target() {
    // SAFETY: installs an out-of-context hook with a static callback; it lives until the process exits.
    let hook: HWINEVENTHOOK = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            null_mut(),
            Some(on_foreground),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.is_null() {
        log::error(
            "CLIPBOARD",
            "foreground hook unavailable; plain paste has no target",
        );
    }
}

/// Remembers `hwnd` as the paste target (`EVENT_SYSTEM_FOREGROUND`).
#[cfg(windows)]
unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    PASTE_TARGET.store(hwnd, Ordering::Release);
}

/// Ctrl+V is not sent on this platform; there is no paste target.
#[cfg(not(windows))]
#[must_use]
pub fn send_paste() -> bool {
    false
}

/// Brings the paste target to the front and sends Ctrl+V to it. Returns `false`, sending nothing,
/// when there is no target or Windows would not activate it.
#[cfg(windows)]
#[must_use]
pub fn send_paste() -> bool {
    let target = PASTE_TARGET.load(Ordering::Acquire);
    if target.is_null() {
        return false;
    }
    // SAFETY: activates a window handle; no pointers are passed.
    unsafe {
        SetForegroundWindow(target);
    }
    // SAFETY: plain query with no pointers.
    if unsafe { GetForegroundWindow() } != target {
        return false;
    }
    // The shortcut's own modifiers are released first so the target sees a plain Ctrl+V.
    let keys = [
        key(VK_MENU, true),
        key(VK_SHIFT, true),
        key(VK_CONTROL, false),
        key(VK_V, false),
        key(VK_V, true),
        key(VK_CONTROL, true),
    ];
    let count = u32::try_from(keys.len()).unwrap_or(0);
    let size = i32::try_from(size_of::<INPUT>()).unwrap_or(0);
    // SAFETY: `keys` is a live array of `count` INPUT structs of `size` bytes each.
    let sent = unsafe { SendInput(count, keys.as_ptr(), size) };
    sent == count
}

/// One key press or release for `SendInput`.
#[cfg(windows)]
fn key(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// The plain-text form of `payload`: its text alone, still private when it was. `None` when it holds
/// no text, since then there is nothing a plain paste can place.
#[must_use]
pub fn plain_payload(payload: &Payload) -> Option<Payload> {
    let text = payload.text.as_deref().filter(|text| !text.is_empty())?;
    Some(Payload {
        text: Some(text.to_owned()),
        private: payload.private,
        ..Payload::default()
    })
}

#[cfg(test)]
mod tests {
    use super::plain_payload;
    use crate::clipboard_win32::Payload;

    #[test]
    fn plain_payload_keeps_only_text_and_privacy() {
        let rich = Payload {
            text: Some("a\tb".to_owned()),
            html: Some("<b>a</b>".to_owned()),
            rtf: Some(b"{\\rtf1 a}".to_vec()),
            files: vec!["C:\\x.txt".to_owned()],
            png: Some(vec![1, 2, 3]),
            private: true,
            no_history: false,
        };
        let plain = plain_payload(&rich).expect("text present");
        assert_eq!(plain.text.as_deref(), Some("a\tb"));
        assert!(plain.html.is_none() && plain.rtf.is_none() && plain.png.is_none());
        assert_eq!(plain.files, Vec::<String>::new());
        assert!(plain.private, "a private copy stays private");
    }

    #[test]
    fn plain_payload_needs_text() {
        assert!(plain_payload(&Payload::default()).is_none());
        let files_only = Payload {
            text: Some(String::new()),
            files: vec!["C:\\x.txt".to_owned()],
            ..Payload::default()
        };
        assert!(plain_payload(&files_only).is_none());
    }
}
