//! Result rows: the title, source label and leading icon of each engine item and of the "Search in browser" entry,
//! plus the shortcut chip text and the confirmation key of destructive system actions.
//!
//! Pure: translation comes in as a function, so the rules are testable without the locale service.

use vnotch_core::foundation::controls::highlighted_text_fill_mask_utf8;
use vnotch_core::spotlight::{
    SpotlightResultKind, SpotlightSearchItem, requires_system_confirmation,
};

/// Segoe Fluent Icons glyphs used for rows that have no shell icon.
const GLYPH_WEB: char = '\u{E774}';
const GLYPH_CALC: char = '\u{E8EF}';
const GLYPH_SETTINGS: char = '\u{E713}';
const GLYPH_LOCK: char = '\u{E72E}';
const GLYPH_POWER: char = '\u{E7E8}';
const GLYPH_BIN: char = '\u{E74D}';
const GLYPH_CAMERA: char = '\u{E722}';
const GLYPH_CLOSE: char = '\u{E711}';
const GLYPH_FULLSCREEN: char = '\u{E740}';
const GLYPH_FOLDER: char = '\u{E8B7}';
const GLYPH_FILE: char = '\u{E8A5}';

/// Destructive system actions that ask for a second activation before they run.
const CONFIRM_TARGETS: [&str; 4] = [
    "vnotch-action:shutdown",
    "vnotch-action:restart",
    "vnotch-action:sleep",
    "vnotch-action:emptyRecycleBin",
];

/// The leading icon of a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Icon {
    /// A Segoe Fluent Icons glyph.
    Glyph(char),
    /// The shell icon of `path`, drawn once it has loaded; `fallback` until then and when there is none.
    Shell {
        /// File the shell reads the icon from.
        path: String,
        /// Glyph shown instead.
        fallback: char,
    },
}

/// What activating a row does.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// An engine result: an app, file, folder, calculation or system action.
    Item(SpotlightSearchItem),
    /// "Search in browser" for this query.
    Web(String),
}

/// One row of the result list.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Text on the left.
    pub title: String,
    /// Muted text on the right.
    pub source: String,
    /// Leading icon.
    pub icon: Icon,
    /// What activating the row does.
    pub kind: Kind,
    /// Whether the application is pinned: the row draws the pin badge.
    pub pinned: bool,
}

impl Row {
    /// The row for an engine result; `tr` translates the `spotlight.*` keys the engine uses for titles and labels.
    #[must_use]
    pub fn from_item(item: SpotlightSearchItem, tr: impl Fn(&str) -> String) -> Self {
        Self {
            title: title_of(&item.title, &tr),
            source: source_of(&item, &tr),
            icon: icon_of(&item),
            pinned: item.is_pinned,
            kind: Kind::Item(item),
        }
    }

    /// The "Search in browser" row for `query`, sourced from the host of the search address.
    #[must_use]
    pub fn web(query: &str, search_url: &str, tr: impl Fn(&str) -> String) -> Self {
        Self {
            title: tr("spotlight.webSearch").replace("{0}", query),
            source: host_label(search_url),
            icon: Icon::Glyph(GLYPH_WEB),
            kind: Kind::Web(query.to_owned()),
            pinned: false,
        }
    }

    /// The engine item this row runs, or `None` for the browser entry.
    #[must_use]
    pub const fn item(&self) -> Option<&SpotlightSearchItem> {
        match &self.kind {
            Kind::Item(item) => Some(item),
            Kind::Web(_) => None,
        }
    }

    /// Whether activating this row needs a second press first (shutdown, restart, sleep, empty the Recycle Bin).
    #[must_use]
    pub fn needs_confirmation(&self) -> bool {
        self.item()
            .is_some_and(|item| requires_system_confirmation(item.kind, &item.target))
    }
}

/// The confirmation key of a destructive system action, as a `'static` string the confirm gate can hold; empty for
/// every other target.
#[must_use]
pub fn confirm_key(target: &str) -> &'static str {
    CONFIRM_TARGETS
        .iter()
        .find(|known| **known == target)
        .copied()
        .unwrap_or("")
}

/// The shortcut as the chip shows it (`Alt+Space`), or `None` when the shortcut is off.
#[must_use]
pub fn chip_label(gesture: &str) -> Option<String> {
    let parts: Vec<&str> = gesture
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join("+"))
}

/// The host of a search address (`https://www.google.com/search?q=%s` → `google.com`).
#[must_use]
pub fn host_label(search_url: &str) -> String {
    let rest = search_url
        .split_once("://")
        .map_or(search_url, |(_, after)| after);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

/// The folder a path lives in, by its name (`C:\Users\me\a.txt` → `me`).
#[must_use]
pub fn parent_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    let Some(split) = trimmed.rfind(['\\', '/']) else {
        return String::new();
    };
    let parent = trimmed[..split].trim_end_matches(['\\', '/']);
    parent.rsplit(['\\', '/']).next().unwrap_or("").to_owned()
}

