//! Typed text from key presses: the window reports virtual keys only, so the keyboard layout
//! turns them into characters.

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardState, MapVirtualKeyW, ToUnicode,
};

/// Backspace.
pub const VK_BACK: u32 = 0x08;
/// Enter.
pub const VK_RETURN: u32 = 0x0D;
/// Space bar.
pub const VK_SPACE: u32 = 0x20;
/// Page Up.
pub const VK_PRIOR: u32 = 0x21;
/// Page Down.
pub const VK_NEXT: u32 = 0x22;
/// End.
pub const VK_END: u32 = 0x23;
/// Home.
pub const VK_HOME: u32 = 0x24;
/// Left arrow.
pub const VK_LEFT: u32 = 0x25;
/// Up arrow.
pub const VK_UP: u32 = 0x26;
/// Right arrow.
pub const VK_RIGHT: u32 = 0x27;
/// Down arrow.
pub const VK_DOWN: u32 = 0x28;

const VK_CONTROL: usize = 0x11;
const VK_MENU: usize = 0x12;
const KEY_DOWN: u8 = 0x80;
const MAPVK_VK_TO_VSC: u32 = 0;
const BUFFER_UNITS: usize = 8;

/// The text `virtual_key` types under the current keyboard state; empty when it types nothing or
/// when Control or Alt is held.
#[must_use]
pub fn typed_text(virtual_key: u32) -> String {
    let mut state = [0u8; 256];
    // SAFETY: `state` provides the 256 bytes the call writes.
    if unsafe { GetKeyboardState(state.as_mut_ptr()) } == 0 {
        return String::new();
    }
    if state[VK_CONTROL] & KEY_DOWN != 0 || state[VK_MENU] & KEY_DOWN != 0 {
        return String::new();
    }
    // SAFETY: a pure mapping call without pointers.
    let scan = unsafe { MapVirtualKeyW(virtual_key, MAPVK_VK_TO_VSC) };
    let mut buffer = [0u16; BUFFER_UNITS];
    let capacity = i32::try_from(BUFFER_UNITS).unwrap_or(0);
    // SAFETY: `state` holds the 256 key bytes and `buffer` has `capacity` units, as passed.
    let written = unsafe {
        ToUnicode(
            virtual_key,
            scan,
            state.as_ptr(),
            buffer.as_mut_ptr(),
            capacity,
            0,
        )
    };
    let count = usize::try_from(written).unwrap_or(0).min(BUFFER_UNITS);
    String::from_utf16_lossy(&buffer[..count])
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}
