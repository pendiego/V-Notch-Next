//! Hook for opening the settings window from the notch and the tray.
//!
//! [`open_settings`] shows the native settings window on a page (an empty section keeps the default
//! page). Callers must not change: the AI page already calls it for its "Open settings" actions.

/// Settings section for the AI usage page (`aiUsage` in the settings model).
pub const SECTION_AI_USAGE: &str = "aiusage";

/// Settings section for the file tray and its LocalSend options (receive, auto-accept, folder, PIN).
pub const SECTION_FILE_TRAY: &str = "filetray";

/// Shows the settings window on `section`, a page id of `settings_ui::PAGES` (empty: the default page).
/// An unknown id is logged and ignored.
pub fn open_settings(section: &str) {
    let _ = crate::settings_ui::open_page(section);
}
