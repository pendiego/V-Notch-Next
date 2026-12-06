//! A single-line text field for inline editing, driven by the notch's keyboard events.
//!
//! Characters arrive whole (the notch pairs UTF-16 surrogates and an IME delivers its result as
//! characters). Full-width forms an East Asian IME types (`１２：３０`) are folded to their ASCII
//! forms, so a time typed in full-width mode still parses, and Backspace removes a whole emoji
//! (with its joiners, variation selectors and skin tones) rather than half of it.

use super::input::Key;

/// Longest text the field accepts (C# `CountdownInput.MaxLength`).
const MAX_CHARS: usize = 16;

/// What a key did to the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryEvent {
    /// The text changed or stayed as it was; keep editing.
    Editing,
    /// Enter: the caller decides whether the text is acceptable.
    Submit,
    /// Escape: discard the edit.
    Cancel,
}

/// Editable text with a select-all state: the first keystroke replaces the whole text, as it does in
/// the C# countdown editor.
#[derive(Debug, Clone)]
pub struct TextEntry {
    text: String,
    selected: bool,
}

/// The ASCII form of a full-width character (`U+FF01..=U+FF5E`) and of the ideographic space.
fn fold_width(c: char) -> char {
    match u32::from(c) {
        code @ 0xFF01..=0xFF5E => char::from_u32(code - 0xFEE0).unwrap_or(c),
        0x3000 => ' ',
        _ => c,
    }
}

/// Characters that attach to the one before them: zero-width joiner, variation selectors, emoji
/// skin-tone modifiers, combining marks, the keycap mark and tag characters.
fn attaches(c: char) -> bool {
    matches!(u32::from(c),
        0x200D | 0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF | 0x0300..=0x036F | 0x20E3 | 0xE0020..=0xE007F)
}

impl TextEntry {
    /// A field holding `initial` with all of it selected.
    #[must_use]
    pub fn selected(initial: &str) -> Self {
        Self {
            text: initial.to_owned(),
            selected: true,
        }
    }

    /// The current text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the whole text is selected; it is drawn highlighted and the next key replaces it.
    #[must_use]
    pub const fn is_selected(&self) -> bool {
        self.selected
    }

    /// Applies one key press.
    pub fn key(&mut self, key: Key) -> EntryEvent {
        match key {
            Key::Enter => EntryEvent::Submit,
            Key::Escape => EntryEvent::Cancel,
            Key::Backspace => {
                if self.selected {
                    self.text.clear();
                    self.selected = false;
                } else {
                    self.pop_cluster();
                }
                EntryEvent::Editing
            }
            Key::Char(c) => {
                if self.selected {
                    self.text.clear();
                    self.selected = false;
                }
                let c = fold_width(c);
                if !c.is_control() && self.text.chars().count() < MAX_CHARS {
                    self.text.push(c);
                }
                EntryEvent::Editing
            }
            Key::Delete
            | Key::Left
            | Key::Right
            | Key::Home
            | Key::End
            | Key::SelectAll
            | Key::Copy
            | Key::Cut
            | Key::Up
            | Key::Down => EntryEvent::Editing,
        }
    }

    /// Removes the last character with everything attached to it; a joiner pulls in the character
    /// before it too (`👩‍💻` goes in one press).
    fn pop_cluster(&mut self) {
        while let Some(c) = self.text.pop() {
            let joined = self.text.ends_with('\u{200D}');
            if joined {
                self.text.pop();
                continue;
            }
            if !attaches(c) {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(keys: &[Key]) -> TextEntry {
        let mut entry = TextEntry::selected("25:00");
        for &key in keys {
            entry.key(key);
        }
        entry
    }

    #[test]
    fn the_first_key_replaces_the_selection() {
        let entry = typed(&[Key::Char('9'), Key::Char('0')]);
        assert_eq!(entry.text(), "90");
        assert!(!entry.is_selected());
        assert_eq!(typed(&[Key::Backspace]).text(), "");
    }

    #[test]
    fn full_width_digits_fold_to_ascii() {
        let keys: Vec<Key> = "１２：３０".chars().map(Key::Char).collect();
        assert_eq!(typed(&keys).text(), "12:30");
    }

    #[test]
    fn backspace_removes_whole_emoji() {
        let mut keys: Vec<Key> = "1👩\u{200D}💻👍🏽".chars().map(Key::Char).collect();
        keys.push(Key::Backspace);
        assert_eq!(typed(&keys).text(), "1👩\u{200D}💻");
        keys.push(Key::Backspace);
        assert_eq!(typed(&keys).text(), "1");
        keys.push(Key::Backspace);
        assert_eq!(typed(&keys).text(), "");
    }

    #[test]
    fn length_is_capped_and_controls_are_ignored() {
        let mut keys: Vec<Key> = std::iter::repeat_n(Key::Char('1'), 20).collect();
        keys.push(Key::Char('\u{7}'));
        assert_eq!(typed(&keys).text().len(), MAX_CHARS);
        assert_eq!(typed(&[Key::Enter]).text(), "25:00");
    }
}
