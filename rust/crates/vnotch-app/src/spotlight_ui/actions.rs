//! The quick actions of a result (`QuickActionsPanel` in the original): which actions a row offers and in what
//! order. Pure: translation and the file-system check come in as functions, so the rules are testable.

use vnotch_core::spotlight::SpotlightResultKind;

use super::rows::{Kind, Row};

/// Iconoir paths of the action rows (24 canvas, filled).
const GLYPH_OPEN: &str = "M8 20.25L20.25 20.25L20.25 3.75L3.75 3.75L3.75 16Q3.75 16.31 3.53 16.53Q3.31 16.75 3 16.75Q2.69 16.75 2.47 16.53Q2.25 16.31 2.25 16L2.25 3.6Q2.25 2.25 3.6 2.25L20.4 2.25Q21.75 2.25 21.75 3.6L21.75 20.4Q21.75 21.75 20.4 21.75L8 21.75Q7.69 21.75 7.47 21.53Q7.25 21.31 7.25 21Q7.25 20.69 7.47 20.47Q7.69 20.25 8 20.25ZM2.97 19.97L10.19 12.75L8 12.75Q7.69 12.75 7.47 12.53Q7.25 12.31 7.25 12Q7.25 11.69 7.47 11.47Q7.69 11.25 8 11.25L12 11.25Q12.27 11.25 12.47 11.42Q12.5 11.44 12.53 11.47Q12.75 11.69 12.75 12L12.75 16Q12.75 16.31 12.53 16.53Q12.31 16.75 12 16.75Q11.69 16.75 11.47 16.53Q11.25 16.31 11.25 16L11.25 13.81L4.03 21.03Q3.81 21.25 3.5 21.25Q3.19 21.25 2.97 21.03Q2.75 20.81 2.75 20.5Q2.75 20.19 2.97 19.97Z";
const GLYPH_ADMIN: &str = "M4.26 18.11L2.39 5.02Q2.16 3.42 3.74 3.07L11.4 1.36Q12 1.23 12.6 1.36L20.26 3.07Q21.84 3.42 21.61 5.02L19.74 18.11Q19.15 22.25 12 22.25Q4.85 22.25 4.26 18.11ZM5.74 17.89Q6.15 20.75 12 20.75Q17.85 20.75 18.26 17.89L20.13 4.81Q20.16 4.58 19.93 4.53L12.27 2.83Q12 2.77 11.73 2.83L4.07 4.53Q3.84 4.58 3.87 4.81Z";
const GLYPH_FOLDER: &str = "M1.25 4.6Q1.25 3.25 2.6 3.25L8.78 3.25Q9.28 3.25 9.66 3.58L12.78 6.25L21.4 6.25Q22.75 6.25 22.75 7.6L22.75 19.4Q22.75 20.75 21.4 20.75L2.6 20.75Q1.25 20.75 1.25 19.4ZM2.75 11.75L2.75 19.25L21.25 19.25L21.25 11.75ZM21.25 10.25L21.25 7.75L12.72 7.75Q12.22 7.75 11.84 7.43L8.72 4.75L2.75 4.75L2.75 10.25Z";
const GLYPH_COPY: &str = "M19.4 20.75L9.6 20.75Q8.25 20.75 8.25 19.4L8.25 15.75L4.6 15.75Q3.25 15.75 3.25 14.4L3.25 4.6Q3.25 3.25 4.6 3.25L14.4 3.25Q15.75 3.25 15.75 4.6L15.75 8.25L19.4 8.25Q20.75 8.25 20.75 9.6L20.75 19.4Q20.75 20.75 19.4 20.75ZM19.25 19.25L19.25 9.75L9.75 9.75L9.75 19.25ZM8.25 14.25L8.25 9.6Q8.25 8.25 9.6 8.25L14.25 8.25L14.25 4.75L4.75 4.75L4.75 14.25Z";
const GLYPH_PIN: &str = "M4.47 10.02Q4.25 9.8 4.25 9.48Q4.25 9.18 4.47 8.95L6.17 7.26Q6.42 7.01 6.77 7.04L10.17 7.39L14.59 2.19Q14.6 2.16 14.63 2.14Q14.85 1.92 15.16 1.92Q15.47 1.92 15.69 2.14L21.54 7.99Q21.56 8.01 21.58 8.04Q21.78 8.27 21.75 8.58Q21.73 8.89 21.49 9.09L16.28 13.51L16.64 16.9Q16.67 17.26 16.42 17.51L14.72 19.21Q14.5 19.43 14.19 19.43Q13.88 19.43 13.66 19.21L9.76 15.3L3.53 21.53Q3.31 21.75 3 21.75Q2.69 21.75 2.47 21.53Q2.25 21.31 2.25 21Q2.25 20.69 2.47 20.47L8.7 14.24ZM6.06 9.48L14.19 17.62L15.11 16.7L14.75 13.27Q14.71 12.88 15.01 12.62L19.9 8.48L15.2 3.78L11.06 8.67Q10.8 8.97 10.41 8.93L6.97 8.57Z";
const GLYPH_UNPIN: &str = "M3.53 2.47L21.53 20.47Q21.75 20.69 21.75 21Q21.75 21.31 21.53 21.53Q21.31 21.75 21 21.75Q20.69 21.75 20.47 21.53L16.44 17.5Q16.43 17.5 16.42 17.51L14.72 19.21Q14.5 19.43 14.19 19.43Q13.88 19.43 13.66 19.21L9.76 15.3L3.53 21.53Q3.31 21.75 3 21.75Q2.69 21.75 2.47 21.53Q2.25 21.31 2.25 21Q2.25 20.69 2.47 20.47L8.7 14.24L4.47 10.02Q4.25 9.8 4.25 9.48Q4.25 9.18 4.47 8.95L6.17 7.26Q6.17 7.25 6.18 7.24L2.47 3.53Q2.25 3.31 2.25 3Q2.25 2.69 2.47 2.47Q2.69 2.25 3 2.25Q3.31 2.25 3.53 2.47ZM10.91 6.51L14.59 2.19Q14.79 1.95 15.1 1.92Q15.4 1.9 15.64 2.1Q15.66 2.12 15.69 2.14L21.54 7.99Q21.76 8.21 21.76 8.52Q21.76 8.83 21.54 9.05Q21.51 9.07 21.49 9.09L17.18 12.75Q16.95 12.95 16.64 12.92Q16.33 12.9 16.13 12.66Q15.93 12.42 15.95 12.11Q15.98 11.8 16.21 11.6L19.9 8.48L15.2 3.78L12.06 7.49Q11.86 7.72 11.55 7.75Q11.24 7.77 11 7.57Q10.76 7.37 10.74 7.06Q10.71 6.75 10.91 6.51ZM15.04 16.1L7.57 8.63L6.97 8.57L6.06 9.48L14.19 17.62L15.11 16.7Z";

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
    /// Iconoir path at the row's right edge (24 canvas, filled).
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
