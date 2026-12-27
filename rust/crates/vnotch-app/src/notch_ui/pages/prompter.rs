use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, SharedString};
use vnotch_core::json_store;
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::prompter::{self, Line, MAX_CHARS};
use vnotch_core::settings::model::NotchSettings;

use super::media::measure::Measure;
use super::svg::commands;
use super::{NotchPage, PageCx};
use crate::notch_ui::bridge::Wake;
use crate::settings_ui::live;
use crate::slint_ui::generated::{Midnight, PrompterBridge};
use crate::speech::{self, FollowState};
use crate::{i18n, icon_data, local_time, log};

// The Slint line box: the page width less `Midnight.pad` on both sides, and `Midnight.title` at text scale 1.
const TEXT_WIDTH: f64 = 576.0;
const FONT_SIZE: f32 = 15.0;
const VOICE_EASE_SECS: f64 = 0.35;
const WPM_STEP: i32 = 10;
const WPM_RANGE: (i32, i32) = (60, 260);
const ROWS: usize = 6;
/// The row of the current line; the one above it shows the previous line.
const CURRENT_ROW: usize = 1;
const MAX_STEP_SECS: f64 = 0.25;

const SAMPLE: &str = "Good morning everyone, and thank you for joining.\n\nToday I will walk you through what \
changed since the last release, why it matters for your daily work, and what comes next. Please keep your \
questions for the end, we saved ten minutes for them.\n\nLet us start with the folded pill.";

static SHOWN: AtomicBool = AtomicBool::new(false);
static ROLLING: AtomicBool = AtomicBool::new(false);

pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

pub(crate) fn rolling() -> bool {
    ROLLING.load(Ordering::Acquire)
}

#[derive(Default, Serialize, Deserialize)]
struct Doc {
    text: String,
}

/// Where the script is saved.
enum Store {
    Unopened,
    File(PathBuf),
    /// No path, a sample, or a saved script that could not be read: nothing is written over it.
    DoNotWrite,
}

struct Model {
    text: String,
    lines: Vec<Line>,
    words: Vec<String>,
    revision: u32,
    pos_words: f64,
    cursor: usize,
    heard_generation: u64,
    playing: bool,
    last: Option<Instant>,
    scale: f32,
    message_key: Option<&'static str>,
    store: Store,
    measure: Measure,
}

fn capped(mut text: String) -> (String, bool) {
    let end = text.char_indices().nth(MAX_CHARS).map(|(at, _)| at);
    if let Some(end) = end {
        text.truncate(end);
    }
    (text, end.is_some())
}

impl Model {
    fn new() -> Self {
        Self {
            text: String::new(),
            lines: Vec::new(),
            words: Vec::new(),
            revision: 0,
            pos_words: 0.0,
            cursor: 0,
            heard_generation: 0,
            playing: false,
            last: None,
            scale: 1.0,
            message_key: None,
            store: Store::Unopened,
            measure: Measure::new(),
        }
    }

    fn set_text(&mut self, text: String) {
        let (text, cut) = capped(text);
        self.message_key = cut.then_some("prompter.cut");
        self.words = text.split_whitespace().map(prompter::normal).collect();
        self.text = text;
        self.wrap();
        self.playing = false;
        self.seek(0);
    }

    fn wrap(&mut self) {
        let width = TEXT_WIDTH / f64::from(self.scale.max(0.1));
        let measure = &self.measure;
        self.lines = prompter::wrap(&self.text, width, |word| {
            measure.width(word, FONT_SIZE, false)
        });
        self.revision = self.revision.wrapping_add(1);
    }

    fn open(&mut self) {
        if !matches!(self.store, Store::Unopened) {
            return;
        }
        self.store = Store::DoNotWrite;
        let Some(path) = crate::settings::local_dir().map(|dir| dir.join("prompter.json")) else {
            return;
        };
        let loaded = json_store::load::<Doc>(&path, local_time::now_unix_sec());
        match loaded.into_value() {
            Some(doc) => {
                self.store = Store::File(path);
                self.set_text(doc.text);
            }
            None => log::error(
                "PROMPTER",
                "saved script unreadable; it will not be overwritten",
            ),
        }
    }

    fn paste(&mut self) {
        let Some(text) = crate::clipboard::get_text().filter(|t| !t.trim().is_empty()) else {
            self.message_key = Some("prompter.noText");
            return;
        };
        self.set_text(text);
        if let Store::File(path) = &self.store {
            let doc = Doc {
                text: self.text.clone(),
            };
            if let Err(e) = json_store::save(path, &doc) {
                log::error("PROMPTER", &e.to_string());
            }
        }
    }