fn title_of(raw: &str, tr: &impl Fn(&str) -> String) -> String {
    if raw.starts_with("spotlight.") {
        tr(raw)
    } else {
        raw.to_owned()
    }
}

fn source_of(item: &SpotlightSearchItem, tr: &impl Fn(&str) -> String) -> String {
    match item.kind {
        SpotlightResultKind::Application => tr("spotlight.kind.application"),
        SpotlightResultKind::File | SpotlightResultKind::Folder => parent_name(&item.target),
        SpotlightResultKind::Calculation => title_of(&item.subtitle, tr),
        SpotlightResultKind::SystemAction if super::command::app_action(&item.target).is_some() => {
            vnotch_core::branding::DISPLAY_NAME.to_owned()
        }
        SpotlightResultKind::Settings | SpotlightResultKind::SystemAction => "Windows".to_owned(),
    }
}

fn icon_of(item: &SpotlightSearchItem) -> Icon {
    match item.kind {
        SpotlightResultKind::Application | SpotlightResultKind::File => shell(item, GLYPH_FILE),
        SpotlightResultKind::Folder => shell(item, GLYPH_FOLDER),
        SpotlightResultKind::Calculation => Icon::Glyph(GLYPH_CALC),
        SpotlightResultKind::Settings => Icon::Glyph(GLYPH_SETTINGS),
        SpotlightResultKind::SystemAction => Icon::Glyph(system_glyph(&item.target)),
    }
}

fn shell(item: &SpotlightSearchItem, fallback: char) -> Icon {
    Icon::Shell {
        path: item
            .icon_path
            .clone()
            .unwrap_or_else(|| item.target.clone()),
        fallback,
    }
}

/// The glyph of a built-in system action.
#[must_use]
pub fn system_glyph(target: &str) -> char {
    match target {
        "vnotch-action:lock" => GLYPH_LOCK,
        "vnotch-action:restart"
        | "vnotch-action:shutdown"
        | "vnotch-action:sleep"
        | "vnotch-action:signOut"
        | "vnotch-action:hibernate"
        | "vnotch-action:advancedRestart" => GLYPH_POWER,
        "vnotch-action:emptyRecycleBin" | "shell:RecycleBinFolder" => GLYPH_BIN,
        "vnotch-action:screenshots" => GLYPH_CAMERA,
        "vnotch-action:quit" => GLYPH_CLOSE,
        "vnotch-action:toggleHideFullscreen" => GLYPH_FULLSCREEN,
        _ => GLYPH_SETTINGS,
    }
}

/// One run of a title: `hit` when the query matches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// The run's text.
    pub text: String,
    /// Whether the query matches the run.
    pub hit: bool,
}

/// `title` cut into runs at the places every space-separated word of `query` matches, ignoring case; empty when no
/// word matches (the title is then drawn whole).
#[must_use]
pub fn title_parts(title: &str, query: &str) -> Vec<Part> {
    let mut mask = vec![0u8; title.encode_utf16().count()];
    if !matches!(highlighted_text_fill_mask_utf8(title, query, &mut mask), Ok((true, _))) {
        return Vec::new();
    }
    let mut parts: Vec<Part> = Vec::new();
    let mut unit = 0;
    for ch in title.chars() {
        let hit = mask[unit] != 0;
        unit += ch.len_utf16();
        match parts.last_mut() {
            Some(last) if last.hit == hit => last.text.push(ch),
            _ => parts.push(Part {
                text: ch.to_string(),
                hit,
            }),
        }
    }
    parts
}

