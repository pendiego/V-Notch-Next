//! Shortcut capture for the clipboard tray hotkey box: virtual-key codes to the WPF `Key` names the
//! C# `ClipboardHotkeyController.TryParse` reads (`Ctrl+Alt+V`, `Ctrl+Shift+D1`, `Win+F5`).

#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};

/// Modifier keys held during a capture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per physical modifier key, as Win32 reports them"
)]
pub struct Mods {
    /// Ctrl.
    pub ctrl: bool,
    /// Alt.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Either Windows key.
    pub win: bool,
}

/// What a key press in the shortcut box means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Capture {
    /// A modifier alone; keep waiting.
    Pending,
    /// Backspace or Delete without modifiers: clear the shortcut.
    Clear,
    /// A complete shortcut in C# gesture form.
    Shortcut(String),
    /// A key without Ctrl, Alt or Win (C# `clipboard.invalidHotkey`).
    Invalid,
}

const VK_BACK: u32 = 0x08;
const VK_DELETE: u32 = 0x2E;

/// WPF `Key` name of virtual key `vk`, or `None` for modifiers and keys a shortcut cannot use.
#[must_use]
pub fn key_name(vk: u32) -> Option<String> {
    let name = match vk {
        0x41..=0x5A => char::from_u32(vk).map(String::from)?,
        0x30..=0x39 => format!("D{}", vk - 0x30),
        0x60..=0x69 => format!("NumPad{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => named_key(vk)?.to_owned(),
    };
    Some(name)
}

fn named_key(vk: u32) -> Option<&'static str> {
    Some(match vk {
        0x08 => "Back",
        0x09 => "Tab",
        0x0D => "Return",
        0x13 => "Pause",
        0x14 => "Capital",
        0x1B => "Escape",
        0x20 => "Space",
        0x21 => "PageUp",
        0x22 => "Next",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2C => "PrintScreen",
        0x91 => "Scroll",
        0x2D => "Insert",
        0x2E => "Delete",
        _ => return symbol_key(vk),
    })
}

/// Operator and punctuation keys of [`named_key`].
fn symbol_key(vk: u32) -> Option<&'static str> {
    Some(match vk {
        0x6A => "Multiply",
        0x6B => "Add",
        0x6D => "Subtract",
        0x6E => "Decimal",
        0x6F => "Divide",
        0xBA => "OemSemicolon",
        0xBB => "OemPlus",
        0xBC => "OemComma",
        0xBD => "OemMinus",
        0xBE => "OemPeriod",
        0xBF => "OemQuestion",
        0xC0 => "OemTilde",
        0xDB => "OemOpenBrackets",
        0xDC => "OemPipe",
        0xDD => "OemCloseBrackets",
        0xDE => "OemQuotes",
        _ => return None,
    })
}

/// Modifier keys held right now.
#[cfg(windows)]
pub(super) fn held_mods() -> Mods {
    Mods {
        ctrl: key_down(VK_CONTROL),
        alt: key_down(VK_MENU),
        shift: key_down(VK_SHIFT),
        win: key_down(VK_LWIN) || key_down(VK_RWIN),
    }
}

/// The Linux build reads no keyboard state yet, so no modifier is reported as held.
#[cfg(not(windows))]
pub(super) fn held_mods() -> Mods {
    Mods::default()
}

#[cfg(windows)]
fn key_down(vk: u16) -> bool {
    // SAFETY: reads the calling thread's keyboard state.
    unsafe { GetKeyState(i32::from(vk)) < 0 }
}

/// Shortcuts the notch registers itself, whatever the settings say: `(label key, gesture)`.
pub const FIXED: [(&str, &str); 2] = [
    ("settings.privacy.invisible", "Ctrl+Alt+Shift+I"),
    ("nav.notes", "Ctrl+Alt+Shift+N"),
];

