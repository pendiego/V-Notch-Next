//! The global shortcuts of the notch window: the Clipboard shortcut from the settings (C#
//! `ClipboardHotkeyController`, `MainWindow.Secondary.cs`), Ctrl+Alt+Shift+I for Invisible mode (C#
//! `InvisibleHotkeyController`) and Ctrl+Alt+Shift+N for the Notes page. All are `RegisterHotKey` registrations on the
//! notch window, released with it.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use vnotch_core::platform::{is_os_reserved_hotkey, parse_hotkey_modifiers_utf16};
#[cfg(windows)]
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
};

#[cfg(windows)]
use crate::log;

/// Whether the system refused the Invisible-mode shortcut (another program owns it), so settings can say so.
static INVISIBLE_SHORTCUT_FAILED: AtomicBool = AtomicBool::new(false);

/// Whether Ctrl+Alt+Shift+I could not be registered.
#[must_use]
pub(crate) fn invisible_shortcut_failed() -> bool {
    INVISIBLE_SHORTCUT_FAILED.load(Ordering::Relaxed)
}

/// Ids of the shortcuts the system refused (another program owns the combination, or Windows reserves it), so that
/// settings can say so.
static REFUSED: Mutex<Vec<i32>> = Mutex::new(Vec::new());

/// Whether shortcut `id` is set but the system refused to register it.
#[must_use]
pub(crate) fn registration_refused(id: i32) -> bool {
    REFUSED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&id)
}

/// Whether any shortcut is set but refused.
#[must_use]
pub(crate) fn any_refused() -> bool {
    !REFUSED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_empty()
}

/// Records whether shortcut `id` was refused and repaints the settings window when that changed.
pub(crate) fn note_registration(id: i32, refused: bool) {
    let changed = {
        let mut ids = REFUSED.lock().unwrap_or_else(PoisonError::into_inner);
        let was = ids.contains(&id);
        if refused && !was {
            ids.push(id);
        } else if !refused && was {
            ids.retain(|known| *known != id);
        }
        refused != was
    };
    if changed {
        crate::settings_ui::request_repaint();
    }
}

/// Hotkey id of the Clipboard shortcut (C# `ClipboardHotkeyController.HotkeyId`).
pub(crate) const CLIPBOARD_ID: i32 = 0x564F;
/// Hotkey id of the Invisible-mode shortcut (C# `InvisibleHotkeyController.HotkeyId`).
#[cfg(windows)]
const INVISIBLE_ID: i32 = 0x5650;
/// Hotkey id of the plain-text paste shortcut (Ctrl+Alt+Shift+V by default).
pub(crate) const PLAIN_PASTE_ID: i32 = 0x5651;
/// Side-specific modifier keys a voice-typing shortcut may use alone (WPF `Key` names).
pub(crate) const LONE_MODIFIERS: [(&str, u32); 6] = [
    ("LeftShift", 0xA0),
    ("RightShift", 0xA1),
    ("LeftCtrl", 0xA2),
    ("RightCtrl", 0xA3),
    ("LeftAlt", 0xA4),
    ("RightAlt", 0xA5),
];

/// The virtual key of a lone-modifier gesture such as `RightCtrl`.
#[must_use]
pub(crate) fn lone_modifier_vk(gesture: &str) -> Option<u32> {
    let gesture = gesture.trim();
    LONE_MODIFIERS
        .iter()
        .find(|(name, _)| gesture.eq_ignore_ascii_case(name))
        .map(|(_, vk)| *vk)
}

/// The WPF `Key` name of lone-modifier virtual key `vk`.
#[must_use]
pub(crate) fn lone_modifier_name(vk: u32) -> Option<&'static str> {
    LONE_MODIFIERS
        .iter()
        .find(|(_, key)| *key == vk)
        .map(|(name, _)| *name)
}

/// Hotkey id of the voice-typing shortcut (Ctrl+Alt+Shift+D by default).
pub(crate) const SPEECH_ID: i32 = 0x5671;
/// Hotkey id of the push-to-talk voice-typing shortcut (hold to dictate).
pub(crate) const SPEECH_PTT_ID: i32 = 0x5672;
/// Hotkey id of the Spotlight search bar shortcut (Alt+Space by default).
pub(crate) const SPOTLIGHT_ID: i32 = 0x5670;
/// The virtual key of `I`.
#[cfg(windows)]
const VK_I: u32 = 0x49;
/// Hotkey id of the Notes shortcut (Ctrl+Alt+Shift+N).
#[cfg(windows)]
const NOTES_ID: i32 = 0x5653;
/// The virtual key of `N`.
#[cfg(windows)]
const VK_N: u32 = 0x4E;

