//! What activating a row does, decided from the row and the keys held: run it, reveal it, copy a calculation, search
//! the web, or run one of the actions the app handles itself. Pure, so the routing is testable.

use vnotch_core::spotlight::{SpotlightResultKind, SpotlightSearchItem};

use super::rows::{Kind, Row};

/// Actions the app runs itself because the native launcher refuses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppAction {
    /// Open the settings window.
    Settings,
    /// Quit V-Notch.
    Quit,
    /// Flip "Hide over full-screen programs".
    ToggleFullscreen,
}

/// The effect of activating a row.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Open the engine item, or reveal it in Explorer.
    Run {
        /// The item.
        item: SpotlightSearchItem,
        /// Show it in its folder instead of opening it.
        reveal: bool,
    },
    /// Put this text on the clipboard (a calculation's result).
    Copy(String),
    /// Search the web for this query.
    Web(String),
    /// Run an app-level action.
    App(AppAction),
}

/// Targets of the app-level catalog entries.
const SETTINGS_TARGET: &str = "vnotch-action:openSettings";
const QUIT_TARGET: &str = "vnotch-action:quit";
const FULLSCREEN_TARGET: &str = "vnotch-action:toggleHideFullscreen";

/// The command a press of `row` runs. `reveal` is the Shift+Enter modifier; it applies to files, folders and apps.
#[must_use]
pub fn command_for(row: &Row, reveal: bool) -> Command {
    let item = match &row.kind {
        Kind::Web(query) => return Command::Web(query.clone()),
        Kind::Item(item) => item,
    };
    match item.kind {
        SpotlightResultKind::Calculation => Command::Copy(item.target.clone()),
        SpotlightResultKind::SystemAction => match app_action(&item.target) {
            Some(action) => Command::App(action),
            None => run(item, false),
        },
        SpotlightResultKind::File
        | SpotlightResultKind::Folder
        | SpotlightResultKind::Application => run(item, reveal),
        SpotlightResultKind::Settings => run(item, false),
    }
}

/// The app-level action of a system action target, if it is one.
#[must_use]
pub fn app_action(target: &str) -> Option<AppAction> {
    match target {
        SETTINGS_TARGET => Some(AppAction::Settings),
        QUIT_TARGET => Some(AppAction::Quit),
        FULLSCREEN_TARGET => Some(AppAction::ToggleFullscreen),
        _ => None,
    }
}

fn run(item: &SpotlightSearchItem, reveal: bool) -> Command {
    Command::Run {
        item: item.clone(),
        reveal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: SpotlightResultKind, target: &str) -> Row {
        Row::from_item(
            SpotlightSearchItem::new("id", kind, "title", target),
            |key: &str| key.to_owned(),
        )
    }

    #[test]
    fn calculations_copy_their_value_and_web_rows_search() {
        let calc = command_for(&row(SpotlightResultKind::Calculation, "4"), false);
        assert_eq!(calc, Command::Copy("4".to_owned()));
        let web = Row::web("rust", "https://x.test/?q=%s", |key: &str| key.to_owned());
        assert_eq!(command_for(&web, true), Command::Web("rust".to_owned()));
    }

    #[test]
    fn app_level_system_actions_are_not_sent_to_the_launcher() {
        assert_eq!(
            command_for(
                &row(SpotlightResultKind::SystemAction, SETTINGS_TARGET),
                false
            ),
            Command::App(AppAction::Settings)
        );
        assert_eq!(
            command_for(&row(SpotlightResultKind::SystemAction, QUIT_TARGET), false),
            Command::App(AppAction::Quit)
        );
        assert_eq!(
            command_for(
                &row(SpotlightResultKind::SystemAction, FULLSCREEN_TARGET),
                false
            ),
            Command::App(AppAction::ToggleFullscreen)
        );
    }

    #[test]
    fn shift_reveals_files_but_not_system_actions() {
        let file = row(SpotlightResultKind::File, "C:\\a.txt");
        assert!(matches!(
            command_for(&file, true),
            Command::Run { reveal: true, .. }
        ));
        assert!(matches!(
            command_for(&file, false),
            Command::Run { reveal: false, .. }
        ));
        let lock = row(SpotlightResultKind::SystemAction, "vnotch-action:lock");
        assert!(matches!(
            command_for(&lock, true),
            Command::Run { reveal: false, .. }
        ));
    }
}
