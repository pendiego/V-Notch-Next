//! Caret, selection and edit operations on UTF-8 text. Pure logic with no Win32 dependency.
//!
//! Positions are byte offsets that always sit on a character boundary. DirectWrite counts UTF-16
//! units, so [`TextEditor::utf16_index`] and [`TextEditor::byte_from_utf16`] convert between them.

use std::ops::Range;

/// Editable text with a caret and an optional selection.
///
/// The selection spans from `anchor` to `caret`; when they are equal there is no selection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextEditor {
    text: String,
    caret: usize,
    anchor: usize,
}

/// Whether `c` belongs to a word for word-wise caret movement.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl TextEditor {
    /// An empty editor.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An editor holding `text` with the caret at the end.
    #[cfg(test)]
    #[must_use]
    pub fn with_text(text: &str) -> Self {
        let mut editor = Self::new();
        editor.set_text(text);
        editor
    }

    /// The whole text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Caret byte offset.
    #[must_use]
    pub const fn caret(&self) -> usize {
        self.caret
    }

    /// Selected byte range, or `None` when nothing is selected.
    #[must_use]
    pub fn selection(&self) -> Option<Range<usize>> {
        (self.anchor != self.caret)
            .then(|| self.anchor.min(self.caret)..self.anchor.max(self.caret))
    }

    /// The selected text, empty when nothing is selected.
    #[must_use]
    pub fn selected_text(&self) -> &str {
        self.selection().map_or("", |range| &self.text[range])
    }

    /// Whether the text is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Replaces the whole text, moves the caret to its end and clears the selection.
    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
        self.caret = self.text.len();
        self.anchor = self.caret;
    }

    /// Inserts `s` at the caret, replacing the selection if there is one.
    pub fn insert_str(&mut self, s: &str) {
        self.delete_selection();
        self.text.insert_str(self.caret, s);
        self.caret += s.len();
        self.anchor = self.caret;
    }

    /// Removes and returns the selected text (cut).
    pub fn take_selection(&mut self) -> String {
        let taken = self.selected_text().to_owned();
        self.delete_selection();
        taken
    }

    /// Deletes the character before the caret, or the selection.
    pub fn backspace(&mut self) {
        if !self.delete_selection()
            && let Some(prev) = self.prev_boundary(self.caret)
        {
            self.text.replace_range(prev..self.caret, "");
            self.caret = prev;
            self.anchor = prev;
        }
    }

    /// Deletes the character after the caret, or the selection.
    pub fn delete_forward(&mut self) {
        if !self.delete_selection()
            && let Some(next) = self.next_boundary(self.caret)
        {
            self.text.replace_range(self.caret..next, "");
        }
    }

    /// Deletes the word before the caret (Ctrl+Backspace), or the selection.
    pub fn delete_word_back(&mut self) {
        if self.delete_selection() {
            return;
        }
        let start = self.word_left(self.caret);
        self.text.replace_range(start..self.caret, "");
        self.caret = start;
        self.anchor = start;
    }

    /// Selects the whole text.
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    /// Moves one character left; with `extend` the selection grows instead of collapsing.
    pub fn move_left(&mut self, extend: bool) {
        if !extend && let Some(range) = self.selection() {
            self.move_to(range.start, false);
            return;
        }
        let to = self.prev_boundary(self.caret).unwrap_or(0);
        self.move_to(to, extend);
    }

    /// Moves one character right; with `extend` the selection grows instead of collapsing.
    pub fn move_right(&mut self, extend: bool) {
        if !extend && let Some(range) = self.selection() {
            self.move_to(range.end, false);
            return;
        }
        let to = self.next_boundary(self.caret).unwrap_or(self.text.len());
        self.move_to(to, extend);
    }

    /// Moves to the start of the previous word.
    pub fn move_word_left(&mut self, extend: bool) {
        let to = self.word_left(self.caret);
        self.move_to(to, extend);
    }

    /// Moves to the end of the next word.
    pub fn move_word_right(&mut self, extend: bool) {
        let to = self.word_right(self.caret);
        self.move_to(to, extend);
    }

    /// Moves to the start of the text.
    pub fn move_home(&mut self, extend: bool) {
        self.move_to(0, extend);
    }

    /// Moves to the end of the text.
    pub fn move_end(&mut self, extend: bool) {
        self.move_to(self.text.len(), extend);
    }

    /// Places the caret at byte offset `at` (snapped back to a boundary), e.g. from a mouse click.
    pub fn place_caret(&mut self, at: usize, extend: bool) {
        let snapped = self.snap(at);
        self.move_to(snapped, extend);
    }

    /// The UTF-16 offset of byte offset `byte`, as DirectWrite counts positions.
    #[must_use]
    pub fn utf16_index(&self, byte: usize) -> usize {
        self.text[..self.snap(byte)].encode_utf16().count()
    }

    /// The byte offset of UTF-16 offset `units`, clamped to the end of the text.
    #[must_use]
    pub fn byte_from_utf16(&self, units: usize) -> usize {
        let mut seen = 0;
        for (byte, c) in self.text.char_indices() {
            if seen >= units {
                return byte;
            }
            seen += c.len_utf16();
        }
        self.text.len()
    }

    fn move_to(&mut self, to: usize, extend: bool) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
    }

    /// Removes the selection; returns whether one existed.
    fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection() else {
            return false;
        };
        self.text.replace_range(range.clone(), "");
        self.caret = range.start;
        self.anchor = range.start;
        true
    }

    fn snap(&self, at: usize) -> usize {
        let mut i = at.min(self.text.len());
        while !self.text.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    fn prev_boundary(&self, from: usize) -> Option<usize> {
        self.text[..from].char_indices().next_back().map(|(i, _)| i)
    }

    fn next_boundary(&self, from: usize) -> Option<usize> {
        self.text[from..]
            .chars()
            .next()
            .map(|c| from + c.len_utf8())
    }

    fn word_left(&self, from: usize) -> usize {
        let head = self.text[..from].trim_end_matches(|c: char| !is_word_char(c));
        head.trim_end_matches(is_word_char).len()
    }

    fn word_right(&self, from: usize) -> usize {
        let rest = &self.text[from..];
        let gap = rest.len() - rest.trim_start_matches(|c: char| !is_word_char(c)).len();
        let after_gap = &rest[gap..];
        let word = after_gap.len() - after_gap.trim_start_matches(is_word_char).len();
        from + gap + word
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_appends_at_caret_and_replaces_selection() {
        let mut e = TextEditor::with_text("hello");
        e.insert_str(" world");
        assert_eq!(e.text(), "hello world");
        e.select_all();
        e.insert_str("x");
        assert_eq!(e.text(), "x");
        assert_eq!(e.caret(), 1);
    }

    #[test]
    fn backspace_removes_whole_multibyte_character() {
        let mut e = TextEditor::with_text("aé😀");
        e.backspace();
        assert_eq!(e.text(), "aé");
        e.backspace();
        assert_eq!(e.text(), "a");
    }

    #[test]
    fn delete_forward_removes_character_after_caret() {
        let mut e = TextEditor::with_text("ab");
        e.move_home(false);
        e.delete_forward();
        assert_eq!(e.text(), "b");
    }

    #[test]
    fn shift_arrows_build_a_selection_that_arrow_collapses() {
        let mut e = TextEditor::with_text("abcd");
        e.move_home(false);
        e.move_right(true);
        e.move_right(true);
        assert_eq!(e.selection(), Some(0..2));
        assert_eq!(e.selected_text(), "ab");
        e.move_right(false);
        assert_eq!(e.selection(), None);
        assert_eq!(e.caret(), 2);
    }

    #[test]
    fn word_movement_skips_punctuation_and_spaces() {
        let mut e = TextEditor::with_text("one, two  three");
        e.move_word_left(false);
        assert_eq!(e.caret(), 10);
        e.move_word_left(false);
        assert_eq!(e.caret(), 5);
        e.move_home(false);
        e.move_word_right(false);
        assert_eq!(e.caret(), 3);
        e.move_word_right(false);
        assert_eq!(e.caret(), 8);
    }

    #[test]
    fn delete_word_back_removes_previous_word() {
        let mut e = TextEditor::with_text("alpha beta");
        e.delete_word_back();
        assert_eq!(e.text(), "alpha ");
    }

    #[test]
    fn take_selection_returns_and_removes_text() {
        let mut e = TextEditor::with_text("cut me");
        e.move_home(false);
        e.move_right(true);
        e.move_right(true);
        e.move_right(true);
        assert_eq!(e.take_selection(), "cut");
        assert_eq!(e.text(), " me");
    }

    #[test]
    fn utf16_conversions_round_trip_over_surrogates() {
        let e = TextEditor::with_text("a😀b");
        assert_eq!(e.utf16_index(1), 1);
        assert_eq!(e.utf16_index(5), 3);
        assert_eq!(e.byte_from_utf16(3), 5);
        assert_eq!(e.byte_from_utf16(2), 1 + "😀".len());
        assert_eq!(e.byte_from_utf16(99), e.text().len());
    }

    #[test]
    fn place_caret_snaps_inside_a_character() {
        let mut e = TextEditor::with_text("é");
        e.place_caret(1, false);
        assert_eq!(e.caret(), 0);
    }
}