/// The Clipboard shortcut text currently registered, so that a change re-registers it.
#[derive(Default)]
pub struct Hotkeys {
    clipboard: RefCell<String>,
    capture: crate::capture::hotkeys::Slots,
    plain_paste: RefCell<String>,
    spotlight: RefCell<String>,
    speech: RefCell<String>,
    speech_ptt: RefCell<String>,
}

/// Registers the Invisible-mode shortcut (Ctrl+Alt+Shift+I) on the notch window.
///
/// # Safety
/// `hwnd` must be the live notch window, called on its UI thread.
#[cfg(windows)]
pub(crate) unsafe fn register_invisible(hwnd: HWND) {
    let mods = MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
    // SAFETY: registers a hotkey on the live window; released in `release`.
    let registered = unsafe { RegisterHotKey(hwnd, INVISIBLE_ID, mods, VK_I) } != 0;
    INVISIBLE_SHORTCUT_FAILED.store(!registered, Ordering::Relaxed);
    if !registered {
        log::error(
            "HOTKEY",
            "Ctrl+Alt+Shift+I is unavailable; open settings from the notch to change Invisible mode",
        );
    }
}

#[cfg(windows)]
impl Hotkeys {
    /// Re-registers the settings' shortcuts whose text changed (Clipboard, screen capture, plain-text paste,
    /// Spotlight); an empty text leaves a shortcut unregistered.
    ///
    /// # Safety
    /// `hwnd` must be the live notch window, called on its UI thread.
    pub(crate) unsafe fn apply(&self, hwnd: HWND, cfg: &NotchSettings) {
        // A refused shortcut is retried: the program or the other row that held the combination may have let go.
        // A second pass lets one that was cleared later in the first pass free its combination for an earlier one.
        // SAFETY: forwarded caller contract.
        unsafe {
            self.apply_pass(hwnd, cfg);
            if any_refused() {
                self.apply_pass(hwnd, cfg);
            }
        }
    }

    /// One registration pass over every settings shortcut.
    ///
    /// # Safety
    /// `hwnd` must be the live notch window, called on its UI thread.
    unsafe fn apply_pass(&self, hwnd: HWND, cfg: &NotchSettings) {
        // SAFETY: forwarded caller contract.
        unsafe {
            apply_gesture(hwnd, CLIPBOARD_ID, &self.clipboard, &cfg.clipboard_hotkey);
            crate::capture::hotkeys::apply(hwnd, &self.capture, cfg);
            apply_gesture(
                hwnd,
                PLAIN_PASTE_ID,
                &self.plain_paste,
                &cfg.clipboard_plain_paste_hotkey,
            );
            apply_gesture(
                hwnd,
                SPEECH_ID,
                &self.speech,
                &crate::speech::hotkey_gesture(cfg),
            );
            apply_gesture(
                hwnd,
                SPEECH_PTT_ID,
                &self.speech_ptt,
                &crate::speech::ptt_hotkey_gesture(cfg),
            );
            apply_gesture(
                hwnd,
                SPOTLIGHT_ID,
                &self.spotlight,
                &crate::spotlight_ui::hotkey_gesture(cfg),
            );
        }
    }
}

/// What a shortcut that fired (`WM_HOTKEY`) asks for.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Open the Clipboard page, or collapse the notch when it is open.
    Clipboard,
    /// Toggle Invisible mode.
    Invisible,
    /// Paste the clipboard as plain text.
    PlainPaste,
    /// Open the Notes page, or collapse the notch when it is open.
    Notes,
    /// Toggle the Spotlight search bar.
    Spotlight,
    /// Start or stop voice typing.
    Speech,
    /// Dictate while the shortcut is held.
    SpeechPtt,
    /// A screen-capture shortcut, by its id ([`crate::capture::hotkeys::on_hotkey`]).
    Capture(i32),
}

/// The action of shortcut `id`.
#[cfg(windows)]
pub(crate) const fn action(id: i32) -> Action {
    match id {
        CLIPBOARD_ID => Action::Clipboard,
        INVISIBLE_ID => Action::Invisible,
        PLAIN_PASTE_ID => Action::PlainPaste,
        NOTES_ID => Action::Notes,
        SPOTLIGHT_ID => Action::Spotlight,
        SPEECH_ID => Action::Speech,
        SPEECH_PTT_ID => Action::SpeechPtt,
        other => Action::Capture(other),
    }
}

