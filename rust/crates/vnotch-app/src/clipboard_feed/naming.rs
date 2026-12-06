//! Pure rules of the clipboard history that the C# store and tray apply around the native store:
//! category order, label names, approval wording and how a category is assigned to an entry.

/// Default groups every entry can be tagged with (`ClipboardHistoryStore.DefaultGroupNames`).
pub const DEFAULT_GROUPS: [&str; 6] = [
    "Work",
    "Ideas",
    "Email",
    "Shopping",
    "Receipts",
    "Important",
];

/// Default category chips in C# order (`ClipboardHistoryStore.DefaultCategoryOrder`).
pub const DEFAULT_ORDER: [&str; 16] = [
    "All",
    "Pin",
    "Links",
    "Text",
    "Code",
    "Images",
    "Colors",
    "Files",
    "Work",
    "Ideas",
    "Email",
    "Shopping",
    "Receipts",
    "Personal",
    "Important",
    "Archive",
];

/// Longest label name the editor accepts (`LabelNameBox.MaxLength`).
pub const MAX_LABEL_CHARS: usize = 64;

/// Whether `id` names a custom label: `label:` followed by 32 hex digits (`ClipboardLabel.IsCustomId`).
#[must_use]
pub fn is_custom_label(id: &str) -> bool {
    id.strip_prefix("label:")
        .is_some_and(|hex| hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The chip order: the saved order first, then missing defaults, then labels, with Archive last
/// unless the saved order placed it (`ClipboardHistoryStore.BuildCategoryOrder`).
#[must_use]
pub fn category_order(saved: &[String], label_ids: &[String]) -> Vec<String> {
    let canonical = |raw: &str| -> Option<String> {
        DEFAULT_ORDER
            .iter()
            .map(|id| (*id).to_owned())
            .chain(label_ids.iter().cloned())
            .find(|id| id.eq_ignore_ascii_case(raw))
    };
    let mut order: Vec<String> = Vec::new();
    let push = |id: String, order: &mut Vec<String>| {
        if !order.iter().any(|seen| seen.eq_ignore_ascii_case(&id)) {
            order.push(id);
        }
    };
    for raw in saved.iter().filter(|raw| !raw.is_empty()) {
        if let Some(id) = canonical(raw) {
            push(id, &mut order);
        }
    }
    for id in DEFAULT_ORDER.iter().filter(|id| **id != "Archive") {
        push((*id).to_owned(), &mut order);
    }
    for id in label_ids {
        push(id.clone(), &mut order);
    }
    push("Archive".to_owned(), &mut order);
    order
}

/// Why a label name was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelNameError {
    /// Empty after trimming, or longer than [`MAX_LABEL_CHARS`].
    Invalid,
    /// Another label already has this name (ignoring case).
    Duplicate,
}

/// The trimmed name when it can become a new label next to `existing` names (`AddLabelAsync`).
///
/// # Errors
/// Returns why the name is refused.
pub fn validate_label_name<'a>(
    name: &str,
    existing: impl IntoIterator<Item = &'a str>,
) -> Result<String, LabelNameError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_LABEL_CHARS {
        return Err(LabelNameError::Invalid);
    }
    let folded = trimmed.to_lowercase();
    if existing
        .into_iter()
        .any(|other| other.to_lowercase() == folded)
    {
        return Err(LabelNameError::Duplicate);
    }
    Ok(trimmed.to_owned())
}

/// The leaf name of a Windows or POSIX path.
#[must_use]
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The names the approval prompt lists: `Item` with no files, up to three names, or two names and
/// the remaining count (`ClipboardTray.ShowApproval`).
#[must_use]
pub fn approval_names(files: &[String]) -> String {
    match files.len() {
        0 => "Item".to_owned(),
        1..=3 => join_names(files, files.len()),
        n => format!("{} +{}", join_names(files, 2), n - 2),
    }
}

fn join_names(files: &[String], take: usize) -> String {
    files
        .iter()
        .take(take)
        .map(|path| file_name(path))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `bytes` in megabytes with one decimal and thousands separators (`{0:N1}` of `size / 1 MiB`).
#[must_use]
pub fn megabytes(bytes: i64) -> String {
    let tenths = (bytes.max(0) as f64 / (1024.0 * 1024.0) * 10.0).round() as u64;
    let whole = (tenths / 10).to_string();
    let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{grouped}.{}", tenths % 10)
}

/// Texts of several entries joined for one copy (`Environment.NewLine` twice).
#[must_use]
pub fn join_texts(texts: &[String]) -> String {
    texts.join("\r\n\r\n")
}

/// Whether a dropped file is the temporary PNG the Snipping Tool puts on the clipboard next to the
/// bitmap (`ClipboardHistoryController.IsTemporaryScreenshotPath`).
#[must_use]
pub fn is_temporary_screenshot(path: &str) -> bool {
    let name = file_name(path);
    if name.starts_with('{') && name.to_ascii_lowercase().ends_with("}.png") {
        return true;
    }
    let dir = path[..path.len() - name.len()].to_ascii_lowercase();
    dir.contains("screenclip") || dir.contains("screenshots")
}

/// What assigning an entry to a category does (`ClipboardHistoryController.AssignCategoryAsync`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Assignment {
    /// Move the entry into Private.
    Personal,
    /// Pin the entry.
    Pin,
    /// Archive the entry.
    Archive,
    /// Add the group and restore the entry from the archive.
    Group(String),
    /// Restore the entry from the archive.
    Unarchive,
    /// The category takes no assignment (a type filter such as Images).
    None,
}

