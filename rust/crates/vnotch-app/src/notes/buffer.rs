//! Editable text with a caret and an optional selection, for the Notes page's fields and its editor.
//!
//! The caret is a byte index that always sits on a character boundary. The selection runs from `anchor` to the caret
//! in either direction. Positions handed to DirectWrite are UTF-16 offsets, so the conversions both ways live here too.

use std::ops::Range;

/// Text with a caret and an optional selection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Buffer {
    text: String,
    caret: usize,
    anchor: Option<usize>,
}

impl Buffer {
    /// A buffer holding `text` with the caret at its end.
    #[must_use]
    #[cfg(test)]
    pub fn with_text(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            caret: text.len(),
            anchor: None,
        }
    }

    /// The text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The caret as a byte index.
    #[must_use]
    pub const fn caret(&self) -> usize {
        self.caret
    }

    /// Whether the text is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The selected byte range, when something is selected.
    #[must_use]
    pub fn selection(&self) -> Option<Range<usize>> {
        let anchor = self.anchor?;
        (anchor != self.caret).then(|| anchor.min(self.caret)..anchor.max(self.caret))
    }

    /// The selected text, empty when nothing is selected.
    #[must_use]
    pub fn selected_text(&self) -> &str {
        self.selection().map_or("", |r| &self.text[r])
    }

    /// Replaces the text; the caret goes to its end and nothing is selected.
    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
        self.caret = self.text.len();
        self.anchor = None;
    }

    /// Empties the buffer.
    pub fn clear(&mut self) {
        self.set_text("");
    }

    /// Selects the whole text, with the caret at its end.
    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.len();
    }

    /// Inserts `input` over the selection (or at the caret). Control characters are dropped, except newlines when
    /// `multiline` is set. Insertion stops at `limit` characters. Returns whether the text changed.
    pub fn insert(&mut self, input: &str, multiline: bool, limit: usize) -> bool {
        let removed = self.remove_selection();
        let mut count = self.text.chars().count();
        let mut changed = removed;
        for c in input.chars() {
            let keep = if c == '\n' {
                multiline
            } else {
                !c.is_control()
            };
            if !keep || count >= limit {
                continue;
            }
            self.text.insert(self.caret, c);
            self.caret += c.len_utf8();
            count += 1;
            changed = true;
        }
        changed
    }

    /// Removes the selection, or the character before the caret. Returns whether anything was removed.
    pub fn backspace(&mut self) -> bool {
        if self.remove_selection() {
            return true;
        }
        let Some(prev) = self.prev_boundary() else {
            return false;
        };
        self.text.replace_range(prev..self.caret, "");
        self.caret = prev;
        true
    }

    /// Removes the selection, or the character after the caret. Returns whether anything was removed.
    pub fn delete(&mut self) -> bool {
        if self.remove_selection() {
            return true;
        }
        let Some(next) = self.next_boundary() else {
            return false;
        };
        self.text.replace_range(self.caret..next, "");
        true
    }

    /// Removes the selected text and returns it; `None` when nothing is selected.
    pub fn cut(&mut self) -> Option<String> {
        let range = self.selection()?;
        let taken = self.text[range.clone()].to_owned();
        self.remove_selection();
        Some(taken)
    }

    /// Moves the caret to byte `index` (moved back to a character boundary and clamped to the text). With `select`
    /// the selection grows from where it started; without it the selection is dropped.
    pub fn move_caret(&mut self, index: usize, select: bool) {
        let mut index = index.min(self.text.len());
        while !self.text.is_char_boundary(index) {
            index -= 1;
        }
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = index;
    }

    /// Moves the caret one character left. Without `select`, a selection collapses to its start.
    pub fn left(&mut self, select: bool) {
        if !select && let Some(range) = self.selection() {
            return self.move_caret(range.start, false);
        }
        if let Some(prev) = self.prev_boundary() {
            self.move_caret(prev, select);
        }
    }

    /// Moves the caret one character right. Without `select`, a selection collapses to its end.
    pub fn right(&mut self, select: bool) {
        if !select && let Some(range) = self.selection() {
            return self.move_caret(range.end, false);
        }
        if let Some(next) = self.next_boundary() {
            self.move_caret(next, select);
        }
    }

    /// Moves the caret to the start of its line.
    pub fn home(&mut self, select: bool) {
        let at = self.line_start(self.caret);
        self.move_caret(at, select);
    }

    /// Moves the caret to the end of its line.
    pub fn end(&mut self, select: bool) {
        let at = self.line_end(self.caret);
        self.move_caret(at, select);
    }

    /// The byte index where the line holding `index` starts.
    #[must_use]
    pub fn line_start(&self, index: usize) -> usize {
        self.text[..index].rfind('\n').map_or(0, |i| i + 1)
    }

    /// The byte index where the line holding `index` ends (before its newline).
    #[must_use]
    pub fn line_end(&self, index: usize) -> usize {
        self.text[index..]
            .find('\n')
            .map_or(self.text.len(), |i| index + i)
    }

    /// The caret as a UTF-16 offset, for DirectWrite.
    #[must_use]
    pub fn caret_utf16(&self) -> u32 {
        utf16_len(&self.text[..self.caret])
    }

    /// The byte index of the character boundary at UTF-16 offset `units`, or the text's end.
    #[must_use]
    pub fn index_of_utf16(&self, units: u32) -> usize {
        let mut seen = 0u32;
        for (index, c) in self.text.char_indices() {
            if seen >= units {
                return index;
            }
            seen += u32::try_from(c.len_utf16()).unwrap_or(2);
        }
        self.text.len()
    }

    /// Removes the selected text and collapses the caret to where it was. Returns whether there was a selection.
    fn remove_selection(&mut self) -> bool {
        let Some(range) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.caret = range.start;
        self.text.replace_range(range, "");
        self.anchor = None;
        true
    }

    fn prev_boundary(&self) -> Option<usize> {
        self.text[..self.caret]
            .char_indices()
            .last()
            .map(|(i, _)| i)
    }

    fn next_boundary(&self) -> Option<usize> {
        self.text[self.caret..]
            .chars()
            .next()
            .map(|c| self.caret + c.len_utf8())
    }
}