/// Registers shortcut `id` for `gesture` unless `cache` already holds it; an empty gesture leaves it unregistered.
///
/// # Safety
/// `hwnd` must be the live notch window, called on its UI thread.
#[cfg(windows)]
unsafe fn apply_gesture(hwnd: HWND, id: i32, cache: &RefCell<String>, gesture: &str) {
    let was_refused = registration_refused(id);
    if cache.borrow().as_str() == gesture && !was_refused {
        return;
    }
    gesture.clone_into(&mut cache.borrow_mut());
    // SAFETY: releases our own registration; a no-op when none exists.
    unsafe { UnregisterHotKey(hwnd, id) };
    if let Some(vk) = lone_modifier_vk(gesture) {
        if id == SPEECH_ID || id == SPEECH_PTT_ID {
            crate::notch::lone_key::set(hwnd, id, vk);
            note_registration(id, false);
        } else {
            note_registration(id, true);
        }
        return;
    }
    if id == SPEECH_ID || id == SPEECH_PTT_ID {
        crate::notch::lone_key::set(hwnd, id, 0);
    }
    if gesture.trim().is_empty() {
        note_registration(id, false);
        return;
    }
    let (mods, vk) = match parse(gesture) {
        Ok(keys) => keys,
        Err(reason) => {
            if !was_refused {
                log::error("HOTKEY", &format!("shortcut {reason}: {gesture}"));
            }
            note_registration(id, true);
            return;
        }
    };
    // SAFETY: registers a hotkey on the live window; released in `release`.
    let refused = unsafe { RegisterHotKey(hwnd, id, mods | MOD_NOREPEAT, vk) } == 0;
    if refused && !was_refused {
        log::error(
            "HOTKEY",
            &format!("shortcut {gesture} is taken by another application"),
        );
    }
    note_registration(id, refused);
}

/// Whether `vk` is a key a shortcut may use without Ctrl, Alt or Win: one that types nothing (F1-F24, Pause,
/// Scroll Lock, Insert, Page Up/Down, End, Home). Voice-typing shortcuts record these alone or with Shift.
#[must_use]
pub(crate) const fn is_standalone_vk(vk: u32) -> bool {
    matches!(vk, 0x13 | 0x21..=0x24 | 0x2D | 0x70..=0x87 | 0x91)
}

/// A gesture of only a standalone key, optionally after `Shift+` (`F13`, `Shift+F9`).
fn parse_standalone(gesture: &str) -> Option<(u32, u32)> {
    let mut tokens = gesture.split('+').map(str::trim);
    let (shift, key) = match (tokens.next()?, tokens.next(), tokens.next()) {
        (key, None, _) => (false, key),
        (shift, Some(key), None) if shift.eq_ignore_ascii_case("shift") => (true, key),
        _ => return None,
    };
    let vk = vk_of(key).filter(|vk| is_standalone_vk(*vk))?;
    Some((if shift { MOD_SHIFT } else { 0 }, vk))
}

/// The Win32 modifiers and virtual key of a C# gesture such as `Ctrl+Shift+V`, or the reason it cannot be used.
/// A lone side-specific modifier (`RightCtrl`) is reported with no modifiers.
pub(crate) fn parse(gesture: &str) -> Result<(u32, u32), &'static str> {
    if let Some(vk) = lone_modifier_vk(gesture) {
        return Ok((0, vk));
    }
    let (modifiers, vk) = match parse_standalone(gesture) {
        Some(keys) => keys,
        None => parse_with_modifiers(gesture)?,
    };
    if is_os_reserved_hotkey(modifiers, vk) {
        return Err("is reserved by Windows");
    }
    Ok((modifiers, vk))
}

/// The modifiers and key of a gesture that has Ctrl, Alt or Win.
fn parse_with_modifiers(gesture: &str) -> Result<(u32, u32), &'static str> {
    let text: Vec<u16> = gesture.encode_utf16().collect();
    let parsed = parse_hotkey_modifiers_utf16(&text);
    if !parsed.valid {
        return Err("is not a valid shortcut");
    }
    let key = &text[parsed.key_start..parsed.key_start + parsed.key_len];
    let vk = vk_of(&String::from_utf16_lossy(key)).ok_or("names an unknown key")?;
    Ok((parsed.modifiers, vk))
}

/// The virtual key of a WPF `Key` name as the settings write it (`V`, `D1`, `F5`, `Space`, `OemComma`).
fn vk_of(token: &str) -> Option<u32> {
    let lower = token.to_ascii_lowercase();
    if let [c] = lower.as_bytes()
        && c.is_ascii_alphabetic()
    {
        return Some(u32::from(c.to_ascii_uppercase()));
    }
    if let Some(n) = lower.strip_prefix('d').and_then(digit) {
        return Some(0x30 + n);
    }
    if let Some(n) = lower.strip_prefix("numpad").and_then(digit) {
        return Some(0x60 + n);
    }
    if let Some(n) = lower
        .strip_prefix('f')
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|n| (1..=24).contains(n))
    {
        return Some(0x6F + n);
    }
    named_vk(&lower)
}

