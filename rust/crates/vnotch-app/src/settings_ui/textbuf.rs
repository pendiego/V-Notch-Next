//! Single-line text editing state: the text, a caret and a selection anchor, counted in characters.

/// An editable single-line string with a caret and an optional selection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextBuf {
    text: String,
    caret: usize,
    anchor: usize,
}

impl TextBuf {
    /// A buffer holding `text` with the caret at its end and nothing selected.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let end = text.chars().count();
        Self {
            text: text.to_owned(),
            caret: end,
            anchor: end,
        }
    }

    /// The current text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Caret position in characters, `0..=len`.
    #[must_use]
    pub const fn caret(&self) -> usize {
        self.caret
    }

    /// Selected character range `start..end` (empty when nothing is selected).
    #[must_use]
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    /// Length in characters.
    #[must_use]
    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// Whether the buffer holds no characters.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The selected text.
    #[must_use]
    pub fn selected_text(&self) -> String {
        let (start, end) = self.selection();
        self.text.chars().skip(start).take(end - start).collect()
    }

    /// Replaces the selection (or inserts at the caret) with `s`; control characters are dropped.
    pub fn insert_str(&mut self, s: &str) {
        self.delete_selection();
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        let at = self.byte_index(self.caret);
        self.text.insert_str(at, &clean);
        self.caret += clean.chars().count();
        self.anchor = self.caret;
    }

    /// Deletes the selection, or the character before the caret.
    pub fn backspace(&mut self) {
        if self.delete_selection() || self.caret == 0 {
            return;
        }
        self.remove_range(self.caret - 1, self.caret);
        self.caret -= 1;
        self.anchor = self.caret;
    }

    /// Deletes the selection, or the character after the caret.
    pub fn delete(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.caret < self.len() {
            self.remove_range(self.caret, self.caret + 1);
        }
    }

    /// Removes the selected text; returns whether anything was selected.
    pub fn delete_selection(&mut self) -> bool {
        let (start, end) = self.selection();
        if start == end {
            return false;
        }
        self.remove_range(start, end);
        self.caret = start;
        self.anchor = start;
        true
    }

    /// Moves the caret to character `to`; extends the selection when `select`.
    pub fn move_to(&mut self, to: usize, select: bool) {
        self.caret = to.min(self.len());
        if !select {
            self.anchor = self.caret;
        }
    }

    /// Moves one character left (or to the selection start).
    pub fn left(&mut self, select: bool) {
        let (start, end) = self.selection();
        if !select && start != end {
            self.move_to(start, false);
        } else {
            self.move_to(self.caret.saturating_sub(1), select);
        }
    }

    /// Moves one character right (or to the selection end).
    pub fn right(&mut self, select: bool) {
        let (start, end) = self.selection();
        if !select && start != end {
            self.move_to(end, false);
        } else {
            self.move_to(self.caret + 1, select);
        }
    }

    /// Moves to the start of the previous word.
    pub fn word_left(&mut self, select: bool) {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.caret;
        while i > 0 && chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        self.move_to(i, select);
    }

    /// Moves past the end of the next word.
    pub fn word_right(&mut self, select: bool) {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.caret;
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        self.move_to(i, select);
    }

    /// Moves the caret to the start.
    pub fn home(&mut self, select: bool) {
        self.move_to(0, select);
    }

    /// Moves the caret to the end.
    pub fn end(&mut self, select: bool) {
        self.move_to(self.len(), select);
    }

    /// Selects everything.
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.len();
    }

    fn remove_range(&mut self, from: usize, to: usize) {
        let start = self.byte_index(from);
        let end = self.byte_index(to);
        self.text.replace_range(start..end, "");
    }

    fn byte_index(&self, char_index: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_index)
            .map_or(self.text.len(), |(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::TextBuf;

    #[test]
    fn typing_inserts_at_caret() {
        let mut b = TextBuf::new("ac");
        b.left(false);
        b.insert_str("b");
        assert_eq!(b.text(), "abc");
        assert_eq!(b.caret(), 2);
    }

    #[test]
    fn backspace_and_delete_respect_multibyte_characters() {
        let mut b = TextBuf::new("São Paulo");
        b.home(false);
        b.right(false);
        b.right(false);
        b.backspace();
        assert_eq!(b.text(), "So Paulo");
        b.delete();
        assert_eq!(b.text(), "S Paulo");
        assert_eq!(b.caret(), 1);
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut b = TextBuf::new("hello world");
        b.home(false);
        b.word_right(true);
        assert_eq!(b.selected_text(), "hello ");
        b.insert_str("big ");
        assert_eq!(b.text(), "big world");
        b.select_all();
        b.backspace();
        assert!(b.is_empty());
    }

    #[test]
    fn arrows_collapse_a_selection_to_its_edge() {
        let mut b = TextBuf::new("abcd");
        b.move_to(1, false);
        b.move_to(3, true);
        b.left(false);
        assert_eq!((b.caret(), b.selection()), (1, (1, 1)));
        b.word_left(false);
        assert_eq!(b.caret(), 0);
    }

    #[test]
    fn control_characters_are_dropped_on_insert() {
        let mut b = TextBuf::new("");
        b.insert_str("a\u{7}b\r\n");
        assert_eq!(b.text(), "ab");
        assert_eq!(b.len(), 2);
    }
}
