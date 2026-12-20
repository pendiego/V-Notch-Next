//! Word-by-word highlight of a synced lyric line (`KaraokeLyricsPresenter`). The page wraps the line itself with
//! the measured advances; each row is one `Text` whose gradient brush carries the sung part, the active word's soft
//! 28 % head and the pending ink.

use vnotch_core::foundation::math::{KARAOKE_SOFT_HEAD, karaoke_soft_alpha};

use super::measure::Measure;

const SIZE: f32 = 12.0;
/// Rows the column holds (114 DIP of 18.5 DIP lines); a longer line stays plain text.
const MAX_ROWS: usize = 6;

/// One word on a row: its x range and when it is sung, in 100-ns ticks.
struct Span {
    x0: f64,
    x1: f64,
    start: i64,
    end: i64,
}

/// One wrapped row of the line.
pub(super) struct Row {
    pub text: String,
    spans: Vec<Span>,
}

/// Wraps `text` into rows at most `max_w` DIPs wide and maps `words` (`start`, `end`, byte range) onto them.
/// Empty when no word is usable, the line needs more than [`MAX_ROWS`] or a row cannot be made narrow enough.
pub(super) fn layout(
    text: &str,
    words: &[(i64, i64, usize, usize)],
    measure: &Measure,
    max_w: f64,
) -> Vec<Row> {
    let mut at = 0;
    let valid = words.iter().all(|&(s, e, a, b)| {
        let ok = s >= 0 && e >= s && a >= at && b >= a && b <= text.len()
            && text.is_char_boundary(a)
            && text.is_char_boundary(b);
        at = b;
        ok
    });
    if words.is_empty() || !valid {
        return Vec::new();
    }
    let size = SIZE * crate::theme::look().text_scale;
    // Greedy wrap at spaces and at word-span starts (so text without spaces, like CJK, still breaks):
    // `bounds` holds the byte range of each row.
    let mut cuts: Vec<usize> = text
        .char_indices()
        .filter(|&(_, c)| c == ' ')
        .map(|(i, _)| i + 1)
        .chain(words.iter().map(|w| w.2).filter(|&i| span_break_ok(text, i)))
        .filter(|&i| i > 0 && i < text.len())
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    cuts.push(text.len());
    let mut bounds: Vec<(usize, usize)> = Vec::new();
    let (mut row_start, mut row_end) = (0, 0);
    let mut token_start = 0;
    for token_end in cuts {
        let token = &text[token_start..token_end];
        let visible_end = token_start + token.trim_end().len();
        if row_end > row_start
            && measure.width(&text[row_start..visible_end], size, true) > max_w
        {
            bounds.push((row_start, row_end));
            row_start = token_start;
        }
        row_end = visible_end;
        token_start = token_end;
    }
    bounds.push((row_start, row_end));
    // A row still wider than the column (one unbreakable word) would overflow and lose its start: plain text.
    if bounds.iter().any(|&(a, b)| measure.width(&text[a..b], size, true) > max_w) {
        return Vec::new();
    }
    if bounds.len() > MAX_ROWS {
        return Vec::new();
    }
    bounds
        .into_iter()
        .map(|(a, b)| {
            let spans = words
                .iter()
                .filter_map(|&(start, end, wa, wb)| {
                    let (wa, wb) = (wa.max(a), wb.min(b));
                    (wb > wa).then(|| Span {
                        x0: measure.width(&text[a..wa], size, true),
                        x1: measure.width(&text[a..wb], size, true),
                        start,
                        end,
                    })
                })
                .collect();
            Row {
                text: text[a..b].to_owned(),
                spans,
            }
        })
        .collect()
}

/// Whether a break at byte `i` may follow a word-span start: not inside a Latin word (syllable-timed spans such as
/// `beau|tiful` must stay on one row), but anywhere beside a space, punctuation or wide (CJK) character.
fn span_break_ok(text: &str, i: usize) -> bool {
    let wide = |c: char| u32::from(c) >= 0x2E80;
    let joined = |c: char| c.is_alphanumeric() && !wide(c);
    match (text[..i].chars().next_back(), text[i..].chars().next()) {
        (Some(a), Some(b)) => !(joined(a) && joined(b)),
        _ => true,
    }
}

/// Alpha of pending ink (`KaraokeLyricsPresenter`: 100 of 255).
const PENDING: f64 = 100.0 / 255.0;

/// The gradient of one row, as the stops Slint draws: x positions in DIPs and the ink alpha at each. Opaque before
/// `x[0]`, pending after `x[3]`; between them the active word's soft head (`karaoke_soft_alpha`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Head {
    pub x: [f32; 4],
    pub a: [f32; 4],
}