/// The digit a one-character string holds.
fn digit(text: &str) -> Option<u32> {
    match text.as_bytes() {
        [b @ b'0'..=b'9'] => Some(u32::from(b - b'0')),
        _ => None,
    }
}

/// The virtual key of a named WPF `Key` (lower case).
fn named_vk(name: &str) -> Option<u32> {
    Some(match name {
        "back" => 0x08,
        "tab" => 0x09,
        "return" | "enter" => 0x0D,
        "pause" => 0x13,
        "capital" => 0x14,
        "escape" => 0x1B,
        "space" => 0x20,
        "pageup" => 0x21,
        "next" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "scroll" => 0x91,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "printscreen" => 0x2C,
        "insert" => 0x2D,
        "delete" => 0x2E,
        "multiply" => 0x6A,
        "add" => 0x6B,
        "subtract" => 0x6D,
        "decimal" => 0x6E,
        "divide" => 0x6F,
        _ => return named_oem_vk(name),
    })
}

/// The virtual key of a named OEM key (lower case).
fn named_oem_vk(name: &str) -> Option<u32> {
    Some(match name {
        "oemsemicolon" => 0xBA,
        "oemplus" => 0xBB,
        "oemcomma" => 0xBC,
        "oemminus" => 0xBD,
        "oemperiod" => 0xBE,
        "oemquestion" => 0xBF,
        "oemtilde" => 0xC0,
        "oemopenbrackets" => 0xDB,
        "oempipe" => 0xDC,
        "oemclosebrackets" => 0xDD,
        "oemquotes" => 0xDE,
        _ => return None,
    })
}

/// Releases every shortcut (`WM_DESTROY`).
///
/// # Safety
/// `hwnd` must be the live notch window, called on its UI thread.
#[cfg(windows)]
pub(crate) unsafe fn release(hwnd: HWND) {
    // SAFETY: releases our own registrations; a no-op when none exists.
    unsafe {
        UnregisterHotKey(hwnd, CLIPBOARD_ID);
        UnregisterHotKey(hwnd, PLAIN_PASTE_ID);
        UnregisterHotKey(hwnd, SPOTLIGHT_ID);
        UnregisterHotKey(hwnd, SPEECH_ID);
        UnregisterHotKey(hwnd, SPEECH_PTT_ID);
        UnregisterHotKey(hwnd, INVISIBLE_ID);
        crate::capture::hotkeys::release(hwnd);
        UnregisterHotKey(hwnd, NOTES_ID);
    }
    crate::notch::lone_key::stop();
}

/// Registers the Notes shortcut (Ctrl+Alt+Shift+N) on the notch window.
///
/// # Safety
/// `hwnd` must be the live notch window, called on its UI thread.
#[cfg(windows)]
pub(crate) unsafe fn register_notes(hwnd: HWND) {
    let mods = MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
    // SAFETY: registers a hotkey on the live window; released in `release`.
    if unsafe { RegisterHotKey(hwnd, NOTES_ID, mods, VK_N) } == 0 {
        log::error(
            "HOTKEY",
            "Ctrl+Alt+Shift+N is taken by another application; open Notes from the navigation bar",
        );
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn lone_modifiers_parse_alone_but_not_inside_a_chord() {
        assert_eq!(parse("RightCtrl"), Ok((0, 0xA3)));
        assert_eq!(lone_modifier_vk(" rightctrl "), Some(0xA3));
        assert!(parse("Ctrl+RightCtrl").is_err());
    }

    /// A shortcut another row held is registered once that row lets go, with no restart.
    #[test]
    fn a_refused_shortcut_is_registered_when_its_rival_is_cleared() {
        let hwnd: HWND = std::ptr::null_mut();
        let keys = Hotkeys::default();
        let mut cfg = NotchSettings::default();
        cfg.clipboard_hotkey = "Ctrl+Alt+Shift+F23".to_owned();
        cfg.clipboard_plain_paste_hotkey = "Ctrl+Alt+Shift+F23".to_owned();
        cfg.spotlight_enabled = false;
        // SAFETY: a null window registers thread hotkeys, released below.
        unsafe { keys.apply(hwnd, &cfg) };
        assert!(!registration_refused(CLIPBOARD_ID));
        assert!(registration_refused(PLAIN_PASTE_ID));

        cfg.clipboard_hotkey.clear();
        // SAFETY: as above.
        unsafe { keys.apply(hwnd, &cfg) };
        assert!(!registration_refused(PLAIN_PASTE_ID));

        // SAFETY: as above.
        unsafe { UnregisterHotKey(hwnd, PLAIN_PASTE_ID) };
        note_registration(PLAIN_PASTE_ID, false);
    }
}