    #[allow(clippy::cast_precision_loss, reason = "a script has few words")]
    fn seek(&mut self, word: usize) {
        self.pos_words = word as f64;
        self.cursor = word;
        self.heard_generation = speech::follow_heard().0;
    }

    #[allow(clippy::cast_precision_loss, reason = "a script has few words")]
    fn toggle_play(&mut self) {
        if !self.playing && self.pos_words >= self.words.len() as f64 {
            self.seek(0);
        }
        self.playing = !self.playing && !self.words.is_empty();
        self.seek_here();
        self.last = None;
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a word position is small and never negative"
    )]
    fn seek_here(&mut self) {
        self.cursor = self.pos_words as usize;
        self.heard_generation = speech::follow_heard().0;
    }

    #[allow(clippy::cast_precision_loss, reason = "a script has few words")]
    fn step_line(&mut self, up: bool) {
        let mut starts = self
            .lines
            .iter()
            .filter(|l| l.words > 0)
            .map(|l| l.first_word);
        let word = if up {
            let current = starts
                .clone()
                .take_while(|&s| s as f64 <= self.pos_words)
                .last()
                .unwrap_or(0);
            starts.take_while(|&s| s < current).last().unwrap_or(0)
        } else {
            match starts.find(|&s| s as f64 > self.pos_words) {
                Some(word) => word,
                None => return,
            }
        };
        self.seek(word);
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a word position is small and never negative"
    )]
    fn advance(&mut self, now: Instant, wpm: i32, voice: FollowState) -> Wake {
        if !self.playing {
            self.last = None;
            return Wake::Idle;
        }
        let dt = self.last.replace(now).map_or(0.0, |last| {
            now.duration_since(last).as_secs_f64().min(MAX_STEP_SECS)
        });
        let parked = Wake::After(std::time::Duration::from_millis(100));
        let total = self.words.len() as f64;
        let wake = match voice {
            FollowState::Starting => parked,
            FollowState::Listening => {
                let (generation, heard) = speech::follow_heard();
                if generation != self.heard_generation {
                    self.heard_generation = generation;
                    self.cursor = prompter::follow(&self.words, self.cursor, &heard);
                }
                let left = self.cursor as f64 - self.pos_words;
                if left.abs() < 0.05 {
                    self.pos_words = self.cursor as f64;
                    parked
                } else {
                    self.pos_words += left * (1.0 - (-dt / VOICE_EASE_SECS).exp());
                    Wake::Frame
                }
            }
            FollowState::Off | FollowState::Unavailable(_) => {
                self.pos_words += dt * f64::from(wpm) / 60.0;
                self.cursor = self.pos_words as usize;
                Wake::Frame
            }
        };
        if self.pos_words >= total {
            self.pos_words = total;
            self.playing = false;
            return Wake::Frame;
        }
        wake
    }
}

fn status(model: &Model, voice: FollowState) -> String {
    match voice {
        FollowState::Starting => i18n::tr("prompter.starting"),
        FollowState::Listening => i18n::tr("prompter.listening"),
        FollowState::Unavailable(key) => i18n::tr(key),
        FollowState::Off => match model.message_key {
            Some("prompter.cut") => i18n::tr_with("prompter.cut", &[&MAX_CHARS.to_string()]),
            Some(key) => i18n::tr(key),
            None => String::new(),
        },
    }
}

pub(crate) struct PrompterPage {
    model: Rc<RefCell<Model>>,
    sample: bool,
    rows: Option<(u32, usize)>,
}

impl Default for PrompterPage {
    fn default() -> Self {
        let mut model = Model::new();
        let value = std::env::var("VNOTCH_PROMPTER_SAMPLE").ok();
        let sample = matches!(value.as_deref(), Some("empty" | "script"));
        if sample {
            model.store = Store::DoNotWrite;
            if value.as_deref() == Some("script") {
                model.set_text(SAMPLE.to_owned());
                model.seek(12);
            }
        }
        Self {
            model: Rc::new(RefCell::new(model)),
            sample,
            rows: None,
        }
    }
}

fn set_wpm(delta: i32) {
    let wpm = (live::current().prompter_wpm + delta).clamp(WPM_RANGE.0, WPM_RANGE.1);
    save(|s| s.prompter_wpm = wpm);
}

fn save(change: impl Fn(&mut NotchSettings)) {
    if let Err(e) = live::apply_change(change) {
        log::error("PROMPTER", &e);
    }
}

