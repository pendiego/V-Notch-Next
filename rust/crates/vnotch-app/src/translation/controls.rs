//! Commands the translation window sends to its model: the target language, the clipboard and the
//! buttons. Text editing itself is the window's text field.

use vnotch_core::translation::SUPPORTED_LANGUAGE_CODES;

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

impl Translation {
    /// Moves the target language to the next supported code, cancelling any running translation.
    pub(super) fn cycle_target(&mut self) {
        let codes = &SUPPORTED_LANGUAGE_CODES;
        let current = codes.iter().position(|code| *code == self.target.as_str());
        let next = codes[current.map_or(0, |i| (i + 1) % codes.len())];
        next.clone_into(&mut self.target);
        self.cancel_translation();
        self.clear_result();
        log::info("TRANSLATION", &format!("target language set to {next}"));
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
