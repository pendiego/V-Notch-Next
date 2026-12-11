//! What the translation window shows, as plain data the Slint session copies into the window.

use crate::i18n::tr;

use super::Translation;
use super::controls::sorted_codes;
use super::status::{Status, Tone};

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

/// The fixed texts of the window, in the language of the interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Labels {
    /// Left side of the title row.
    pub(super) title: String,
    /// Right side of the title row.
    pub(super) offline: String,
    /// Caption of the source language field.
    pub(super) source: String,
    /// Caption of the target language field.
    pub(super) target: String,
    /// Caption of the input card.
    pub(super) original: String,
    /// Hint in the empty result card.
    pub(super) press_enter: String,
    /// The Copy button.
    pub(super) copy: String,
    /// The Close button.
    pub(super) close: String,
    /// The Translate button.
    pub(super) translate: String,
}

/// Everything the window shows besides the input text.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of what the window shows"
)]
pub(super) struct Scene {
    /// The fixed texts.
    pub(super) labels: Labels,
    /// Name of the source language ("Detect automatically" for auto).
    pub(super) source_name: String,
    /// Name of the target language.
    pub(super) target_name: String,
    /// Row of the source language in the source list.
    pub(super) source_index: usize,
    /// Row of the target language in the target list.
    pub(super) target_index: usize,
    /// Whether the swap button works: it needs a source language that is not auto-detected.
    pub(super) swap_enabled: bool,
    /// The streaming preview or the result, if any.
    pub(super) result: Option<String>,
    /// Whether the result is long enough for the smaller face.
    pub(super) result_long: bool,
    /// Whether a translation is running.
    pub(super) translating: bool,
    /// The status line.
    pub(super) status: String,
    /// Colour of the status line.
    pub(super) tone: Tone,
    /// Whether the status line only confirms that the model is installed.
    pub(super) status_ready: bool,
    /// The progress card; it replaces the result card.
    pub(super) card: Option<Card>,
    /// Labels of the model buttons along the bottom edge, left to right.
    pub(super) buttons: Vec<String>,
}

/// Whether `text` is shown in the smaller result face: 400 characters or five line breaks.
pub(super) fn is_long(text: &str) -> bool {
    text.chars().count() >= 400 || text.matches('\n').count() >= 5
}

/// The names of the source language list (auto-detect first) and of the target language list.
pub(super) fn option_names() -> (Vec<String>, Vec<String>) {
    let target: Vec<String> = sorted_codes()
        .iter()
        .copied()
        .map(Translation::language_name)
        .collect();
    let mut source = vec![tr("translation.autoDetect")];
    source.extend(target.iter().cloned());
    (source, target)
}

impl Translation {
    /// The window's current content.
    pub(super) fn scene(&self) -> Scene {
        let (status, tone) = self.status_line();
        let result = self.shown_text();
        let codes = sorted_codes();
        let index_of = |code: &str| codes.iter().position(|c| *c == code).unwrap_or(0);
        Scene {
            labels: Labels {
                title: tr("translation.title"),
                offline: tr("translation.offline"),
                source: tr("translation.source"),
                target: tr("translation.target"),
                original: tr("translation.original"),
                press_enter: tr("translation.pressEnter"),
                copy: tr("translation.copy"),
                close: tr("translation.close"),
                translate: tr("translation.translate"),
            },
            source_name: Self::language_name(&self.source),
            target_name: Self::language_name(&self.target),
            source_index: if self.source == "auto" {
                0
            } else {
                1 + index_of(&self.source)
            },
            target_index: index_of(&self.target),
            swap_enabled: self.source != "auto",
            result_long: result.is_some_and(is_long),
            result: result.map(str::to_owned),
            translating: self.active_job.is_some(),
            status,
            tone,
            status_ready: matches!(self.status, Status::Idle) && self.model_installed,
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
