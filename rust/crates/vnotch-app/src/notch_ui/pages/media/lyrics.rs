//! The lyrics column of the Media page (`MainWindow.Lyrics.cs`: `ShowLyricsWidget`, `AnimateLyricLine`,
//! `ShowLyricsPlaceholder`, `ShowLyricsSearchState`). While a Spotify lookup runs or lyrics were found, the column
//! replaces the widget slot: the line sung now cross-fades through two layers, the searching notice and the
//! title/artist placeholder (instrumental gaps) fade in their place.

use crate::easing::{Anim, Ease, Motion};
use super::karaoke::{self, Head, Row};
use super::measure::Measure;
use crate::media_lyrics::{LyricsState, line_index_at, line_text, line_words};

const REVEAL_MS: f64 = 420.0;
const SLOT_OUT_MS: f64 = 250.0;
const SLOT_IN_MS: f64 = 300.0;
const HIDE_MS: f64 = 220.0;
const REVEAL_LIFT: f64 = 10.0;
const REVEAL_SCALE: f64 = 0.96;
/// Width the lyric lines wrap at: the column's 133.85 DIP content box less the text's 3 DIP inset.
const LINE_WIDTH: f64 = 130.85;

/// One text layer with its own fade and vertical slide.
struct Panel {
    text: String,
    opacity: Motion,
    y: Motion,
    /// Wrapped rows when the line has word timings.
    rows: Vec<Row>,
    /// Position the highlight stops at once the layer leaves.
    frozen: Option<i64>,
}

impl Panel {
    fn new() -> Self {
        Self {
            text: String::new(),
            opacity: Motion::at(0.0),
            y: Motion::at(0.0),
            rows: Vec::new(),
            frozen: None,
        }
    }

    /// Fades out while sliding to `dy`; a layer with nothing visible just clears.
    fn leave(&mut self, now: f64, dy: f64, (ms, ease): (f64, Ease)) {
        if self.opacity.value(now) <= 0.01 {
            self.opacity.set(0.0);
            self.y.set(0.0);
            return;
        }
        self.opacity.to(now, 0.0, Anim::new(0.0, 0.0, ms, ease));
        self.y.to(now, dy, Anim::new(0.0, 0.0, ms, ease));
    }

    /// Fades in from `start_y` after `delay` ms.
    fn enter(&mut self, now: f64, start_y: f64, delay: f64, (ms, ease): (f64, Ease)) {
        self.opacity
            .run(now, (0.0, 1.0), Anim::new(0.0, 1.0, ms, ease).delayed(delay));
        self.y
            .run(now, (start_y, 0.0), Anim::new(0.0, 1.0, ms, ease).delayed(delay));
    }

    fn busy(&self, now: f64) -> bool {
        !self.opacity.done(now) || !self.y.done(now)
    }

    fn view(&self, now: f64) -> (String, f32, f32) {
        (
            self.text.clone(),
            self.opacity.value(now) as f32,
            self.y.value(now) as f32,
        )
    }
}

#[derive(Clone, PartialEq)]
enum Mode {
    Off,
    Search,
    Line(usize, String),
    Gap(String, String),
}

/// What the column shows, as the Slint page takes it.
pub(super) struct View {
    pub on: bool,
    pub alpha: f32,
    pub dy: f32,
    pub scale: f32,
    pub slot_alpha: f32,
    /// `(text, opacity, y)` of the two line layers, the searching notice, the placeholder title and artist.
    pub layers: [(String, f32, f32); 5],
    /// Rows `(text, highlight)` of each line layer that has word timings; empty for a plain line.
    pub rows: [Vec<(String, Head)>; 2],
}

pub(super) struct Lyrics {
    active: bool,
    widget: Motion,
    lift: Motion,
    scale: Motion,
    slot: Motion,
    lines: [Panel; 2],
    /// Index of the layer showing (or entering with) the current line.
    front: usize,
    search: Panel,
    gap: Panel,
    artist: String,
    mode: Mode,
}

