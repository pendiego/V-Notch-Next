//! Tray commands that act on the notch window itself: show or hide, reset the position and expand
//! for keyboard use (C# `MainWindow` `ToggleNotch_Click`, `ResetPosition_Click` and
//! `OpenNotchForKeyboard_Click`).

#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;

#[cfg(windows)]
use super::{State, autohide, place, request_frame, set_expanded, set_keyboard, state_ref};
use crate::log;
use crate::settings_ui::live;
#[cfg(windows)]
use crate::tray::{
    CMD_EXPAND, CMD_HIDE_FULLSCREEN, CMD_INVISIBLE, CMD_RECORD, CMD_RESET, CMD_SETTINGS,
    CMD_TOGGLE, MenuState, Tray,
};

/// Whether a greeting is playing, during which the shell ignores commands (`IsGreetingInteractionBlocked`).
#[cfg(windows)]
fn blocked(st: &State) -> bool {
    st.shell.greeting_active(st.rt.borrow().now_ms())
}

/// Runs the tray command `id` that acts on the notch itself; other ids are ignored.
///
/// # Safety
/// `hwnd` must be a live window owned by the notch module, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn run(hwnd: HWND, id: usize) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    match id {
        CMD_EXPAND => {
            // SAFETY: forwarded caller contract.
            unsafe { expand_for_keyboard(hwnd, st) };
        }
        CMD_TOGGLE => {
            // SAFETY: forwarded caller contract.
            unsafe { toggle_visible(hwnd, st) };
        }
        CMD_RESET => {
            // SAFETY: forwarded caller contract.
            unsafe { reset_position(hwnd, st) };
        }
        CMD_SETTINGS => {
            if !blocked(st) {
                crate::app_settings::open_settings("");
            }
        }
        CMD_INVISIBLE => toggle_invisible(),
        CMD_RECORD => crate::recorder::toggle(&live::current()),
        CMD_HIDE_FULLSCREEN => toggle_hide_fullscreen(),
        _ => {}
    }
}

/// Flips Invisible mode, makes it live and saves it (C# `ToggleInvisibleModeAsync`).
pub(crate) fn toggle_invisible() {
    let mut next = (*live::current()).clone();
    next.invisible_mode = !next.invisible_mode;
    live::preview(&next);
    if let Err(e) = live::apply() {
        log::error("NOTCH", &e);
    }
}

/// Flips "Hide over full-screen programs" for exclusive and windowed programs together, makes it live and saves it.
pub(crate) fn toggle_hide_fullscreen() {
    let mut next = (*live::current()).clone();
    let hidden = next.hide_on_exclusive_fullscreen || next.hide_on_windowed_fullscreen;
    next.hide_on_exclusive_fullscreen = !hidden;
    next.hide_on_windowed_fullscreen = !hidden;
    live::preview(&next);
    if let Err(e) = live::apply() {
        log::error("NOTCH", &e);
    }
}

/// Shows or hides the notch window; hiding collapses an open notch first.
///
/// # Safety
/// `hwnd` must be a live window owned by the notch module, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn toggle_visible(hwnd: HWND, st: &State) {
    if blocked(st) {
        return;
    }
    st.visible.set(!st.visible.get());
    // SAFETY: forwarded caller contract.
    unsafe { autohide::apply_visibility(hwnd, st) };
}

/// Shows the notch if hidden, expands it and hands it the keyboard.
///
/// # Safety
/// `hwnd` must be a live window owned by the notch module, called on its UI thread.
#[cfg(windows)]
unsafe fn expand_for_keyboard(hwnd: HWND, st: &State) {
    if blocked(st) || st.rt.borrow().animating() {
        return;
    }
    if !st.visible.get() {
        // SAFETY: forwarded caller contract.
        unsafe { toggle_visible(hwnd, st) };
    }
    if !st.shown.get() {
        return;
    }
    if !st.rt.borrow().is_expanded() {
        // SAFETY: forwarded caller contract.
        unsafe { set_expanded(hwnd, true) };
    }
    // SAFETY: forwarded caller contract.
    unsafe { set_keyboard(hwnd, true) };
    st.shell.focus_for_keyboard();
}

/// Clears a stored custom position and centers the notch on the primary monitor again.
///
/// # Safety
/// `hwnd` must be a live window owned by the notch module, called on its UI thread.
#[cfg(windows)]
unsafe fn reset_position(hwnd: HWND, st: &State) {
    if blocked(st) {
        return;
    }
    let cfg = live::current();
    if cfg.custom_notch_position.is_some() {
        let mut next = (*cfg).clone();
        next.custom_notch_position = None;
        live::preview(&next);
        if let Err(e) = live::apply() {
            log::error("NOTCH", &e);
        }
    }
    // SAFETY: forwarded caller contract.
    if let Err(e) = unsafe { place(hwnd) } {
        log::error("NOTCH", &e);
    }
    // SAFETY: forwarded caller contract.
    unsafe { request_frame(hwnd) };
}

/// Opens the tray menu at the cursor unless a greeting is playing.
///
/// # Safety
/// `hwnd` must be a live window owned by the notch module, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn show_tray_menu(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    if blocked(st) {
        return;
    }
    Tray::show_menu(
        hwnd,
        MenuState {
            visible: st.visible.get(),
            invisible: live::current().invisible_mode,
        },
    );
}
