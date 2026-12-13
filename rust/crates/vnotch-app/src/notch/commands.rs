//! Tray commands that act on the notch window itself: show or hide, reset the position and expand
//! for keyboard use (C# `MainWindow` `ToggleNotch_Click`, `ResetPosition_Click` and
//! `OpenNotchForKeyboard_Click`).

use crate::log;
use crate::settings_ui::live;

/// Flips Invisible mode, makes it live and saves it (C# `ToggleInvisibleModeAsync`).
pub(crate) fn toggle_invisible() {
    let on = !live::current().invisible_mode;
    if let Err(e) = live::apply_change(|s| s.invisible_mode = on) {
        log::error("NOTCH", &e);
    }
}

/// Flips "Hide over full-screen programs" for exclusive and windowed programs together, makes it live and saves it.
pub(crate) fn toggle_hide_fullscreen() {
    let current = live::current();
    let hidden = current.hide_on_exclusive_fullscreen || current.hide_on_windowed_fullscreen;
    let result = live::apply_change(|s| {
        s.hide_on_exclusive_fullscreen = !hidden;
        s.hide_on_windowed_fullscreen = !hidden;
    });
    if let Err(e) = result {
        log::error("NOTCH", &e);
    }
}
