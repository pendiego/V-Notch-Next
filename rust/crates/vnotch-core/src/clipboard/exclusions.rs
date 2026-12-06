//! Apps whose copies are never recorded in the clipboard history (`ClipboardExcludedApps`).

/// Password managers excluded until the user changes the list.
pub const DEFAULT_EXCLUDED_APPS: &str =
    "1Password;Bitwarden;KeePass;KeePassXC;Dashlane;LastPass;Enpass;NordPass";

/// The comparable form of a process name: its file name without directories or `.exe`, lower case.
fn process_key(name: &str) -> String {
    let leaf = name.rsplit(['\\', '/']).next().unwrap_or(name).trim();
    let lower = leaf.to_ascii_lowercase();
    lower
        .strip_suffix(".exe")
        .unwrap_or(&lower)
        .trim()
        .to_owned()
}

/// Whether a copy from `source_app` (display name) or `source_executable` (path or file name)
/// comes from a process named in `list`, a semicolon-separated list of process names matched
/// without case, with or without `.exe`.
#[must_use]
pub fn is_excluded_app(list: &str, source_app: &str, source_executable: &str) -> bool {
    let sources = [process_key(source_executable), process_key(source_app)];
    list.split(';')
        .map(process_key)
        .filter(|excluded| !excluded.is_empty())
        .any(|excluded| sources.contains(&excluded))
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_EXCLUDED_APPS, is_excluded_app};

    #[test]
    fn matches_process_names_case_insensitively_with_or_without_exe() {
        let list = "KeePassXC.exe; Bitwarden";
        assert!(is_excluded_app(list, "keepassxc", ""));
        assert!(is_excluded_app(
            list,
            "",
            r"C:\Program Files\KeePassXC\KEEPASSXC.EXE"
        ));
        assert!(is_excluded_app(list, "Bitwarden", ""));
        assert!(is_excluded_app(list, "", "bitwarden.exe"));
    }

    #[test]
    fn matches_whole_names_only() {
        assert!(!is_excluded_app("KeePass", "KeePassXC", "KeePassXC.exe"));
        assert!(!is_excluded_app("KeePassXC", "KeePass", "KeePass.exe"));
        assert!(!is_excluded_app("Pass", "Bitwarden", "Bitwarden.exe"));
    }

    #[test]
    fn empty_sources_and_entries_never_match() {
        assert!(!is_excluded_app(";; ;", "", ""));
        assert!(!is_excluded_app("", "Bitwarden", "Bitwarden.exe"));
        assert!(!is_excluded_app(DEFAULT_EXCLUDED_APPS, "", ""));
    }

    #[test]
    fn default_list_covers_common_password_managers() {
        for app in [
            "1Password",
            "Bitwarden",
            "KeePass",
            "KeePassXC",
            "Dashlane",
            "LastPass",
            "Enpass",
            "NordPass",
        ] {
            assert!(
                is_excluded_app(DEFAULT_EXCLUDED_APPS, app, &format!("{app}.exe")),
                "{app}"
            );
        }
        assert!(!is_excluded_app(
            DEFAULT_EXCLUDED_APPS,
            "chrome",
            "chrome.exe"
        ));
    }
}
