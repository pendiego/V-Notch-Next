//! What the tray context menu shows: its items in the order of the native menu it replaces, their ticks, the keyboard
//! steps through them and where it opens. Plain values, so the tests run without a window.

use crate::tray::{
    CMD_CHECK_UPDATES, CMD_EXPAND, CMD_INVISIBLE, CMD_QUIT, CMD_RECORD, CMD_RESET, CMD_RESTART,
    CMD_SETTINGS, CMD_TOGGLE, CMD_WHATS_NEW, MenuState,
};

/// Width of the menu panel in DIPs; `Metrics.width` in `ui/tray/tray_menu.slint`.
pub const WIDTH: f32 = 264.0;
/// Height of one item in DIPs; `Metrics.row-h` in `ui/tray/tray_menu.slint`.
pub const ROW_H: f32 = 28.0;
/// Height of a separator in DIPs; `Metrics.sep-h` in `ui/tray/tray_menu.slint`.
pub const SEP_H: f32 = 9.0;
/// Inset of the rows from the panel's edge in DIPs; `Metrics.pad` in `ui/tray/tray_menu.slint`.
pub const PAD: f32 = 6.0;

/// One line of the menu: a command or a separator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A command. `id` is the command id the window receives in `WM_COMMAND`; `checked` ticks the line.
    Item {
        id: usize,
        label: String,
        checked: bool,
    },
    Separator,
}

/// The menu for `state`, in the order of the C# `TrayIcon.ContextMenu` (`MainWindow.xaml`). What's New and Check for
/// updates have no C# tray item; they stay after Settings, as the Rust app's own entries. `tr` translates locale keys.
#[must_use]
pub fn entries(state: MenuState, tr: impl Fn(&str) -> String) -> Vec<Entry> {
    let toggle = if state.visible {
        "tray.hide"
    } else {
        "tray.show"
    };
    let invisible = if state.invisible {
        "settings.privacy.invisible.disable"
    } else {
        "settings.privacy.invisible.enable"
    };
    let item = |id: usize, key: &str, checked: bool| Entry::Item {
        id,
        label: tr(key),
        checked,
    };
    vec![
        item(CMD_EXPAND, "tooltip.expand", false),
        item(CMD_TOGGLE, toggle, false),
        item(CMD_RESET, "tray.reset", false),
        item(CMD_RECORD, "tray.recording", false),
        Entry::Separator,
        item(CMD_SETTINGS, "tray.settings", false),
        item(CMD_WHATS_NEW, "changelog.title", false),
        item(CMD_CHECK_UPDATES, "tooltip.checkUpdates", false),
        Entry::Separator,
        item(CMD_INVISIBLE, invisible, state.invisible),
        item(CMD_RESTART, "tray.restart", false),
        Entry::Separator,
        item(CMD_QUIT, "tray.exit", false),
    ]
}

/// Height of the panel for `entries` in DIPs, including its inset.
#[must_use]
pub fn panel_height(entries: &[Entry]) -> f32 {
    let body: f32 = entries
        .iter()
        .map(|entry| match entry {
            Entry::Item { .. } => ROW_H,
            Entry::Separator => SEP_H,
        })
        .sum();
    body + 2.0 * PAD
}

/// The item the keyboard reaches from `current` one step `forward` or back: separators are skipped and the list wraps.
/// From no selection, forward starts at the first item and back at the last. `None` when there is no item.
#[must_use]
pub fn step(entries: &[Entry], current: Option<usize>, forward: bool) -> Option<usize> {
    let n = entries.len();
    if n == 0 {
        return None;
    }
    let mut at = current.unwrap_or(if forward { n - 1 } else { 0 });
    for _ in 0..n {
        at = if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        };
        if matches!(entries[at], Entry::Item { .. }) {
            return Some(at);
        }
    }
    None
}

