//! What the translation window shows, as plain data the Slint session copies into the window.

use crate::i18n::tr;

use super::Translation;
use super::status::Tone;

/// The progress card shown while a model downloads or is checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Card {
    /// What is happening.
    pub(super) title: String,
    /// Whole-number progress, or `None` while it cannot be told.
    pub(super) percent: Option<u32>,
    /// Sizes and speed, or the file being checked.
    pub(super) detail: String,
}

/// Everything the window shows besides the input text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Scene {
    /// Left side of the title row.
    pub(super) title: String,
    /// Right side of the title row: the language pair.
    pub(super) languages: String,
    /// The streaming preview or the result, if any.
    pub(super) result: Option<String>,
    /// Whether the result is long enough for the smaller face.
    pub(super) result_long: bool,
    /// The status line.
    pub(super) status: String,
    /// Colour of the status line.
    pub(super) tone: Tone,
    /// The progress card; it replaces the status line.
    pub(super) card: Option<Card>,
    /// Labels of the buttons along the bottom edge, left to right.
    pub(super) buttons: Vec<String>,
}

/// Whether `text` is shown in the smaller result face: 400 characters or five line breaks.
pub(super) fn is_long(text: &str) -> bool {
    text.chars().count() >= 400 || text.matches('\n').count() >= 5
}

impl Translation {
    /// The window's current content.
    pub(super) fn scene(&self) -> Scene {
        let (status, tone) = self.status_line();
        let result = self.shown_text();
        Scene {
            title: tr("translation.title"),
            languages: self.language_pair(),
            result_long: result.is_some_and(is_long),
            result: result.map(str::to_owned),
            status,
            tone,
            card: self.card(),
            buttons: self.actions().into_iter().map(|(_, label)| label).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_long;

    #[test]
    fn long_text_is_long_by_length_or_lines() {
        assert!(!is_long(&"a".repeat(399)));
        assert!(is_long(&"a".repeat(400)));
        assert!(!is_long("1\n2\n3\n4\n5"));
        assert!(is_long("1\n2\n3\n4\n5\n6"));
    }
}