impl Lyrics {
    pub(super) fn new() -> Self {
        Self {
            active: false,
            widget: Motion::at(0.0),
            lift: Motion::at(0.0),
            scale: Motion::at(1.0),
            slot: Motion::at(1.0),
            lines: [Panel::new(), Panel::new()],
            front: 0,
            search: Panel::new(),
            gap: Panel::new(),
            artist: String::new(),
            mode: Mode::Off,
        }
    }

    /// Whether the column (or its blurred backdrop) is on screen.
    pub(super) fn active(&self) -> bool {
        self.active
    }

    /// Follows the lyrics state and the playback position; returns whether anything still moves.
    pub(super) fn update(
        &mut self,
        lyrics: &LyricsState,
        position_ticks: i64,
        (title, artist): (&str, &str),
        reduce_motion: bool,
        playing: bool,
        measure: &Measure,
        now: f64,
    ) -> bool {
        let want = lyrics.lines.is_some() || lyrics.searching;
        if want != self.active {
            self.set_active(want, reduce_motion, now);
        }
        if want {
            let parsed = lyrics.lines.as_deref();
            let index = parsed.and_then(|p| line_index_at(p, position_ticks));
            let next = match (parsed, index) {
                (Some(p), Some(i)) => line_text(p, i).map_or_else(
                    || Mode::Gap(title.to_owned(), artist.to_owned()),
                    |line| Mode::Line(i, line.to_owned()),
                ),
                (Some(_), None) => Mode::Gap(title.to_owned(), artist.to_owned()),
                (None, _) => Mode::Search,
            };
            if next != self.mode {
                let words = match (&next, parsed) {
                    (Mode::Line(i, _), Some(p)) => line_words(p, *i),
                    _ => Vec::new(),
                };
                self.change(next, &words, position_ticks, measure, now);
            }
        }
        if reduce_motion {
            self.settle();
        }
        // Reduced motion shows the line without the word sweep, so it needs no frames of its own.
        self.busy(now) || (playing && !reduce_motion && self.karaoke_live(position_ticks))
    }

    /// Whether the line showing still has words to sing.
    fn karaoke_live(&self, position: i64) -> bool {
        let front = &self.lines[self.front];
        !front.rows.is_empty() && position < karaoke::ends_at(&front.rows)
    }

    fn set_active(&mut self, on: bool, reduce_motion: bool, now: f64) {
        self.active = on;
        if on {
            let reveal = Anim::new(0.0, 1.0, REVEAL_MS, Ease::ExpOut(6.0));
            self.widget.to(now, 1.0, reveal);
            self.lift.run(now, (REVEAL_LIFT, 0.0), reveal);
            self.scale.run(now, (REVEAL_SCALE, 1.0), reveal);
            self.slot
                .to(now, 0.0, Anim::new(0.0, 0.0, SLOT_OUT_MS, Ease::PowerIn(4.0)));
        } else {
            self.widget
                .to(now, 0.0, Anim::new(0.0, 0.0, HIDE_MS, Ease::CubicIn));
            self.slot
                .to(now, 1.0, Anim::new(0.0, 0.0, SLOT_IN_MS, Ease::ExpOut(5.0)));
            self.mode = Mode::Off;
            for p in &mut self.lines {
                p.leave(now, -10.0, (HIDE_MS, Ease::CubicIn));
            }
            self.search.leave(now, 0.0, (HIDE_MS, Ease::CubicIn));
            self.gap.leave(now, 0.0, (HIDE_MS, Ease::CubicIn));
        }
        if reduce_motion {
            self.settle();
        }
    }

    /// Jumps every motion to its end (reduced motion).
    fn settle(&mut self) {
        for m in [&mut self.widget, &mut self.slot, &mut self.lift, &mut self.scale] {
            m.set(m.target());
        }
        for p in self.lines.iter_mut().chain([&mut self.search, &mut self.gap]) {
            p.opacity.set(p.opacity.target());
            p.y.set(p.y.target());
        }
    }

