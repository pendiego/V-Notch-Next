//! Word-by-word highlight of a synced lyric line (`KaraokeLyricsPresenter`). Slint paints one brush per `Text`, so the
//! page wraps the line itself with the measured advances, and each row is drawn twice: dim, and bright inside a clip
//! as wide as the part sung so far. WPF's soft 28 % head on each word is a hard edge here.

use super::measure::Measure;

const SIZE: f32 = 12.5;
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
    width: f64,
    spans: Vec<Span>,
}

/// Wraps `text` into rows at most `max_w` DIPs wide and maps `words` (`start`, `end`, byte range) onto them.
/// Empty when no word is usable or the line needs more than [`MAX_ROWS`].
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
    // Greedy wrap at spaces: `bounds` holds the byte range of each row.
    let mut bounds: Vec<(usize, usize)> = Vec::new();
    let (mut row_start, mut row_end) = (0, 0);
    let mut token_start = 0;
    for token in text.split_inclusive(' ') {
        let token_end = token_start + token.len();
        let visible_end = token_start + token.trim_end().len();
        if row_end > row_start
            && measure.width(&text[row_start..visible_end], SIZE, true) > max_w
        {
            bounds.push((row_start, row_end));
            row_start = token_start;
        }
        row_end = visible_end;
        token_start = token_end;
    }
    bounds.push((row_start, row_end));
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
                        x0: measure.width(&text[a..wa], SIZE, true),
                        x1: measure.width(&text[a..wb], SIZE, true),
                        start,
                        end,
                    })
                })
                .collect();
            Row {
                text: text[a..b].to_owned(),
                width: measure.width(&text[a..b], SIZE, true),
                spans,
            }
        })
        .collect()
}

/// Sung width of every row at `position` ticks: words before it are full, the active one is partly revealed (linear, as
/// the core's `karaoke_progress`), later ones are dim.
pub(super) fn sung(rows: &[Row], position: i64) -> Vec<f32> {
    let mut reached = true;
    rows.iter()
        .map(|row| {
            if !reached {
                return 0.0;
            }
            let mut x = 0.0;
            for span in &row.spans {
                if position >= span.end {
                    x = span.x1;
                } else {
                    if position > span.start {
                        let p = (position - span.start) as f64 / (span.end - span.start) as f64;
                        x = span.x0 + (span.x1 - span.x0) * p;
                    }
                    reached = false;
                    return x as f32;
                }
            }
            row.width as f32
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