impl Head {
    /// A row nobody sang yet.
    const PENDING: Self = Self { x: [0.0; 4], a: [PENDING as f32; 4] };

    /// A row sung through (its stops sit beyond the text, which Slint clamps to its end).
    const SUNG: Self = Self { x: [f32::MAX; 4], a: [1.0; 4] };

    /// The head of the word `[x0, x1]` that is `progress` sung.
    fn word(x0: f64, x1: f64, progress: f64) -> Self {
        let head = (1.0 + KARAOKE_SOFT_HEAD) * progress - KARAOKE_SOFT_HEAD;
        let tail = (1.0 + KARAOKE_SOFT_HEAD) * progress;
        let at = [0.0, head.clamp(0.0, 1.0), tail.clamp(0.0, 1.0), 1.0];
        Self {
            x: at.map(|f| (x0 + (x1 - x0) * f) as f32),
            a: at.map(|f| karaoke_soft_alpha(progress, f, PENDING) as f32),
        }
    }
}

/// The highlight of every row at `position` ticks: words before it are sung, the active one has its soft head at
/// the core's linear progress, later ones are dim.
pub(super) fn heads(rows: &[Row], position: i64) -> Vec<Head> {
    let mut reached = true;
    rows.iter()
        .map(|row| {
            if !reached {
                return Head::PENDING;
            }
            for span in &row.spans {
                if position >= span.end {
                    continue;
                }
                reached = false;
                let p = if position > span.start {
                    (position - span.start) as f64 / (span.end - span.start) as f64
                } else {
                    0.0
                };
                return Head::word(span.x0, span.x1, p);
            }
            Head::SUNG
        })
        .collect()
}

/// Tick at which the last word of the line ends.
pub(super) fn ends_at(rows: &[Row]) -> i64 {
    rows.iter()
        .flat_map(|r| r.spans.iter().map(|s| s.end))
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn per_char_words(text: &str) -> Vec<(i64, i64, usize, usize)> {
        text.char_indices()
            .enumerate()
            .map(|(n, (i, c))| (n as i64 * 1_000_000, n as i64 * 1_000_000 + 900_000, i, i + c.len_utf8()))
            .collect()
    }

    #[test]
    fn a_line_without_spaces_wraps_at_word_boundaries() {
        let text = "夜空を見上げて星の数を数えているあなたのことを思い出す";
        let measure = Measure::new();
        let rows = layout(text, &per_char_words(text), &measure, 130.85);
        assert!(rows.len() >= 2, "one row would overflow");
        assert_eq!(rows.iter().map(|r| r.text.as_str()).collect::<String>(), text);
        assert!(rows.iter().all(|r| measure.width(&r.text, SIZE, true) <= 130.85));
    }

    #[test]
    fn syllable_spans_never_split_a_latin_word() {
        let text = "I feel beautiful tonight under the stars";
        let syllables = ["I ", "feel ", "beau", "ti", "ful ", "tonight ", "under ", "the ", "stars"];
        let mut at = 0;
        let words: Vec<_> = syllables
            .iter()
            .enumerate()
            .map(|(n, s)| {
                let w = (n as i64 * 1_000_000, n as i64 * 1_000_000 + 900_000, at, at + s.len());
                at += s.len();
                w
            })
            .collect();
        let rows = layout(text, &words, &Measure::new(), 100.0);
        assert!(rows.len() >= 2);
        assert_eq!(rows.iter().map(|r| r.text.as_str()).collect::<String>().replace(' ', ""), text.replace(' ', ""));
        for r in &rows {
            assert!(!r.text.starts_with("ti") && !r.text.starts_with("ful"), "split mid-word: {}", r.text);
            assert!(!r.text.ends_with("beau") && !r.text.ends_with("ti"), "split mid-word: {}", r.text);
        }
    }

    #[test]
    fn span_breaks_are_refused_only_inside_latin_words() {
        assert!(!span_break_ok("beautiful", 4));
        assert!(span_break_ok("a b", 2));
        assert!(span_break_ok("夜空を", 3));
        assert!(span_break_ok("abc夜空", 3));
    }

    #[test]
    fn one_unbreakable_word_wider_than_the_column_stays_plain_text() {
        let text = "a".repeat(80);
        let words = [(0, 1_000_000, 0, text.len())];
        assert!(layout(&text, &words, &Measure::new(), 130.85).is_empty());
    }
}
