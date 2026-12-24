//! Settings search (C# `SettingsWindow.Search.cs`): every labelled row is indexed by its label and
//! hint in the current language and in English, with its page and group as the section, and ranked by the
//! core scorer (`settings::search::evaluate_batch`, fuzzy retry included).

use vnotch_core::i18n::LocaleService;
use vnotch_core::settings::search::{SearchRowSpan, evaluate_batch, normalize_row};

use super::pages::PAGES;
use super::schema::{Control, Hint, Row};
use crate::i18n;

/// Address of one row: page index and row index within the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Index into [`PAGES`].
    pub page: usize,
    /// Index into the page's rows.
    pub row: usize,
}

impl Entry {
    /// The row this entry addresses.
    #[must_use]
    pub fn row(self) -> &'static Row {
        &PAGES[self.page].rows[self.row]
    }
}

/// Whether a row is a search result candidate (it has a label naming a setting or an action).
pub(super) fn searchable(row: &Row) -> bool {
    !matches!(
        row.control,
        Control::Section | Control::Note | Control::Warning | Control::Status(_)
    )
}

fn texts(row: &Row, tr: &dyn Fn(&str) -> String) -> (String, String) {
    let hint = match row.hint {
        Hint::Auto => tr(&format!("{}.hint", row.label)),
        Hint::Key(k) => tr(k),
        Hint::None | Hint::Dynamic(_) => String::new(),
    };
    let keywords = row.keywords.map_or_else(String::new, tr);
    // Action rows carry no label; their button caption is what the user reads.
    let label = match row.control {
        Control::Button(b) if row.label.is_empty() => b.caption,
        _ => row.label,
    };
    (tr(label), format!("{hint} {keywords}"))
}

/// A localization lookup.
type Translate<'a> = &'a dyn Fn(&str) -> String;

/// The search index for one language.
pub struct Index {
    language: String,
    arena: String,
    spans: Vec<SearchRowSpan>,
    entries: Vec<Entry>,
}

impl Index {
    /// Builds the index for the active language, adding English texts so English words always match.
    #[must_use]
    pub fn build() -> Self {
        Self::build_with(i18n::language(), &i18n::tr)
    }

    /// Builds the index for `language`, whose texts `tr` looks up (the key itself when missing).
    pub(super) fn build_with(language: String, tr: Translate<'_>) -> Self {
        let english = LocaleService::new(&[]);
        english.set_language("en");
        let en = |key: &str| -> String {
            let text = english.get(key);
            if text == key { String::new() } else { text }
        };
        let local = |key: &str| -> String {
            let text = tr(key);
            if text == key { String::new() } else { text }
        };
        let mut index = Self {
            language,
            arena: String::new(),
            spans: Vec::new(),
            entries: Vec::new(),
        };
        for (page, p) in PAGES.iter().enumerate() {
            let page_text = format!("{} {}", local(p.label), en(p.label));
            let mut section = String::new();
            for (row, r) in p.rows.iter().enumerate() {
                if matches!(r.control, Control::Section) {
                    section = format!("{page_text} {} {}", local(r.label), en(r.label));
                } else if searchable(r) {
                    index.push((Entry { page, row }, r), &section, (&local, &en));
                }
            }
        }
        index
    }

    fn push(&mut self, item: (Entry, &Row), section: &str, tr: (Translate<'_>, Translate<'_>)) {
        let (entry, row) = item;
        let (title, content) = texts(row, tr.0);
        let (title_en, content_en) = texts(row, tr.1);
        let title = if title.is_empty() {
            row.label.to_owned()
        } else {
            title
        };
        let (norm, mut span) = normalize_row(
            &format!("{title} {title_en}"),
            &format!("{content} {content_en}"),
            section,
            None,
        );
        let base = self.arena.len();
        span.title_offset += base;
        span.content_offset += base;
        span.combined_offset += base;
        self.arena.push_str(&norm);
        self.spans.push(span);
        self.entries.push(entry);
    }

    /// Whether this index was built for the active language.
    #[must_use]
    pub fn is_current(&self) -> bool {
        self.language == i18n::language()
    }

    /// Rows matching `query`, best first.
    #[must_use]
    pub fn find(&self, query: &str) -> Vec<Entry> {
        let query = query.trim();
        if query.is_empty() {
            return Vec::new();
        }
        evaluate_batch(&self.arena, &self.spans, query, None)
            .matches
            .into_iter()
            .filter_map(|m| self.entries.get(m.row_index).copied())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::schema::{ActionCx, Button, Notice, Row};
    use super::{Index, LocaleService, texts};

    fn noop(_cx: &mut ActionCx<'_>) -> Option<Notice> {
        None
    }

    #[test]
    fn button_only_row_is_indexed_by_its_caption() {
        let row = Row::button("", Button::new("aiUsage.browse", noop));
        let (title, _) = texts(&row, &|key| key.to_owned());
        assert_eq!(title, "aiUsage.browse");
    }

    #[test]
    fn a_group_name_finds_the_rows_of_the_group() {
        let svc = LocaleService::new(&[]);
        svc.set_language("en");
        let index = Index::build_with("en".to_owned(), &|key| svc.get(key));
        let found = index.find(&svc.get("settings.appearance.cards"));
        assert!(found.iter().any(|e| e.row().label == "settings.notchRoundness"));
    }
}