/// Why a captured shortcut cannot be registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unusable {
    /// Windows keeps the combination for itself.
    Reserved,
    /// Another shortcut of the notch already has it; carries that shortcut's label key.
    Taken(&'static str),
}

/// Whether `gesture` cannot be used next to `others` (`(label key, gesture)` of the notch's other shortcuts).
/// A second `RegisterHotKey` of the same combination fails silently, so the editor refuses it up front.
#[must_use]
pub fn unusable(gesture: &str, others: &[(&'static str, String)]) -> Option<Unusable> {
    let Ok(keys) = crate::notch::hotkey::parse(gesture) else {
        return Some(Unusable::Reserved);
    };
    others
        .iter()
        .find(|(_, other)| crate::notch::hotkey::parse(other) == Ok(keys))
        .map(|(label, _)| Unusable::Taken(label))
}

/// Text shown while only modifiers are held (`Ctrl+Win+…`); never a value, see [`is_preview`].
#[must_use]
pub fn preview(mods: Mods) -> String {
    let mut text = parts(mods).join("+");
    text.push_str("+…");
    text
}

/// Whether `text` is a [`preview`], which must not reach the settings.
#[must_use]
pub fn is_preview(text: &str) -> bool {
    text.ends_with('…')
}

fn parts(mods: Mods) -> Vec<&'static str> {
    [
        (mods.ctrl, "Ctrl"),
        (mods.alt, "Alt"),
        (mods.shift, "Shift"),
        (mods.win, "Win"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect()
}

/// The side-specific virtual key of a modifier press from `lparam` (the extended bit or scan code), so
/// Right Ctrl is told from Left Ctrl and Left Alt from Right Alt. Other keys are returned unchanged.
#[must_use]
pub fn side_vk(vk: u32, lparam: isize) -> u32 {
    let bits = lparam as usize;
    let extended = bits & (1 << 24) != 0;
    match vk {
        0x11 if extended => 0xA3,
        0x11 => 0xA2,
        0x12 if extended => 0xA5,
        0x12 => 0xA4,
        0x10 if (bits >> 16) & 0xFF == 0x36 => 0xA1,
        0x10 => 0xA0,
        other => other,
    }
}

/// Interprets a key press `vk` with `mods` held while the shortcut box has focus. `lone_key_ok` (a
/// voice-typing shortcut) also accepts a standalone key such as `F13`, alone or with Shift.
#[must_use]
pub fn capture(vk: u32, mods: Mods, lone_key_ok: bool) -> Capture {
    let has_command = mods.ctrl || mods.alt || mods.win;
    if !has_command && !mods.shift && (vk == VK_BACK || vk == VK_DELETE) {
        return Capture::Clear;
    }
    let Some(key) = key_name(vk) else {
        return Capture::Pending;
    };
    if !has_command && !(lone_key_ok && crate::notch::hotkey::is_standalone_vk(vk)) {
        return Capture::Invalid;
    }
    let mut parts = parts(mods);
    parts.push(&key);
    Capture::Shortcut(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL_ALT: Mods = Mods {
        ctrl: true,
        alt: true,
        shift: false,
        win: false,
    };

    #[test]
    fn right_modifiers_keep_their_side() {
        assert_eq!(side_vk(0x11, 1 << 24), 0xA3);
        assert_eq!(side_vk(0x11, 0), 0xA2);
        assert_eq!(side_vk(0x12, 1 << 24), 0xA5);
        assert_eq!(side_vk(0x12, 0), 0xA4);
        assert_eq!(side_vk(0x10, 0x36 << 16), 0xA1);
        assert_eq!(side_vk(0x10, 0x2A << 16), 0xA0);
        assert_eq!(side_vk(0x41, 1 << 24), 0x41);
    }

    #[test]
    fn letters_digits_and_function_keys_use_wpf_names() {
        assert_eq!(key_name(0x56).as_deref(), Some("V"));
        assert_eq!(key_name(0x31).as_deref(), Some("D1"));
        assert_eq!(key_name(0x74).as_deref(), Some("F5"));
        assert_eq!(key_name(0x63).as_deref(), Some("NumPad3"));
        assert_eq!(key_name(0xBC).as_deref(), Some("OemComma"));
        assert_eq!(key_name(0x10), None);
    }

    #[test]
    fn shortcut_orders_modifiers_like_the_csharp_hint() {
        assert_eq!(
            capture(0x56, CTRL_ALT, false),
            Capture::Shortcut("Ctrl+Alt+V".to_owned())
        );
        let all = Mods {
            ctrl: true,
            alt: true,
            shift: true,
            win: true,
        };
        assert_eq!(
            capture(0x20, all, false),
            Capture::Shortcut("Ctrl+Alt+Shift+Win+Space".to_owned())
        );
    }

    #[test]
    fn bare_keys_are_invalid_and_modifiers_alone_wait() {
        assert_eq!(capture(0x56, Mods::default(), false), Capture::Invalid);
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        assert_eq!(capture(0x56, shift, false), Capture::Invalid);
        assert_eq!(capture(0x11, CTRL_ALT, false), Capture::Pending);
        assert_eq!(capture(0x7C, Mods::default(), false), Capture::Invalid);
        assert_eq!(capture(0x56, Mods::default(), true), Capture::Invalid);
        assert_eq!(capture(0x56, shift, true), Capture::Invalid);
    }

    #[test]
    fn push_to_talk_records_standalone_keys() {
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        let f13 = Capture::Shortcut("F13".to_owned());
        assert_eq!(capture(0x7C, Mods::default(), true), f13);
        assert_eq!(
            capture(0x78, shift, true),
            Capture::Shortcut("Shift+F9".to_owned())
        );
        assert_eq!(
            capture(0x20, CTRL_ALT, true),
            Capture::Shortcut("Ctrl+Alt+Space".to_owned())
        );
        assert_eq!(
            capture(0x91, Mods::default(), true),
            Capture::Shortcut("Scroll".to_owned())
        );
        for gesture in ["F13", "Shift+F9", "Ctrl+Alt+Space", "Scroll"] {
            assert!(crate::notch::hotkey::parse(gesture).is_ok(), "{gesture}");
        }
        assert!(crate::notch::hotkey::parse("A").is_err());
        for gesture in ["F12", "Shift+F12", "Ctrl+Alt+F12"] {
            assert_eq!(unusable(gesture, &[]), Some(Unusable::Reserved), "{gesture}");
        }
    }

    #[test]
    fn held_modifiers_preview_as_text() {
        let all = Mods {
            ctrl: true,
            win: true,
            ..Mods::default()
        };
        assert_eq!(preview(all), "Ctrl+Win+…");
        assert!(is_preview(&preview(all)));
        assert!(!is_preview("Ctrl+Win+V"));
    }

    #[test]
    fn backspace_alone_clears() {
        assert_eq!(capture(0x08, Mods::default(), false), Capture::Clear);
        assert_eq!(capture(0x2E, Mods::default(), false), Capture::Clear);
        assert_eq!(
            capture(0x2E, CTRL_ALT, false),
            Capture::Shortcut("Ctrl+Alt+Delete".to_owned())
        );
    }

    #[test]
    fn a_shortcut_already_in_use_or_reserved_is_refused() {
        let others = [
            ("a.label", "Ctrl+Alt+V".to_owned()),
            ("b.label", String::new()),
        ];
        assert_eq!(
            unusable("ctrl+alt+v", &others),
            Some(Unusable::Taken("a.label"))
        );
        assert_eq!(
            unusable("Alt+Ctrl+V", &others),
            Some(Unusable::Taken("a.label"))
        );
        assert_eq!(unusable("Ctrl+Alt+B", &others), None);
        assert_eq!(unusable("Win+V", &others), Some(Unusable::Reserved));
    }
}