/// The assignment for dropping onto `category`; `labels` are the custom label ids.
#[must_use]
pub fn assignment(category: &str, labels: &[String]) -> Assignment {
    let is_label = DEFAULT_GROUPS
        .iter()
        .any(|g| g.eq_ignore_ascii_case(category))
        || labels.iter().any(|l| l.eq_ignore_ascii_case(category))
        || is_custom_label(category);
    if category.eq_ignore_ascii_case("Personal") {
        Assignment::Personal
    } else if category == "Pin" {
        Assignment::Pin
    } else if category == "Archive" {
        Assignment::Archive
    } else if is_label {
        Assignment::Group(category.to_owned())
    } else if category == "All" {
        Assignment::Unarchive
    } else {
        Assignment::None
    }
}

/// `groups` with `group` added once, keeping the existing order.
#[must_use]
pub fn with_group(groups: &[String], group: &str) -> Vec<String> {
    let mut out = groups.to_vec();
    if !out.iter().any(|g| g == group) {
        out.push(group.to_owned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn default_order_puts_labels_before_archive() {
        let label = "label:0123456789abcdef0123456789abcdef".to_owned();
        let order = category_order(&[], std::slice::from_ref(&label));
        assert_eq!(order.len(), 17);
        assert_eq!(order[14], "Important");
        assert_eq!(order[15], label);
        assert_eq!(order[16], "Archive");
    }

    #[test]
    fn saved_order_wins_and_new_labels_follow_archive() {
        let saved = strings(&["archive", "pin", "Bogus", "All", "pin"]);
        let label = "label:0123456789abcdef0123456789abcdef".to_owned();
        let order = category_order(&saved, std::slice::from_ref(&label));
        assert_eq!(&order[..3], &strings(&["Archive", "Pin", "All"])[..]);
        assert_eq!(order.last(), Some(&label));
        assert_eq!(order.len(), 17);
        assert!(!order.iter().any(|id| id == "Bogus"));
    }

    #[test]
    fn custom_label_ids_need_32_hex_digits() {
        assert!(is_custom_label("label:0123456789ABCDEF0123456789abcdef"));
        assert!(!is_custom_label("label:0123"));
        assert!(!is_custom_label("Work"));
        assert!(!is_custom_label("label:0123456789abcdef0123456789abcdeg"));
    }

    #[test]
    fn label_names_are_trimmed_bounded_and_unique() {
        assert_eq!(
            validate_label_name("  Trips ", ["Work"]),
            Ok("Trips".to_owned())
        );
        assert_eq!(validate_label_name("   ", []), Err(LabelNameError::Invalid));
        assert_eq!(
            validate_label_name(&"x".repeat(65), []),
            Err(LabelNameError::Invalid)
        );
        assert_eq!(validate_label_name(&"é".repeat(64), []), Ok("é".repeat(64)));
        assert_eq!(
            validate_label_name("WORK", ["Work"]),
            Err(LabelNameError::Duplicate)
        );
    }

    #[test]
    fn approval_names_follow_the_tray() {
        assert_eq!(approval_names(&[]), "Item");
        assert_eq!(approval_names(&strings(&[r"C:\a\b.zip"])), "b.zip");
        assert_eq!(
            approval_names(&strings(&[r"C:\a.iso", "/x/b.iso", r"C:\c.iso"])),
            "a.iso, b.iso, c.iso"
        );
        assert_eq!(
            approval_names(&strings(&["a", "b", "c", "d", "e"])),
            "a, b +3"
        );
    }

    #[test]
    fn megabytes_round_to_one_decimal_with_grouping() {
        assert_eq!(megabytes(52 * 1024 * 1024 + 300 * 1024), "52.3");
        assert_eq!(megabytes(1_234_567 * 1024 * 1024), "1,234,567.0");
        assert_eq!(megabytes(-5), "0.0");
    }

    #[test]
    fn screenshot_temp_files_are_recognised() {
        assert!(is_temporary_screenshot(r"C:\Temp\{A1B2}.PNG"));
        assert!(is_temporary_screenshot(
            r"C:\Users\x\AppData\ScreenClip\shot.png"
        ));
        assert!(!is_temporary_screenshot(r"C:\Users\x\Documents\report.png"));
        assert!(!is_temporary_screenshot(r"C:\Screenshots.png"));
    }

    #[test]
    fn assignments_follow_the_controller() {
        let custom = "label:0123456789abcdef0123456789abcdef".to_owned();
        assert_eq!(assignment("personal", &[]), Assignment::Personal);
        assert_eq!(assignment("Pin", &[]), Assignment::Pin);
        assert_eq!(assignment("Archive", &[]), Assignment::Archive);
        assert_eq!(
            assignment("work", &[]),
            Assignment::Group("work".to_owned())
        );
        assert_eq!(assignment(&custom, &[]), Assignment::Group(custom.clone()));
        assert_eq!(assignment("All", &[]), Assignment::Unarchive);
        assert_eq!(assignment("Images", &[]), Assignment::None);
        assert_eq!(with_group(&strings(&["Work"]), "Work"), strings(&["Work"]));
        assert_eq!(
            with_group(&strings(&["Work"]), "Ideas"),
            strings(&["Work", "Ideas"])
        );
    }

    #[test]
    fn texts_join_with_blank_line() {
        assert_eq!(join_texts(&strings(&["a", "b"])), "a\r\n\r\nb");
    }
}
