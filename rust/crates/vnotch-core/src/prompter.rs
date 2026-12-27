//! The teleprompter's text model: the script wrapped into lines, where the reader is, and where the words heard so far
//! put them.

use std::collections::HashMap;

/// Longest script kept, in characters.
pub const MAX_CHARS: usize = 20_000;
/// How many of the newest heard words are matched, and the fewest that must agree.
const HEARD: usize = 6;
const MIN_HITS: usize = 3;
/// How far behind and ahead of the reader a match may end, in words.
const BEHIND: usize = 2;
const AHEAD: usize = 60;

/// One wrapped line; a blank line of the script has no words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    /// Index of the line's first word among all words of the script.
    pub first_word: usize,
    pub words: usize,
}

/// Wraps `text` by words into lines no wider than `width`, keeping blank lines; a word wider than `width` takes a
/// line of its own. Each distinct word is measured once.
pub fn wrap(text: &str, width: f64, measure: impl Fn(&str) -> f64) -> Vec<Line> {
    let space = measure(" ");
    let mut widths: HashMap<&str, f64> = HashMap::new();
    let mut lines = Vec::new();
    let mut next_word = 0;
    for paragraph in text.lines() {
        let mut line = Line {
            text: String::new(),
            first_word: next_word,
            words: 0,
        };
        let mut used = 0.0;
        for word in paragraph.split_whitespace() {
            let w = *widths.entry(word).or_insert_with(|| measure(word));
            if line.words > 0 && used + space + w > width {
                lines.push(std::mem::replace(
                    &mut line,
                    Line {
                        text: String::new(),
                        first_word: next_word,
                        words: 0,
                    },
                ));
            }
            if line.words > 0 {
                line.text.push(' ');
                used += space;
            } else {
                used = 0.0;
            }
            line.text.push_str(word);
            used += w;
            line.words += 1;
            next_word += 1;
        }
        lines.push(line);
    }
    lines
}

/// `word` in lower case with only its letters and digits.
#[must_use]
pub fn normal(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The word of `script` (normalized words) to read next, given the text `heard` so far; `at` is the current one. Never
/// moves backwards, and stays at `at` when the newest words do not match near it.
#[must_use]
pub fn follow(script: &[String], at: usize, heard: &str) -> usize {
    let mut said: Vec<String> = heard
        .split_whitespace()
        .rev()
        .map(normal)
        .filter(|w| !w.is_empty())
        .take(HEARD)
        .collect();
    said.reverse();
    if said.len() < MIN_HITS || script.is_empty() {
        return at;
    }
    let last = at.saturating_add(AHEAD).min(script.len() - 1);
    // (hits, distance from `at`, next word)
    let mut best: Option<(usize, usize, usize)> = None;
    for end in at.saturating_sub(BEHIND)..=last {
        // The reader is just past a word they said: a match hanging on a skipped word would run ahead of them.
        if !said.contains(&script[end]) {
            continue;
        }
        let hits = aligned(&script[..=end], &said);
        let next = end + 1;
        let distance = next.abs_diff(at);
        if hits >= MIN_HITS && best.is_none_or(|(h, d, _)| hits > h || (hits == h && distance < d))
        {
            best = Some((hits, distance, next));
        }
    }
    best.map_or(at, |(_, _, next)| at.max(next))
}

/// Words that agree when `said` is laid over the end of `script` back to front, allowing one word of either to be
/// skipped at each mismatch.
fn aligned(script: &[String], said: &[String]) -> usize {
    let (mut i, mut j, mut hits) = (said.len(), script.len(), 0);
    while i > 0 && j > 0 {
        if said[i - 1] == script[j - 1] {
            hits += 1;
        } else if i > 1 && said[i - 2] == script[j - 1] {
            i -= 1;
            continue;
        } else if j > 1 && said[i - 1] == script[j - 2] {
            j -= 1;
            continue;
        }
        i -= 1;
        j -= 1;
    }
    hits
}

/// The scroll position, in lines, of word position `pos`: it runs on to the next line with words, so a blank line
/// does not make it jump.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "line and word counts are small")]
pub fn offset(lines: &[Line], pos: f64) -> f64 {
    let mut current: Option<(usize, &Line)> = None;
    for (index, line) in lines.iter().enumerate().filter(|(_, l)| l.words > 0) {
        if line.first_word as f64 > pos {
            let Some((from, l)) = current else { break };
            let within = ((pos - l.first_word as f64) / l.words as f64).clamp(0.0, 1.0);
            return from as f64 + within * (index - from) as f64;
        }
        current = Some((index, line));
    }
    current.map_or(0.0, |(index, _)| index as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(text: &str) -> Vec<String> {
        text.split_whitespace().map(normal).collect()
    }

    const TEXT: &str =
        "the quick brown fox jumps over the lazy dog and then runs back home before dark";

    #[test]
    fn follow_advances_on_an_exact_reading() {
        let s = script(TEXT);
        assert_eq!(follow(&s, 0, "The quick, brown fox"), 4);
        assert_eq!(follow(&s, 4, "the quick brown fox jumps over the"), 7);
    }

    #[test]
    fn follow_survives_a_wrong_or_skipped_word() {
        let s = script(TEXT);
        assert_eq!(follow(&s, 0, "the quick brawn fox jumps"), 5);
        assert_eq!(follow(&s, 0, "the quick fox jumps over"), 6);
        assert_eq!(follow(&s, 0, "the quick brown um fox jumps"), 5);
    }

    #[test]
    fn follow_ignores_speech_outside_the_script_and_short_bits() {
        let s = script(TEXT);
        assert_eq!(follow(&s, 3, "please close that window for me"), 3);
        assert_eq!(follow(&s, 3, "fox jumps"), 3);
    }

    #[test]
    fn follow_takes_the_nearest_repeat_and_never_goes_back() {
        let s = script("one two three red one two three blue one two three green");
        assert_eq!(follow(&s, 0, "one two three"), 3);
        assert_eq!(follow(&s, 5, "one two three"), 7);
        assert_eq!(follow(&s, 9, "one two three"), 11);
        assert_eq!(follow(&s, 12, "one two three"), 12);
        // The repeat closest to the reader is behind them: stay, do not jump to the next one.
        assert_eq!(follow(&s, 4, "one two three"), 4);
    }

    #[allow(clippy::cast_precision_loss, reason = "test widths")]
    fn chars(word: &str) -> f64 {
        word.chars().count() as f64
    }

    #[test]
    fn wrap_keeps_blank_lines_and_gives_a_giant_word_its_own_line() {
        let lines = wrap("aa bb cc\n\nabcdefghijkl dd", 5.0, chars);
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["aa bb", "cc", "", "abcdefghijkl", "dd"]);
        assert_eq!(lines[2].words, 0);
        assert_eq!(lines[3].first_word, 3);
        assert!(wrap("", 5.0, chars).is_empty());
    }

    #[test]
    fn offset_only_grows_and_glides_over_blank_lines() {
        let lines = wrap("aa bb\n\ncc dd", 5.0, chars);
        assert!((offset(&lines, 1.0) - 1.0).abs() < 1e-9);
        assert!((offset(&lines, 2.0) - 2.0).abs() < 1e-9);
        let mut last = 0.0;
        for step in 0..=40 {
            let now = offset(&lines, f64::from(step) / 10.0);
            assert!(now >= last && now - last < 0.2);
            last = now;
        }
        assert!(offset(&[], 3.0).abs() < 1e-9);
    }
}