/// Top-left corner in device pixels of a `size` panel opened at the pointer `cursor` on a monitor whose work area is
/// `work` (left, top, right, bottom). The panel opens above the pointer, as the native menu does on the tray, and
/// below it when there is no room above; it flips to the pointer's left when the right edge is short of room.
#[must_use]
pub fn anchor(
    work: (i32, i32, i32, i32),
    cursor: (i32, i32),
    (width, height): (i32, i32),
) -> (i32, i32) {
    let (left, top, right, bottom) = work;
    let x = if cursor.0 + width <= right {
        cursor.0
    } else {
        cursor.0 - width
    };
    let y = if cursor.1 - height >= top {
        cursor.1 - height
    } else {
        cursor.1
    };
    (
        x.clamp(left, (right - width).max(left)),
        y.clamp(top, (bottom - height).max(top)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(key: &str) -> String {
        key.to_owned()
    }

    fn state(visible: bool, invisible: bool) -> MenuState {
        MenuState { visible, invisible }
    }

    fn labels(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| match entry {
                Entry::Item { label, .. } => label.clone(),
                Entry::Separator => "-".to_owned(),
            })
            .collect()
    }

    #[test]
    fn entries_follow_the_native_menu_order_and_separators() {
        let got = labels(&entries(state(true, false), tr));
        assert_eq!(
            got,
            [
                "tooltip.expand",
                "tray.hide",
                "tray.reset",
                "tray.recording",
                "-",
                "tray.settings",
                "changelog.title",
                "tooltip.checkUpdates",
                "-",
                "settings.privacy.invisible.enable",
                "tray.restart",
                "-",
                "tray.exit",
            ]
        );
    }

    #[test]
    fn show_label_and_invisible_tick_follow_the_state() {
        let hidden = entries(state(false, true), tr);
        assert_eq!(labels(&hidden)[1], "tray.show");
        assert!(hidden.iter().any(|e| matches!(
            e,
            Entry::Item { id, label, checked: true } if *id == CMD_INVISIBLE && label == "settings.privacy.invisible.disable"
        )));
    }

    #[test]
    fn command_ids_are_the_ones_the_window_dispatches() {
        let ids: Vec<usize> = entries(state(true, false), tr)
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item { id, .. } => Some(*id),
                Entry::Separator => None,
            })
            .collect();
        assert_eq!(
            ids,
            [
                CMD_EXPAND,
                CMD_TOGGLE,
                CMD_RESET,
                CMD_RECORD,
                CMD_SETTINGS,
                CMD_WHATS_NEW,
                CMD_CHECK_UPDATES,
                CMD_INVISIBLE,
                CMD_RESTART,
                CMD_QUIT,
            ]
        );
    }

    #[test]
    fn step_skips_separators_and_wraps() {
        let menu = entries(state(true, false), tr);
        assert_eq!(step(&menu, None, true), Some(0));
        assert_eq!(step(&menu, None, false), Some(12));
        assert_eq!(
            step(&menu, Some(3), true),
            Some(5),
            "skips the separator at 4"
        );
        assert_eq!(
            step(&menu, Some(5), false),
            Some(3),
            "skips the separator at 4 going back"
        );
        assert_eq!(step(&menu, Some(12), true), Some(0), "wraps forward");
        assert_eq!(step(&[Entry::Separator], None, true), None);
        assert_eq!(step(&[], None, true), None);
    }

    #[test]
    fn panel_height_counts_items_separators_and_the_inset() {
        let menu = vec![
            Entry::Item {
                id: 1,
                label: String::new(),
                checked: false,
            },
            Entry::Separator,
        ];
        assert_eq!(panel_height(&menu), ROW_H + SEP_H + 2.0 * PAD);
    }

    #[test]
    fn anchor_opens_above_the_pointer_and_clamps_to_the_work_area() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(anchor(work, (500, 1040), (300, 200)), (500, 840));
        assert_eq!(
            anchor(work, (1900, 1040), (300, 200)),
            (1600, 840),
            "flips left at the right edge"
        );
        assert_eq!(
            anchor(work, (500, 100), (300, 200)),
            (500, 100),
            "opens below when there is no room above"
        );
        assert_eq!(
            anchor(work, (500, 1040), (300, 2000)),
            (500, 0),
            "clamps to the top"
        );
    }
}
