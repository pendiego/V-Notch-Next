//! Commands the translation window sends to its model: the languages, the clipboard and the
//! buttons. Text editing itself is the window's text field.

use std::sync::LazyLock;

use vnotch_core::translation::{SUPPORTED_LANGUAGE_CODES, english_name};

use crate::i18n::tr;
use crate::log;
use crate::window_kit::clipboard;

use super::Translation;
use super::status::{Status, Tone};

/// Puts `text` on the clipboard, logging a refusal; returns whether it was stored.
fn to_clipboard(text: &str) -> bool {
    let stored = clipboard::set_text(text);
    if !stored {
        log::error("TRANSLATION", "clipboard refused the text");
    }
    stored
}

/// The supported language codes by English name: the order of the window's language lists.
pub(super) fn sorted_codes() -> &'static [&'static str] {
    static SORTED: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
        let mut codes = SUPPORTED_LANGUAGE_CODES.to_vec();
        codes.sort_by_key(|code| english_name(code));
        codes
    });
    &SORTED
}

impl Translation {
    /// Moves the target language to the next supported code, cancelling any running translation.
    pub(super) fn cycle_target(&mut self) {
        let codes = &SUPPORTED_LANGUAGE_CODES;
        let current = codes.iter().position(|code| *code == self.target.as_str());
        self.set_target(codes[current.map_or(0, |i| (i + 1) % codes.len())]);
    }

    /// Sets the target language, cancelling any running translation and dropping its result.
    fn set_target(&mut self, code: &str) {
        code.clone_into(&mut self.target);
        self.cancel_translation();
        self.clear_result();
        log::info("TRANSLATION", &format!("target language set to {code}"));
    }

    /// The window's source list picked row `index`: row 0 is automatic detection, the rest follow [`sorted_codes`].
    pub(super) fn pick_source(&mut self, index: usize) {
        let code = match index.checked_sub(1) {
            None => "auto",
            Some(i) => match sorted_codes().get(i) {
                Some(code) => code,
                None => return,
            },
        };
        code.clone_into(&mut self.source);
        self.cancel_translation();
        self.clear_result();
        log::info("TRANSLATION", &format!("source language set to {code}"));
    }

    /// The window's target list picked row `index` of [`sorted_codes`].
    pub(super) fn pick_target(&mut self, index: usize) {
        if let Some(code) = sorted_codes().get(index) {
            self.set_target(code);
        }
    }

    /// Exchanges the languages; with a result, the input and the result swap places too, and the new input is
    /// translated again. Does nothing while the source is auto-detected.
    pub(super) fn swap_languages(&mut self) {
        if self.source == "auto" {
            return;
        }
        std::mem::swap(&mut self.source, &mut self.target);
        if let Some(shown) = self.result.take() {
            self.replace_input(&shown.raw);
        } else {
            self.cancel_translation();
            self.clear_result();
        }
        self.submit();
    }

    /// Copies the translation result, if there is one.
    pub(super) fn copy_result(&mut self) {
        let Some(shown) = self.result.as_ref() else {
            return;
        };
        if to_clipboard(&shown.raw) {
            log::info("TRANSLATION", "result copied");
            self.status = Status::Text {
                text: tr("translation.copied"),
                tone: Tone::Normal,
            };
        } else {
            self.status = Status::Text {
                text: tr("translation.clipboardBusy"),
                tone: Tone::Error,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use vnotch_core::settings::model::NotchSettings;

    use super::super::Shown;
    use super::*;

    fn model(source: &str, target: &str, result: Option<&str>) -> Translation {
        let mut model = Translation::new(&NotchSettings::default()).expect("model");
        source.clone_into(&mut model.source);
        target.clone_into(&mut model.target);
        "hello".clone_into(&mut model.input);
        model.result = result.map(|raw| Shown {
            raw: raw.to_owned(),
            display: raw.to_owned(),
        });
        model
    }

    #[test]
    fn swap_is_ignored_while_the_source_is_auto_detected() {
        let mut m = model("auto", "pt", Some("olá"));
        m.swap_languages();
        assert_eq!((m.source.as_str(), m.target.as_str()), ("auto", "pt"));
        assert_eq!(m.input, "hello");
    }

    #[test]
    fn swap_exchanges_languages_and_puts_the_result_in_the_input() {
        let mut m = model("en", "pt", Some("olá"));
        m.swap_languages();
        assert_eq!((m.source.as_str(), m.target.as_str()), ("pt", "en"));
        assert_eq!(m.input, "olá");
    }

    #[test]
    fn language_lists_follow_the_english_names_and_picks_map_back_to_codes() {
        let codes = sorted_codes();
        assert!(
            codes
                .windows(2)
                .all(|w| english_name(w[0]) <= english_name(w[1]))
        );
        let mut m = model("en", "pt", None);
        m.pick_target(0);
        assert_eq!(m.target, codes[0]);
        m.pick_source(0);
        assert_eq!(m.source, "auto");
        m.pick_source(2);
        assert_eq!(m.source, codes[1]);
    }
}
