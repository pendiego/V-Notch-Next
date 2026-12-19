//! The quick actions of a result (`QuickActionsPanel` in the original): which actions a row offers and in what
//! order. Pure: translation and the file-system check come in as functions, so the rules are testable.

use vnotch_core::spotlight::SpotlightResultKind;

use super::rows::{Kind, Row};

/// Phosphor paths of the action rows (256 canvas, filled).
const GLYPH_OPEN: &str = "M224 104a8 8 0 0 1-16 0V59.32l-66.33 66.34a8 8 0 0 1-11.32-11.32L196.68 48H152a8 8 0 0 1 0-16h64a8 8 0 0 1 8 8Zm-40 24a8 8 0 0 0-8 8v72H48V80h72a8 8 0 0 0 0-16H48a16 16 0 0 0-16 16v128a16 16 0 0 0 16 16h128a16 16 0 0 0 16-16v-72a8 8 0 0 0-8-8";
const GLYPH_ADMIN: &str = "M208 40H48a16 16 0 0 0-16 16v56c0 52.72 25.52 84.67 46.93 102.19c23.06 18.86 46 25.26 47 25.53a8 8 0 0 0 4.2 0c1-.27 23.91-6.67 47-25.53C198.48 196.67 224 164.72 224 112V56a16 16 0 0 0-16-16m0 72c0 37.07-13.66 67.16-40.6 89.42a129.3 129.3 0 0 1-39.4 22.2a128.3 128.3 0 0 1-38.92-21.81C61.82 179.51 48 149.3 48 112V56h160ZM82.34 141.66a8 8 0 0 1 11.32-11.32L112 148.69l50.34-50.35a8 8 0 0 1 11.32 11.32l-56 56a8 8 0 0 1-11.32 0Z";
const GLYPH_FOLDER: &str = "M245 110.64a16 16 0 0 0-13-6.64h-16V88a16 16 0 0 0-16-16h-69.33l-27.73-20.8a16.14 16.14 0 0 0-9.6-3.2H40a16 16 0 0 0-16 16v144a8 8 0 0 0 8 8h179.1a8 8 0 0 0 7.59-5.47l28.49-85.47a16.05 16.05 0 0 0-2.18-14.42M93.34 64l29.86 22.4A8 8 0 0 0 128 88h72v16H69.77a16 16 0 0 0-15.18 10.94L40 158.7V64Zm112 136H43.1l26.67-80H232Z";
const GLYPH_COPY: &str = "M216 32H88a8 8 0 0 0-8 8v40H40a8 8 0 0 0-8 8v128a8 8 0 0 0 8 8h128a8 8 0 0 0 8-8v-40h40a8 8 0 0 0 8-8V40a8 8 0 0 0-8-8m-56 176H48V96h112Zm48-48h-32V88a8 8 0 0 0-8-8H96V48h112Z";
const GLYPH_PIN: &str = "m235.32 81.37l-60.69-60.68a16 16 0 0 0-22.63 0l-53.63 53.8c-10.66-3.34-35-7.37-60.4 13.14a16 16 0 0 0-1.29 23.78L85 159.71l-42.66 42.63a8 8 0 0 0 11.32 11.32L96.29 171l48.29 48.29A16 16 0 0 0 155.9 224h1.13a15.93 15.93 0 0 0 11.64-6.33c19.64-26.1 17.75-47.32 13.19-60L235.33 104a16 16 0 0 0-.01-22.63M224 92.69l-57.27 57.46a8 8 0 0 0-1.49 9.22c9.46 18.93-1.8 38.59-9.34 48.62L48 100.08c12.08-9.74 23.64-12.31 32.48-12.31A40.1 40.1 0 0 1 96.81 91a8 8 0 0 0 9.25-1.51L163.32 32L224 92.68Z";
const GLYPH_UNPIN: &str = "M53.92 34.62a8 8 0 1 0-11.84 10.76L67.37 73.2A69.8 69.8 0 0 0 38 87.63a16 16 0 0 0-1.29 23.78L85 159.71l-42.66 42.63a8 8 0 0 0 11.32 11.32L96.29 171l48.29 48.29A16 16 0 0 0 155.9 224h1.13a15.93 15.93 0 0 0 11.64-6.33a89.8 89.8 0 0 0 11.58-20.27l21.84 24a8 8 0 1 0 11.84-10.76ZM155.9 208L48 100.08c10.23-8.25 21.2-12.36 32.66-12.27l87.16 95.88c-2.23 9.87-7.58 18.54-11.92 24.31m79.42-104l-44.64 44.79a8 8 0 1 1-11.33-11.3L224 92.7L163.32 32L122.1 73.35a8 8 0 0 1-11.33-11.29L152 20.7a16 16 0 0 1 22.63 0l60.69 60.68a16 16 0 0 1 0 22.62";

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
    /// Phosphor path at the row's right edge (256 canvas, filled).
    pub glyph: &'static str,
}

fn item(kind: ActionKind, label: String, glyph: &'static str) -> ActionItem {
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
