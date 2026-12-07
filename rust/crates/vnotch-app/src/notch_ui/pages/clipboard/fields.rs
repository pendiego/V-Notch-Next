//! The Clipboard page's text fields on Slint `TextInput`s: the limits the old `Field` applied one typed character at a
//! time ([`constrain`]), and what Rust last told each field ([`Mirror`]).

/// The text after an edit from `old` to `new` with the caret at `caret` in `new`: what the edit inserted is cut the way
/// the old field cut typed characters (control characters dropped, nothing past `limit` characters). Returns the text
/// and the caret, which are `new` and `caret` when nothing had to be cut.
pub(super) fn constrain(old: &str, new: &str, caret: usize, limit: usize) -> (String, usize) {
    // The inserted run lies between the longest common prefix (up to the caret) and the longest common suffix.
    let mut prefix = 0;
    for ((i, a), b) in old.char_indices().zip(new.chars()) {
        if a != b || i + a.len_utf8() > caret {
            break;
        }
        prefix = i + a.len_utf8();
    }
    let mut suffix = 0;
    for (a, b) in old[prefix..].chars().rev().zip(new[prefix..].chars().rev()) {
        if a != b {
            break;
        }
        suffix += a.len_utf8();
    }
    let head = &old[..prefix];
    let tail = &old[old.len() - suffix..];
    let inserted = &new[prefix..new.len() - suffix];
    let room = limit.saturating_sub(head.chars().count() + tail.chars().count());
    let kept: String = inserted
        .chars()
        .filter(|c| !c.is_control())
        .take(room)
        .collect();
    if kept == inserted {
        return (new.to_owned(), caret.min(new.len()));
    }
    (format!("{head}{kept}{tail}"), head.len() + kept.len())
}

/// One field's text as Slint holds it and the caret Rust wants it to take.
#[derive(Default)]
pub(super) struct Mirror {
    /// The text the Slint field holds, as far as Rust knows.
    pub pushed: String,
    /// A caret (byte offset) Rust wants the field to take with its next push.
    pub caret: Option<usize>,
    /// Counts the pushes, so Slint moves its caret when Rust pushes one.
    pub rev: i32,
}

impl Mirror {
    /// The user edited the field: Slint holds `typed`, and Rust accepted `accepted` with the caret at `at`.
    pub(super) fn typed(&mut self, typed: &str, accepted: &str, at: usize) {
        typed.clone_into(&mut self.pushed);
        if accepted != typed {
            self.caret = Some(at);
        }
    }

    /// What to push so the field shows `model`: the text, the caret as a byte offset and the push counter; `None` when
    /// it already does.
    pub(super) fn plan(&mut self, model: &str) -> Option<(String, i32, i32)> {
        if model == self.pushed && self.caret.is_none() {
            return None;
        }
        model.clone_into(&mut self.pushed);
        let caret = self.caret.take().unwrap_or(model.len());
        self.rev = self.rev.wrapping_add(1);
        Some((
            model.to_owned(),
            i32::try_from(caret).unwrap_or(i32::MAX),
            self.rev,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_inserts_and_keeps_the_text_the_user_sees() {
        assert_eq!(constrain("ac", "abc", 2, 10), ("abc".to_owned(), 2));
    }

    #[test]
    fn typing_at_the_limit_drops_the_new_character() {
        assert_eq!(constrain("abc", "abXc", 3, 3), ("abc".to_owned(), 2));
    }

    #[test]
    fn a_pin_paste_is_cut_at_six_characters() {
        assert_eq!(constrain("12", "1234567890", 10, 6).0, "123456");
    }

    #[test]
    fn replacing_a_selection_frees_room_for_the_new_text() {
        assert_eq!(constrain("abcd", "aXd", 2, 4).0, "aXd");
    }

    #[test]
    fn control_characters_are_dropped() {
        assert_eq!(constrain("ab", "a\tb", 2, 10).0, "ab");
        assert_eq!(constrain("ab", "a\nb", 2, 10).0, "ab");
    }

    #[test]
    fn deleting_never_adds_text_back() {
        assert_eq!(constrain("abc", "ac", 1, 1).0, "ac");
    }

    #[test]
    fn the_search_has_no_limit() {
        let long = "x".repeat(5000);
        assert_eq!(constrain("", &long, long.len(), usize::MAX).0, long);
    }

    #[test]
    fn multibyte_text_is_cut_on_character_boundaries() {
        assert_eq!(constrain("é", "éaé", 3, 2), ("éa".to_owned(), 3));
    }

    #[test]
    fn a_cut_field_asks_for_the_text_and_caret_back() {
        let mut m = Mirror::default();
        m.typed("ab", "a", 1);
        assert_eq!(m.plan("a"), Some(("a".to_owned(), 1, 1)));
        assert_eq!(m.plan("a"), None);
        m.typed("ab", "ab", 2);
        assert_eq!(m.plan("ab"), None, "an accepted edit is not pushed back");
    }

    #[test]
    fn a_model_change_is_pushed_with_the_caret_at_the_end() {
        let mut m = Mirror::default();
        m.typed("abc", "abc", 3);
        assert_eq!(m.plan(""), Some((String::new(), 0, 1)));
        assert_eq!(m.plan("héllo"), Some(("héllo".to_owned(), 6, 2)));
    }
}