impl NotchPage for PrompterPage {
    fn id(&self) -> &'static str {
        "prompter"
    }

    fn view(&self) -> NotchView {
        NotchView::Prompter
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        if self.sample {
            return;
        }
        let bridge = cx.ui.global::<PrompterBridge<'_>>();
        let act = |change: fn(&mut Model)| {
            let model = Rc::clone(&self.model);
            let frames = cx.frames.clone();
            move || {
                change(&mut model.borrow_mut());
                frames.request();
            }
        };
        bridge.on_paste(act(Model::paste));
        bridge.on_play(act(Model::toggle_play));
        bridge.on_restart(act(|m| m.seek(0)));

        let frames = cx.frames.clone();
        let model = Rc::clone(&self.model);
        bridge.on_voice(move || {
            model.borrow_mut().seek_here();
            let on = !live::current().prompter_follow_voice;
            save(|s| s.prompter_follow_voice = on);
            frames.request();
        });

        let frames = cx.frames.clone();
        bridge.on_step(move |direction| {
            set_wpm(direction * WPM_STEP);
            frames.request();
        });

        let frames = cx.frames.clone();
        let model = Rc::clone(&self.model);
        bridge.on_wheel(move |delta| {
            model.borrow_mut().step_line(delta > 0.0);
            frames.request();
        });
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        SHOWN.store(shown, Ordering::Release);
        if shown {
            self.model.borrow_mut().open();
        } else {
            let mut model = self.model.borrow_mut();
            model.playing = false;
            model.last = None;
            ROLLING.store(false, Ordering::Release);
            speech::follow_stop();
        }
    }

    fn apply_settings(&mut self, _cfg: &NotchSettings) {
        self.rows = None;
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "line numbers are small and never negative"
    )]
    fn sync(&mut self, cx: &PageCx<'_>, now: Instant) -> Wake {
        let cfg = live::current();
        let mut model = self.model.borrow_mut();
        let scale = cx.ui.global::<Midnight<'_>>().get_text_scale();
        if (scale - model.scale).abs() > f32::EPSILON {
            model.scale = scale;
            model.wrap();
        }
        let wanted = model.playing && cfg.prompter_follow_voice && !self.sample;
        let mut voice = speech::follow_state();
        if wanted && voice == FollowState::Off {
            speech::follow_start(&cfg);
            voice = speech::follow_state();
        } else if !wanted && voice != FollowState::Off {
            speech::follow_stop();
            voice = FollowState::Off;
        }
        let wake = model.advance(now, cfg.prompter_wpm, voice);
        if !model.playing && voice != FollowState::Off {
            speech::follow_stop();
            voice = FollowState::Off;
        }
        ROLLING.store(model.playing, Ordering::Release);

        let bridge = cx.ui.global::<PrompterBridge<'_>>();
        let offset = prompter::offset(&model.lines, model.pos_words);
        let first = offset as usize;
        let key = (model.revision, first);
        if self.rows != Some(key) {
            self.rows = Some(key);
            let rows: Vec<SharedString> = (0..ROWS)
                .map(|row| {
                    (first + row)
                        .checked_sub(CURRENT_ROW)
                        .and_then(|i| model.lines.get(i))
                        .map_or_else(SharedString::default, |l| l.text.as_str().into())
                })
                .collect();
            if let Some(rows) = super::put_rows(&bridge.get_lines(), rows) {
                bridge.set_lines(rows);
            }
            bridge.set_restart_label(i18n::tr("prompter.restart").into());
            bridge.set_voice_label(i18n::tr("prompter.voice").into());
            bridge.set_slower_label(i18n::tr("prompter.slower").into());
            bridge.set_faster_label(i18n::tr("prompter.faster").into());
            bridge.set_paste_other_label(i18n::tr("prompter.pasteOther").into());
        }
        bridge.set_line_fraction((offset - first as f64) as f32);
        bridge.set_loaded(!model.words.is_empty());
        bridge.set_playing(model.playing);
        bridge.set_voice_on(cfg.prompter_follow_voice);
        bridge.set_status(status(&model, voice).into());
        bridge.set_speed(i18n::tr_with("prompter.wpm", &[&cfg.prompter_wpm.to_string()]).into());
        let play = if model.playing {
            "prompter.pause"
        } else {
            "prompter.play"
        };
        bridge.set_play_label(i18n::tr(play).into());
        if model.words.is_empty() {
            let hint = model.message_key.unwrap_or("prompter.emptyHint");
            bridge.set_empty_icon(commands(icon_data::NAV_PROMPTER).into());
            bridge.set_empty_title(i18n::tr("prompter.empty").into());
            bridge.set_empty_hint(i18n::tr(hint).into());
            bridge.set_empty_action(i18n::tr("prompter.paste").into());
        }
        wake
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_paste_is_cut_on_a_character_boundary() {
        let (text, cut) = capped("é".repeat(MAX_CHARS + 5));
        assert!(cut);
        assert_eq!(text.chars().count(), MAX_CHARS);
        assert!(!capped("short".to_owned()).1);
    }
}
