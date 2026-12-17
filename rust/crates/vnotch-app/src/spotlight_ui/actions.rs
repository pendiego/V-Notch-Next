//! The quick actions of a result (`QuickActionsPanel` in the original): which actions a row offers and in what
//! order. Pure: translation and the file-system check come in as functions, so the rules are testable.

use vnotch_core::spotlight::SpotlightResultKind;

use super::rows::{Kind, Row};

/// Segoe Fluent Icons glyphs of the action rows.
const GLYPH_OPEN: char = '\u{E8A7}';
const GLYPH_ADMIN: char = '\u{EA18}';
const GLYPH_FOLDER: char = '\u{E8B7}';
const GLYPH_COPY: char = '\u{E8C8}';
const GLYPH_PIN: char = '\u{E718}';
const GLYPH_UNPIN: char = '\u{E77A}';

/// File extensions the `runas` verb can start.
const ELEVATABLE: [&str; 6] = ["exe", "bat", "cmd", "com", "msi", "lnk"];

/// What an action does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    /// Run the row as Enter does.
    Open,
    /// Start the target as administrator.
    Elevated,
    /// Show the target in Explorer.
    Reveal,
    /// Put the target's path on the clipboard.
    CopyPath,
    /// Put a calculation's result on the clipboard.
    Copy,
    /// Pin the application.
    Pin,
    /// Unpin the application.
    Unpin,
}

/// One row of the quick actions list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionItem {
    /// What it does.
    pub kind: ActionKind,
    /// Text of the row.
    pub label: String,
    /// Glyph at the row's right edge.
    pub glyph: char,
}

fn item(kind: ActionKind, label: String, glyph: char) -> ActionItem {
    ActionItem { kind, label, glyph }
}

/// A target that is a real file-system path: not a shell moniker, a built-in action or a network share, and present.
fn is_local_path(target: &str, exists: &impl Fn(&str) -> bool) -> bool {
    !target.is_empty()
        && !target.starts_with("shell:")
        && !target.starts_with("vnotch-action:")
        && !target.starts_with("\\\\")
        && exists(target)
}

/// Whether the `runas` verb can start `target`: a program, script or shortcut that exists on disk.
#[must_use]
pub fn can_elevate(kind: SpotlightResultKind, target: &str, exists: &impl Fn(&str) -> bool) -> bool {
    matches!(kind, SpotlightResultKind::Application | SpotlightResultKind::File)
        && is_local_path(target, exists)
        && target
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ELEVATABLE.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

/// The actions `row` offers, in the original's order: open, run as administrator, show in folder, copy path, then
/// pin or unpin for an application. A calculation only copies.
#[must_use]
pub fn for_row(
    row: &Row,
    tr: impl Fn(&str) -> String,
    exists: impl Fn(&str) -> bool,
) -> Vec<ActionItem> {
    let Kind::Item(it) = &row.kind else {
        return vec![item(ActionKind::Open, tr("spotlight.open"), GLYPH_OPEN)];
    };
    if it.kind == SpotlightResultKind::Calculation {
        return vec![item(ActionKind::Copy, tr("spotlight.copy"), GLYPH_COPY)];
    }
    let open = if it.kind == SpotlightResultKind::SystemAction {
        row.title.clone()
    } else {
        tr("spotlight.open")
    };
    let mut out = vec![item(ActionKind::Open, open, GLYPH_OPEN)];
    if can_elevate(it.kind, &it.target, &exists) {
        out.push(item(ActionKind::Elevated, tr("spotlight.runAsAdmin"), GLYPH_ADMIN));
    }
    let path = matches!(
        it.kind,
        SpotlightResultKind::Application | SpotlightResultKind::File | SpotlightResultKind::Folder
    ) && is_local_path(&it.target, &exists);
    if path {
        out.push(item(ActionKind::Reveal, tr("spotlight.reveal"), GLYPH_FOLDER));
        out.push(item(ActionKind::CopyPath, tr("spotlight.copyPath"), GLYPH_COPY));
    }
    if it.kind == SpotlightResultKind::Application {
        out.push(if row.pinned {
            item(ActionKind::Unpin, tr("spotlight.unpin"), GLYPH_UNPIN)
        } else {
            item(ActionKind::Pin, tr("spotlight.pin"), GLYPH_PIN)
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use vnotch_core::spotlight::SpotlightSearchItem;

    use super::*;

    fn row(kind: SpotlightResultKind, target: &str) -> Row {
        Row::from_item(SpotlightSearchItem::new("id", kind, "Title", target), |k: &str| k.to_owned())
    }

    fn kinds(row: &Row, exists: bool) -> Vec<ActionKind> {
        for_row(row, |k: &str| k.to_owned(), |_| exists)
            .into_iter()
            .map(|a| a.kind)
            .collect()
    }

    #[test]
    fn an_installed_program_offers_every_action_in_the_originals_order() {
        use ActionKind::*;
        let app = row(SpotlightResultKind::Application, "C:\\Apps\\Code.exe");
        assert_eq!(kinds(&app, true), [Open, Elevated, Reveal, CopyPath, Pin]);
    }

    #[test]
    fn a_pinned_application_offers_unpin_and_a_store_app_has_no_path_actions() {
        use ActionKind::*;
        let mut app = row(SpotlightResultKind::Application, "shell:AppsFolder\\Pkg!App");
        app.pinned = true;
        assert_eq!(kinds(&app, true), [Open, Unpin]);
    }

    #[test]
    fn documents_reveal_and_copy_but_do_not_elevate_and_folders_never_elevate() {
        use ActionKind::*;
        assert_eq!(kinds(&row(SpotlightResultKind::File, "C:\\a.txt"), true), [Open, Reveal, CopyPath]);
        assert_eq!(kinds(&row(SpotlightResultKind::File, "C:\\a.exe"), true), [Open, Elevated, Reveal, CopyPath]);
        assert_eq!(kinds(&row(SpotlightResultKind::Folder, "C:\\dir.exe"), true), [Open, Reveal, CopyPath]);
    }

    #[test]
    fn a_missing_file_offers_only_open() {
        assert_eq!(kinds(&row(SpotlightResultKind::File, "C:\\gone.exe"), false), [ActionKind::Open]);
    }

    #[test]
    fn calculations_copy_system_actions_open_under_their_own_name_and_web_rows_open() {
        assert_eq!(kinds(&row(SpotlightResultKind::Calculation, "4"), true), [ActionKind::Copy]);
        let lock = row(SpotlightResultKind::SystemAction, "vnotch-action:lock");
        let items = for_row(&lock, |k: &str| k.to_owned(), |_| true);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "Title");
        let web = Row::web("rust", "https://x.test/?q=%s", |k: &str| k.to_owned());
        assert_eq!(kinds(&web, true), [ActionKind::Open]);
    }

    #[test]
    fn network_paths_cannot_be_elevated() {
        assert!(!can_elevate(SpotlightResultKind::Application, "\\\\host\\share\\a.exe", &|_| true));
        assert!(can_elevate(SpotlightResultKind::Application, "C:\\A.EXE", &|_| true));
    }
}