    fn change(
        &mut self,
        next: Mode,
        words: &[(i64, i64, usize, usize)],
        position: i64,
        measure: &Measure,
        now: f64,
    ) {
        let from_search = self.mode == Mode::Search;
        let from_gap = matches!(self.mode, Mode::Gap(..));
        let out = (HIDE_MS, Ease::CubicIn);
        let lines_visible = self.lines.iter().any(|p| p.opacity.value(now) > 0.05);
        match &next {
            Mode::Search => {
                for p in &mut self.lines {
                    p.opacity.set(0.0);
                    p.text.clear();
                    p.rows.clear();
                }
                self.gap.leave(now, 0.0, out);
                self.search.text = crate::i18n::tr("lyrics.searching");
                self.search
                    .enter(now, 8.0, 0.0, (240.0, Ease::CubicOut));
            }
            Mode::Gap(title, artist) => {
                for p in &mut self.lines {
                    p.leave(now, -10.0, out);
                    p.frozen = Some(position);
                }
                self.search.leave(now, 0.0, out);
                self.gap.text.clone_from(title);
                self.artist.clone_from(artist);
                let (start, delay) = if from_search {
                    (10.0, 70.0)
                } else if lines_visible {
                    (8.0, 60.0)
                } else {
                    (6.0, 0.0)
                };
                self.gap.enter(now, start, delay, (320.0, Ease::ExpOut(5.0)));
            }
            Mode::Line(_, text) => {
                // Word timings shorten the slide and start the line at y 6 (`AnimateLyricLine`).
                let timed = !words.is_empty();
                let (start, delay) = if from_gap {
                    (10.0, 110.0)
                } else if from_search {
                    (10.0, 75.0)
                } else if timed {
                    (14.0, 0.0)
                } else {
                    (14.0, 25.0)
                };
                let start = if timed { 6.0 } else { start };
                let (out_ms, in_ms, out_y) = if timed {
                    (180.0, 220.0, -6.0)
                } else {
                    (300.0, 450.0, -14.0)
                };
                self.search.leave(now, 0.0, out);
                self.gap.leave(now, 0.0, out);
                let (outgoing, incoming) = (self.front, 1 - self.front);
                self.lines[outgoing].leave(now, out_y, (out_ms, Ease::CubicIn));
                self.lines[outgoing].frozen = Some(position);
                self.lines[incoming].text.clone_from(text);
                self.lines[incoming].rows = karaoke::layout(text, words, measure, LINE_WIDTH);
                self.lines[incoming].frozen = None;
                self.lines[incoming].enter(now, start, delay, (in_ms, Ease::ExpOut(5.0)));
                self.front = incoming;
            }
            Mode::Off => {}
        }
        self.mode = next;
    }

    fn busy(&self, now: f64) -> bool {
        !(self.widget.done(now)
            && self.slot.done(now)
            && self.lift.done(now)
            && self.scale.done(now))
            || self.lines.iter().any(|p| p.busy(now))
            || self.search.busy(now)
            || self.gap.busy(now)
    }

    pub(super) fn view(&self, now: f64, position: i64) -> View {
        let alpha = self.widget.value(now) as f32;
        let mut layers = [
            self.lines[0].view(now),
            self.lines[1].view(now),
            self.search.view(now),
            self.gap.view(now),
            self.gap.view(now),
        ];
        layers[4].0.clone_from(&self.artist);
        let rows = |p: &Panel| {
            let heads = karaoke::heads(&p.rows, p.frozen.unwrap_or(position));
            p.rows.iter().zip(heads).map(|(r, h)| (r.text.clone(), h)).collect()
        };
        View {
            on: self.active || alpha > 0.001,
            alpha,
            dy: self.lift.value(now) as f32,
            scale: self.scale.value(now) as f32,
            slot_alpha: self.slot.value(now) as f32,
            layers,
            rows: [rows(&self.lines[0]), rows(&self.lines[1])],
        }
    }
}
