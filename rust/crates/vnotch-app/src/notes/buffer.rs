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

    /// The selected byte range, when something is selected.
    #[must_use]
    pub fn selection(&self) -> Option<Range<usize>> {
        let anchor = self.anchor?;
        (anchor != self.caret).then(|| anchor.min(self.caret)..anchor.max(self.caret))
    }

    /// Replaces the text; the caret goes to its end and nothing is selected.
    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
        self.caret = self.text.len();
        self.anchor = None;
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
}
