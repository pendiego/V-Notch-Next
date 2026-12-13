//! The capture shortcuts: one `RegisterHotKey` registration on the notch window per command, re-registered when
//! the settings change. An empty shortcut leaves its command unregistered, which turns that feature off.

use std::cell::RefCell;

use vnotch_core::settings::model::NotchSettings;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};

use super::{jobs, overlay};
use crate::log;
use crate::notch::hotkey::{note_registration, parse, registration_refused};

/// Hotkey id of the first capture command; the others follow in [`Command::ALL`] order.
const FIRST_ID: i32 = 0x5660;

/// A capture command that a shortcut starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Drag an area and save it as a PNG.
    Area,
    /// Save the whole monitor under the pointer.
    Full,
    /// Drag an area and copy its text.
    Ocr,
    /// Pick a colour from the screen.
    Color,
    /// Drag an area and read its QR code.
    Qr,
}

impl Command {
    /// Every command, in hotkey id order.
    pub const ALL: [Self; 5] = [Self::Area, Self::Full, Self::Ocr, Self::Color, Self::Qr];

    /// The `RegisterHotKey` id of this command.
    pub(crate) fn id(self) -> i32 {
        let index = Self::ALL.iter().position(|c| *c == self).unwrap_or(0);
        FIRST_ID + i32::try_from(index).unwrap_or(0)
    }

    /// The shortcut text this command has in `cfg`.
    fn gesture(self, cfg: &NotchSettings) -> &str {
        match self {
            Self::Area => &cfg.capture_area_hotkey,
            Self::Full => &cfg.capture_full_hotkey,
            Self::Ocr => &cfg.capture_ocr_hotkey,
            Self::Color => &cfg.capture_color_hotkey,
            Self::Qr => &cfg.capture_qr_hotkey,
        }
    }

    /// Runs the command from the UI thread.
    fn start(self) {
        match self {
            Self::Full => jobs::full_screen(),
            Self::Area => overlay::start(overlay::Purpose::Screenshot),
            Self::Ocr => overlay::start(overlay::Purpose::Ocr),
            Self::Qr => overlay::start(overlay::Purpose::Qr),
            Self::Color => overlay::start(overlay::Purpose::Color),
        }
    }
}

/// The shortcut texts currently registered, so that a settings change re-registers only what changed.
#[derive(Default)]
pub struct Slots {
    registered: RefCell<[String; 5]>,
}

/// Registers the capture shortcuts of `cfg` on `hwnd` and releases the ones that changed or were cleared.
///
/// # Safety
/// `hwnd` must be the live notch window, called on its UI thread.
pub(crate) unsafe fn apply(hwnd: HWND, slots: &Slots, cfg: &NotchSettings) {
    let mut registered = slots.registered.borrow_mut();
    for (index, command) in Command::ALL.iter().enumerate() {
        let gesture = command.gesture(cfg).trim();
        let was_refused = registration_refused(command.id());
        if registered[index] == gesture && !was_refused {
            continue;
        }
        gesture.clone_into(&mut registered[index]);
        // SAFETY: releases our own registration; a no-op when none exists.
        unsafe { UnregisterHotKey(hwnd, command.id()) };
        if gesture.is_empty() {
            note_registration(command.id(), false);
        } else {
            // SAFETY: forwarded caller contract.
            unsafe { register(hwnd, *command, gesture, was_refused) };
        }
    }
}

/// Registers one shortcut and logs why it cannot be used.
///
/// # Safety
/// `hwnd` must be the live notch window, called on its UI thread.
unsafe fn register(hwnd: HWND, command: Command, gesture: &str, was_refused: bool) {
    let (mods, vk) = match parse(gesture) {
        Ok(keys) => keys,
        Err(reason) => {
            if !was_refused {
                log::error("CAPTURE", &format!("shortcut {gesture} {reason}"));
            }
            note_registration(command.id(), true);
            return;
        }
    };
    // SAFETY: registers a hotkey on the live window; released in `release`.
    let refused = unsafe { RegisterHotKey(hwnd, command.id(), mods | MOD_NOREPEAT, vk) } == 0;
    if refused && !was_refused {
        log::error(
            "CAPTURE",
            &format!("shortcut {gesture} is taken by another application"),
        );
    }
    note_registration(command.id(), refused);
}

/// Runs the capture command whose hotkey `id` fired; other ids are not ours and are ignored.
pub(crate) fn on_hotkey(id: i32) {
    if let Some(command) = Command::ALL.iter().find(|c| c.id() == id) {
        command.start();
    }
}

/// Releases every capture shortcut (`WM_DESTROY`).
///
/// # Safety
/// `hwnd` must be the live notch window, called on its UI thread.
pub(crate) unsafe fn release(hwnd: HWND) {
    for command in Command::ALL {
        // SAFETY: releases our own registrations; a no-op when none exists.
        unsafe { UnregisterHotKey(hwnd, command.id()) };
    }
}
