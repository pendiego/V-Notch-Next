//! Result rows: the title, source label and leading icon of each engine item and of the "Search in browser" entry,
//! plus the shortcut chip text and the confirmation key of destructive system actions.
//!
//! Pure: translation comes in as a function, so the rules are testable without the locale service.

use vnotch_core::foundation::controls::highlighted_text_fill_mask_utf8;
use vnotch_core::spotlight::{
    SpotlightResultKind, SpotlightSearchItem, requires_system_confirmation,
};

/// Phosphor paths used for rows that have no shell icon (256 canvas, filled).
const GLYPH_WEB: &str = "M216 40H40a16 16 0 0 0-16 16v144a16 16 0 0 0 16 16h176a16 16 0 0 0 16-16V56a16 16 0 0 0-16-16m0 16v32H40V56Zm0 144H40v-96h176z";
const GLYPH_CALC: &str = "M80 120h96a8 8 0 0 0 8-8V64a8 8 0 0 0-8-8H80a8 8 0 0 0-8 8v48a8 8 0 0 0 8 8m8-48h80v32H88Zm112-48H56a16 16 0 0 0-16 16v176a16 16 0 0 0 16 16h144a16 16 0 0 0 16-16V40a16 16 0 0 0-16-16m0 192H56V40h144Zm-100-68a12 12 0 1 1-12-12a12 12 0 0 1 12 12m40 0a12 12 0 1 1-12-12a12 12 0 0 1 12 12m40 0a12 12 0 1 1-12-12a12 12 0 0 1 12 12m-80 40a12 12 0 1 1-12-12a12 12 0 0 1 12 12m40 0a12 12 0 1 1-12-12a12 12 0 0 1 12 12m40 0a12 12 0 1 1-12-12a12 12 0 0 1 12 12";
const GLYPH_SETTINGS: &str = "M128 80a48 48 0 1 0 48 48a48.05 48.05 0 0 0-48-48m0 80a32 32 0 1 1 32-32a32 32 0 0 1-32 32m88-29.84q.06-2.16 0-4.32l14.92-18.64a8 8 0 0 0 1.48-7.06a107.2 107.2 0 0 0-10.88-26.25a8 8 0 0 0-6-3.93l-23.72-2.64q-1.48-1.56-3-3L186 40.54a8 8 0 0 0-3.94-6a107.7 107.7 0 0 0-26.25-10.87a8 8 0 0 0-7.06 1.49L130.16 40h-4.32L107.2 25.11a8 8 0 0 0-7.06-1.48a107.6 107.6 0 0 0-26.25 10.88a8 8 0 0 0-3.93 6l-2.64 23.76q-1.56 1.49-3 3L40.54 70a8 8 0 0 0-6 3.94a107.7 107.7 0 0 0-10.87 26.25a8 8 0 0 0 1.49 7.06L40 125.84v4.32L25.11 148.8a8 8 0 0 0-1.48 7.06a107.2 107.2 0 0 0 10.88 26.25a8 8 0 0 0 6 3.93l23.72 2.64q1.49 1.56 3 3L70 215.46a8 8 0 0 0 3.94 6a107.7 107.7 0 0 0 26.25 10.87a8 8 0 0 0 7.06-1.49L125.84 216q2.16.06 4.32 0l18.64 14.92a8 8 0 0 0 7.06 1.48a107.2 107.2 0 0 0 26.25-10.88a8 8 0 0 0 3.93-6l2.64-23.72q1.56-1.48 3-3l23.78-2.8a8 8 0 0 0 6-3.94a107.7 107.7 0 0 0 10.87-26.25a8 8 0 0 0-1.49-7.06Zm-16.1-6.5a74 74 0 0 1 0 8.68a8 8 0 0 0 1.74 5.48l14.19 17.73a91.6 91.6 0 0 1-6.23 15l-22.6 2.56a8 8 0 0 0-5.1 2.64a74 74 0 0 1-6.14 6.14a8 8 0 0 0-2.64 5.1l-2.51 22.58a91.3 91.3 0 0 1-15 6.23l-17.74-14.19a8 8 0 0 0-5-1.75h-.48a74 74 0 0 1-8.68 0a8 8 0 0 0-5.48 1.74l-17.78 14.2a91.6 91.6 0 0 1-15-6.23L82.89 187a8 8 0 0 0-2.64-5.1a74 74 0 0 1-6.14-6.14a8 8 0 0 0-5.1-2.64l-22.58-2.52a91.3 91.3 0 0 1-6.23-15l14.19-17.74a8 8 0 0 0 1.74-5.48a74 74 0 0 1 0-8.68a8 8 0 0 0-1.74-5.48L40.2 100.45a91.6 91.6 0 0 1 6.23-15L69 82.89a8 8 0 0 0 5.1-2.64a74 74 0 0 1 6.14-6.14A8 8 0 0 0 82.89 69l2.51-22.57a91.3 91.3 0 0 1 15-6.23l17.74 14.19a8 8 0 0 0 5.48 1.74a74 74 0 0 1 8.68 0a8 8 0 0 0 5.48-1.74l17.77-14.19a91.6 91.6 0 0 1 15 6.23L173.11 69a8 8 0 0 0 2.64 5.1a74 74 0 0 1 6.14 6.14a8 8 0 0 0 5.1 2.64l22.58 2.51a91.3 91.3 0 0 1 6.23 15l-14.19 17.74a8 8 0 0 0-1.74 5.53Z";
const GLYPH_LOCK: &str = "M208 80h-32V56a48 48 0 0 0-96 0v24H48a16 16 0 0 0-16 16v112a16 16 0 0 0 16 16h160a16 16 0 0 0 16-16V96a16 16 0 0 0-16-16M96 56a32 32 0 0 1 64 0v24H96Zm112 152H48V96h160zm-68-56a12 12 0 1 1-12-12a12 12 0 0 1 12 12";
const GLYPH_POWER: &str = "M120 128V48a8 8 0 0 1 16 0v80a8 8 0 0 1-16 0m60.37-78.7a8 8 0 0 0-8.74 13.4C194.74 77.77 208 101.57 208 128a80 80 0 0 1-160 0c0-26.43 13.26-50.23 36.37-65.3a8 8 0 0 0-8.74-13.4C47.9 67.38 32 96.06 32 128a96 96 0 0 0 192 0c0-31.94-15.9-60.62-43.63-78.7";
const GLYPH_BIN: &str = "M216 48h-40v-8a24 24 0 0 0-24-24h-48a24 24 0 0 0-24 24v8H40a8 8 0 0 0 0 16h8v144a16 16 0 0 0 16 16h128a16 16 0 0 0 16-16V64h8a8 8 0 0 0 0-16M96 40a8 8 0 0 1 8-8h48a8 8 0 0 1 8 8v8H96Zm96 168H64V64h128Zm-80-104v64a8 8 0 0 1-16 0v-64a8 8 0 0 1 16 0m48 0v64a8 8 0 0 1-16 0v-64a8 8 0 0 1 16 0";
const GLYPH_CAMERA: &str = "M208 56h-27.72l-13.63-20.44A8 8 0 0 0 160 32H96a8 8 0 0 0-6.65 3.56L75.71 56H48a24 24 0 0 0-24 24v112a24 24 0 0 0 24 24h160a24 24 0 0 0 24-24V80a24 24 0 0 0-24-24m8 136a8 8 0 0 1-8 8H48a8 8 0 0 1-8-8V80a8 8 0 0 1 8-8h32a8 8 0 0 0 6.66-3.56L100.28 48h55.43l13.63 20.44A8 8 0 0 0 176 72h32a8 8 0 0 1 8 8ZM128 88a44 44 0 1 0 44 44a44.05 44.05 0 0 0-44-44m0 72a28 28 0 1 1 28-28a28 28 0 0 1-28 28";
const GLYPH_CLOSE: &str = "M205.66 194.34a8 8 0 0 1-11.32 11.32L128 139.31l-66.34 66.35a8 8 0 0 1-11.32-11.32L116.69 128L50.34 61.66a8 8 0 0 1 11.32-11.32L128 116.69l66.34-66.35a8 8 0 0 1 11.32 11.32L139.31 128Z";
const GLYPH_FULLSCREEN: &str = "M216 48v48a8 8 0 0 1-16 0V67.31l-42.34 42.35a8 8 0 0 1-11.32-11.32L188.69 56H160a8 8 0 0 1 0-16h48a8 8 0 0 1 8 8M98.34 146.34L56 188.69V160a8 8 0 0 0-16 0v48a8 8 0 0 0 8 8h48a8 8 0 0 0 0-16H67.31l42.35-42.34a8 8 0 0 0-11.32-11.32M208 152a8 8 0 0 0-8 8v28.69l-42.34-42.35a8 8 0 0 0-11.32 11.32L188.69 200H160a8 8 0 0 0 0 16h48a8 8 0 0 0 8-8v-48a8 8 0 0 0-8-8M67.31 56H96a8 8 0 0 0 0-16H48a8 8 0 0 0-8 8v48a8 8 0 0 0 16 0V67.31l42.34 42.35a8 8 0 0 0 11.32-11.32Z";
const GLYPH_FOLDER: &str = "M216 72h-84.69L104 44.69A15.86 15.86 0 0 0 92.69 40H40a16 16 0 0 0-16 16v144.62A15.4 15.4 0 0 0 39.38 216h177.51A15.13 15.13 0 0 0 232 200.89V88a16 16 0 0 0-16-16M40 56h52.69l16 16H40Zm176 144H40V88h176Z";
const GLYPH_FILE: &str = "m213.66 82.34l-56-56A8 8 0 0 0 152 24H56a16 16 0 0 0-16 16v176a16 16 0 0 0 16 16h144a16 16 0 0 0 16-16V88a8 8 0 0 0-2.34-5.66M160 51.31L188.69 80H160ZM200 216H56V40h88v48a8 8 0 0 0 8 8h48z";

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
    /// A Phosphor path (256 canvas, filled).
    Glyph(&'static str),
    /// The shell icon of `path`, drawn once it has loaded; `fallback` until then and when there is none.
    Shell {
        /// File the shell reads the icon from.
        path: String,
        /// Path shown instead.
        fallback: &'static str,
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

fn shell(item: &SpotlightSearchItem, fallback: &'static str) -> Icon {
    Icon::Shell {
        path: item
            .icon_path
            .clone()
            .unwrap_or_else(|| item.target.clone()),
        fallback,
    }
}

/// The Phosphor path of a built-in system action.
#[must_use]
pub fn system_glyph(target: &str) -> &'static str {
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
