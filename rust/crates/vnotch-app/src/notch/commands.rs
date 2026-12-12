//! Tray commands that act on the notch window itself: show or hide, reset the position and expand
//! for keyboard use (C# `MainWindow` `ToggleNotch_Click`, `ResetPosition_Click` and
//! `OpenNotchForKeyboard_Click`).

use crate::log;
use crate::settings_ui::live;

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
