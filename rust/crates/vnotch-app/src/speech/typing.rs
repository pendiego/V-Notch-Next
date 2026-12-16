//! Types text into the focused window with `SendInput` Unicode key events.

use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, SendInput, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};

/// UTF-16 units sent per `SendInput` call.
const BATCH_UNITS: usize = 64;
/// Longest wait for the shortcut's modifier keys to be let go.
const RELEASE_WAIT: Duration = Duration::from_secs(2);

/// Whether Ctrl, Alt, Shift or a Windows key is held down.
fn modifier_held() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        // SAFETY: `GetAsyncKeyState` reads global key state and takes any virtual-key code.
        .any(|vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
}

/// Types `text` into the foreground window. Returns whether the system accepted every key event.
///
/// Waits first, up to [`RELEASE_WAIT`], for the shortcut's modifiers to be let go: a held Ctrl or Alt would turn the
/// typed letters into shortcuts in the target app, so nothing is typed while one stays down.
pub(super) fn type_text(text: &str) -> bool {
    let started = Instant::now();
    while modifier_held() {
        if started.elapsed() >= RELEASE_WAIT {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    let size = i32::try_from(size_of::<INPUT>()).unwrap_or(0);
    units.chunks(BATCH_UNITS).all(|batch| {
        let events: Vec<INPUT> = batch
            .iter()
            .flat_map(|&unit| [unicode_key(unit, false), unicode_key(unit, true)])
            .collect();
        let count = u32::try_from(events.len()).unwrap_or(0);
        // SAFETY: `events` is a live array of `count` INPUT structs of `size` bytes each.
        unsafe { SendInput(count, events.as_ptr(), size) == count }
    })
}

/// One Unicode key press or release for `unit`.
fn unicode_key(unit: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}