/// The rest of `title` after `query` when the title starts with the query (ignoring case) and is longer: the dim
/// inline completion.
#[must_use]
pub fn completion<'a>(query: &str, title: &'a str) -> Option<&'a str> {
    if query.is_empty() {
        return None;
    }
    let (cut, _) = title.char_indices().nth(query.chars().count())?;
    (title[..cut].to_lowercase() == query.to_lowercase()).then(|| &title[cut..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_mark_every_matching_word_and_skip_unmatched_titles() {
        let parts = title_parts("Visual Studio Code", "co vis");
        let shown: Vec<(&str, bool)> = parts.iter().map(|p| (p.text.as_str(), p.hit)).collect();
        assert_eq!(
            shown,
            [("Vis", true), ("ual Studio ", false), ("Co", true), ("de", false)]
        );
        assert!(title_parts("Calculator", "zzz").is_empty());
        assert!(title_parts("Calculator", "  ").is_empty());
    }

    #[test]
    fn parts_keep_wide_characters_whole() {
        let parts = title_parts("𝒜 café", "caf");
        assert_eq!(parts.iter().map(|p| p.text.as_str()).collect::<String>(), "𝒜 café");
        assert!(parts.iter().any(|p| p.hit && p.text == "caf"));
    }

    #[test]
    fn completion_is_the_title_tail_only_for_a_longer_title_with_the_query_as_prefix() {
        assert_eq!(completion("vis", "Visual Studio"), Some("ual Studio"));
        assert_eq!(completion("VISUAL STUDIO", "Visual Studio"), None);
        assert_eq!(completion("x", "Visual"), None);
        assert_eq!(completion("", "Visual"), None);
        assert_eq!(completion("é", "École"), Some("cole"));
    }

    fn identity(key: &str) -> String {
        key.to_owned()
    }

    fn item(
        kind: SpotlightResultKind,
        title: &str,
        target: &str,
        subtitle: &str,
    ) -> SpotlightSearchItem {
        SpotlightSearchItem::new("id", kind, title, target).with_subtitle(subtitle)
    }

    #[test]
    fn engine_title_keys_are_translated_and_plain_titles_pass_through() {
        let tr = |key: &str| format!("[{key}]");
        let lock = Row::from_item(
            item(
                SpotlightResultKind::SystemAction,
                "spotlight.system.lock",
                "vnotch-action:lock",
                "",
            ),
            tr,
        );
        assert_eq!(lock.title, "[spotlight.system.lock]");
        let app = Row::from_item(
            item(
                SpotlightResultKind::Application,
                "Calculator",
                "C:\\calc.exe",
                "spotlight.kind.application",
            ),
            identity,
        );
        assert_eq!(app.title, "Calculator");
    }

    #[test]
    fn files_show_their_folder_and_folders_their_own_parent() {
        assert_eq!(parent_name("C:\\Users\\me\\a.txt"), "me");
        assert_eq!(parent_name("C:\\Users\\me\\"), "Users");
        assert_eq!(parent_name("C:\\a.txt"), "C:");
        assert_eq!(parent_name("a.txt"), "");
        let file = Row::from_item(
            item(
                SpotlightResultKind::File,
                "a.txt",
                "C:\\Users\\me\\a.txt",
                "C:\\Users\\me",
            ),
            identity,
        );
        assert_eq!(file.source, "me");
    }

    #[test]
    fn calculation_shows_its_expression_as_source() {
        let calc = Row::from_item(
            item(SpotlightResultKind::Calculation, "4", "4", "2 + 2 ="),
            identity,
        );
        assert_eq!(calc.source, "2 + 2 =");
        assert_eq!(calc.icon, Icon::Glyph(GLYPH_CALC));
    }

    #[test]
    fn system_actions_are_attributed_to_the_app_or_to_windows() {
        let quit = Row::from_item(
            item(
                SpotlightResultKind::SystemAction,
                "x",
                "vnotch-action:quit",
                "",
            ),
            identity,
        );
        let lock = Row::from_item(
            item(
                SpotlightResultKind::SystemAction,
                "x",
                "vnotch-action:lock",
                "",
            ),
            identity,
        );
        assert_eq!(quit.source, vnotch_core::branding::DISPLAY_NAME);
        assert_eq!(lock.source, "Windows");
    }

    #[test]
    fn only_destructive_system_actions_need_confirmation() {
        let shutdown = Row::from_item(
            item(
                SpotlightResultKind::SystemAction,
                "x",
                "vnotch-action:shutdown",
                "",
            ),
            identity,
        );
        let lock = Row::from_item(
            item(
                SpotlightResultKind::SystemAction,
                "x",
                "vnotch-action:lock",
                "",
            ),
            identity,
        );
        assert!(shutdown.needs_confirmation());
        assert!(!lock.needs_confirmation());
        assert_eq!(
            confirm_key("vnotch-action:shutdown"),
            "vnotch-action:shutdown"
        );
        assert_eq!(confirm_key("vnotch-action:lock"), "");
    }

    #[test]
    fn web_row_quotes_the_query_and_names_the_search_host() {
        let row = Row::web("sc", "https://www.google.com/search?q=%s", |key| {
            if key == "spotlight.webSearch" {
                "Search in browser: \"{0}\"".to_owned()
            } else {
                key.to_owned()
            }
        });
        assert_eq!(row.title, "Search in browser: \"sc\"");
        assert_eq!(row.source, "google.com");
        assert!(row.item().is_none());
        assert!(!row.needs_confirmation());
    }

    #[test]
    fn chip_text_is_the_shortcut_or_nothing_when_off() {
        assert_eq!(chip_label("Alt+Space").as_deref(), Some("Alt+Space"));
        assert_eq!(chip_label("Ctrl + Alt + K").as_deref(), Some("Ctrl+Alt+K"));
        assert_eq!(chip_label("   "), None);
        assert_eq!(chip_label(""), None);
    }
}
