//! A one-line text field driven by the notch's keyboard events: the search box, the label name, the
//! Private PIN and the reset confirmation. Cleared text is wiped so a PIN does not linger in memory.

/// Editable text with a character limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    text: String,
    max_chars: usize,
}

impl Field {
    /// An empty field that holds at most `max_chars` characters.
    pub const fn new(max_chars: usize) -> Self {
        Self {
            text: String::new(),
            max_chars,
        }
    }

    /// The current text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the field is empty.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Characters typed so far.
    pub fn chars(&self) -> usize {
        self.text.chars().count()
    }

    /// Replaces the text with `text` cut to the field's rules: control characters dropped, at most `max_chars`
    /// characters. Returns whether the text changed. The old bytes are overwritten.
    pub fn set_text(&mut self, text: &str) -> bool {
        let next: String = text
            .chars()
            .filter(|c| !c.is_control())
            .take(self.max_chars)
            .collect();
        if next == self.text {
            return false;
        }
        drop(self.take_bytes());
        self.text = next;
        true
    }

    /// Appends a printable character within the limit; returns whether the text changed.
    pub fn push(&mut self, c: char) -> bool {
        if c.is_control() || self.chars() >= self.max_chars {
            return false;
        }
        self.text.push(c);
        true
    }

    /// Removes the last character; returns whether the text changed.
    pub fn pop(&mut self) -> bool {
        self.text.pop().is_some()
    }

    /// Empties the field, overwriting the old bytes.
    pub fn clear(&mut self) {
        drop(self.take_bytes());
    }

    /// Takes the text as bytes, leaving the field empty; the caller wipes them after use.
    pub fn take_bytes(&mut self) -> Vec<u8> {
        let mut bytes = std::mem::take(&mut self.text).into_bytes();
        let taken = bytes.clone();
        bytes.fill(0);
        taken
    }
}

impl Drop for Field {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.text).into_bytes();
        bytes.fill(0);
    }
}

#[cfg(test)]
mod tests {
    use super::Field;

    #[test]
    fn push_respects_the_limit_and_rejects_control_characters() {
        let mut f = Field::new(3);
        assert!(f.push('a'));
        assert!(!f.push('\u{7}'));
        assert!(f.push('😀'));
        assert!(f.push('b'));
        assert!(!f.push('c'));
        assert_eq!(f.text(), "a😀b");
        assert_eq!(f.chars(), 3);
        assert!(f.pop());
        assert!(f.pop());
        assert_eq!(f.text(), "a");
    }

    #[test]
    fn take_bytes_empties_the_field() {
        let mut f = Field::new(6);
        for c in "123456".chars() {
            f.push(c);
        }
        let mut digits = f.take_bytes();
        assert_eq!(digits, b"123456");
        assert!(f.is_empty());
        digits.fill(0);
        f.push('9');
        f.clear();
        assert!(f.is_empty());
        assert!(!f.pop());
    }
}