/// UTF-16 length of `text`, as DirectWrite counts positions.
#[must_use]
pub fn utf16_len(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_inserts_at_the_caret_and_respects_the_limit() {
        let mut b = Buffer::with_text("ac");
        b.left(false);
        assert!(b.insert("b", false, 10));
        assert_eq!(b.text(), "abc");
        assert_eq!(b.caret(), 2);
        assert!(!b.insert("xyz", false, 3), "already at the limit");
        assert_eq!(b.text(), "abc");
    }

    #[test]
    fn newlines_are_kept_only_in_multiline_buffers() {
        let mut single = Buffer::default();
        assert!(single.insert("a\nb\u{7}", false, 10));
        assert_eq!(single.text(), "ab");
        let mut multi = Buffer::default();
        multi.insert("a\nb", true, 10);
        assert_eq!(multi.text(), "a\nb");
    }

    #[test]
    fn backspace_and_delete_work_on_whole_characters() {
        let mut b = Buffer::with_text("a😀é");
        assert!(b.backspace());
        assert_eq!(b.text(), "a😀");
        b.left(false);
        assert!(b.delete());
        assert_eq!(b.text(), "a");
        assert_eq!(b.caret(), 1);
        assert!(!b.delete());
    }

    #[test]
    fn caret_moves_stop_at_the_ends() {
        let mut b = Buffer::with_text("hé");
        for _ in 0..3 {
            b.left(false);
        }
        assert_eq!(b.caret(), 0);
        for _ in 0..3 {
            b.right(false);
        }
        assert_eq!(b.caret(), b.text().len());
    }

    #[test]
    fn home_and_end_use_the_logical_line() {
        let mut b = Buffer::with_text("one\ntwo three\nfour");
        b.move_caret(10, false);
        b.home(false);
        assert_eq!(b.caret(), 4);
        b.end(false);
        assert_eq!(b.caret(), 13);
        b.move_caret(0, false);
        b.end(false);
        assert_eq!(b.caret(), 3);
    }

    #[test]
    fn shift_moves_select_and_plain_moves_collapse() {
        let mut b = Buffer::with_text("abcdef");
        b.move_caret(1, false);
        b.right(true);
        b.right(true);
        assert_eq!(b.selection(), Some(1..3));
        assert_eq!(b.selected_text(), "bc");
        b.left(false);
        assert_eq!(b.caret(), 1, "a plain left collapses to the start");
        assert_eq!(b.selection(), None);
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut b = Buffer::with_text("hello world");
        b.select_all();
        assert!(b.insert("x", false, 100));
        assert_eq!(b.text(), "x");
        assert_eq!(b.caret(), 1);
    }

    #[test]
    fn cut_returns_and_removes_the_selection() {
        let mut b = Buffer::with_text("keep cut keep");
        b.move_caret(5, false);
        b.move_caret(8, true);
        assert_eq!(b.cut().as_deref(), Some("cut"));
        assert_eq!(b.text(), "keep  keep");
        assert_eq!(b.caret(), 5);
        assert_eq!(b.cut(), None);
    }

    #[test]
    fn utf16_offsets_round_trip_across_astral_characters() {
        let b = Buffer::with_text("a😀b");
        assert_eq!(utf16_len("a😀"), 3);
        assert_eq!(b.caret_utf16(), 4);
        assert_eq!(b.index_of_utf16(1), 1);
        assert_eq!(b.index_of_utf16(3), 5);
        assert_eq!(b.index_of_utf16(99), b.text().len());
    }

    #[test]
    fn move_caret_lands_on_a_boundary() {
        let mut b = Buffer::with_text("é!");
        b.move_caret(1, false);
        assert_eq!(b.caret(), 0);
        b.move_caret(100, false);
        assert_eq!(b.caret(), b.text().len());
    }

    #[test]
    fn set_text_and_clear_put_the_caret_at_the_end() {
        let mut b = Buffer::default();
        b.set_text("hello");
        assert_eq!(b.caret(), 5);
        b.clear();
        assert!(b.is_empty());
        assert_eq!(b.caret(), 0);
    }
}
