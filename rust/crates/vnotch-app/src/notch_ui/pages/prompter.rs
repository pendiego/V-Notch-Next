//! The Teleprompter page on Slint: four lines of the pasted script scrolled at a set speed, or following the voice,
//! with the keys under them. While it shows, the notch is left out of screen captures; while it scrolls, the notch
//! stays open.
//!
//! For the offscreen snapshot tool, `VNOTCH_PROMPTER_SAMPLE=empty|script` shows fixed data without touching the saved
//! script or the microphone (the app never sets it).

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

/// Width the script wraps to, in DIPs: the page less its margins and a little for rounding.
const TEXT_WIDTH: f64 = 576.0;
/// `Midnight.title` at text scale 1.
const FONT_SIZE: f32 = 15.0;
/// Time constant of the scroll catching up with the voice, in seconds.
const VOICE_EASE: f64 = 0.35;
/// Words per minute added or taken by one press.
const WPM_STEP: i32 = 10;
const WPM_RANGE: (i32, i32) = (60, 260);
/// Lines pushed to the page: one scrolled past, the four in view and the one coming.
const ROWS: usize = 6;
/// The longest step one tick scrolls, in seconds, so a stalled UI does not skip text.
const MAX_STEP: f64 = 0.25;

const SAMPLE: &str = "Good morning everyone, and thank you for joining.\n\nToday I will walk you through what \
changed since the last release, why it matters for your daily work, and what comes next. Please keep your \
questions for the end, we saved ten minutes for them.\n\nLet us start with the folded pill.";

static SHOWN: AtomicBool = AtomicBool::new(false);
static ROLLING: AtomicBool = AtomicBool::new(false);

/// Whether the page is showing, so the notch must stay out of screen captures.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// Whether the script is scrolling, so the notch must stay open.
pub(crate) fn rolling() -> bool {
    ROLLING.load(Ordering::Acquire)
}

#[derive(Default, Serialize, Deserialize)]
struct Doc {
    text: String,
}

struct Model {
    text: String,
    lines: Vec<Line>,
    /// The script's words, normalized for matching the voice.
    words: Vec<String>,
    /// Bumped whenever `lines` change.
    revision: u32,
    /// Reading position, in words.
    pos: f64,
    /// The word the voice reached.
    cursor: usize,
    /// Number of the newest partial transcript already matched.
    heard: u64,
    playing: bool,
    last: Option<Instant>,
    /// `Midnight.text-scale` the lines were wrapped for.
    scale: f32,
    /// Locale key of what the last paste has to say.
    message: Option<&'static str>,
    /// Where the script is saved; `None` when it must not be written.
    path: Option<PathBuf>,
    opened: bool,
    measure: Measure,
}

/// `text` cut to [`MAX_CHARS`] characters, and whether anything was cut.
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
            pos: 0.0,
            cursor: 0,
            heard: 0,
            playing: false,
            last: None,
            scale: 1.0,
            message: None,
            path: None,
            opened: false,
            measure: Measure::new(),
        }
    }

    fn set_text(&mut self, text: String) {
        let (text, cut) = capped(text);
        self.message = cut.then_some("prompter.cut");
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

    /// Reads the saved script, once.
    fn open(&mut self) {
        if std::mem::replace(&mut self.opened, true) {
            return;
        }
        let Some(path) = crate::settings::local_dir().map(|dir| dir.join("prompter.json")) else {
            return;
        };
        let loaded = json_store::load::<Doc>(&path, local_time::now_unix_sec());
        match loaded.into_value() {
            Some(doc) => {
                self.path = Some(path);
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
            self.message = Some("prompter.noText");
            return;
        };
        self.set_text(text);
        if let Some(path) = &self.path {
            let doc = Doc {
                text: self.text.clone(),
            };
            if let Err(e) = json_store::save(path, &doc) {
                log::error("PROMPTER", &e.to_string());
            }
        }
    }

    /// Moves to word `word`; what was heard before no longer counts.
    #[allow(clippy::cast_precision_loss, reason = "a script has few words")]
    fn seek(&mut self, word: usize) {
        self.pos = word as f64;
        self.cursor = word;
        self.heard = speech::follow_heard().0;
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a word position is small and never negative"
    )]
    fn toggle_play(&mut self) {
        if !self.playing && self.pos >= self.words.len() as f64 {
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
        self.cursor = self.pos as usize;
        self.heard = speech::follow_heard().0;
    }

    /// Moves one line back (`up`) or forward.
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
                .take_while(|&s| s as f64 <= self.pos)
                .last()
                .unwrap_or(0);
            starts.take_while(|&s| s < current).last().unwrap_or(0)
        } else {
            match starts.find(|&s| s as f64 > self.pos) {
                Some(word) => word,
                None => return,
            }
        };
        self.seek(word);
    }

    /// Scrolls for the time since the last tick: toward the voice while it is followed, else at `wpm`.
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
            now.duration_since(last).as_secs_f64().min(MAX_STEP)
        });
        let parked = Wake::After(std::time::Duration::from_millis(100));
        let total = self.words.len() as f64;
        let wake = match voice {
            FollowState::Starting => parked,
            FollowState::Listening => {
                let (number, heard) = speech::follow_heard();
                if number != self.heard {
                    self.heard = number;
                    self.cursor = prompter::follow(&self.words, self.cursor, &heard);
                }
                let left = self.cursor as f64 - self.pos;
                if left.abs() < 0.05 {
                    self.pos = self.cursor as f64;
                    parked
                } else {
                    self.pos += left * (1.0 - (-dt / VOICE_EASE).exp());
                    Wake::Frame
                }
            }
            FollowState::Off | FollowState::Unavailable(_) => {
                self.pos += dt * f64::from(wpm) / 60.0;
                self.cursor = self.pos as usize;
                Wake::Frame
            }
        };
        if self.pos >= total {
            self.pos = total;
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
        FollowState::Off => match model.message {
            Some("prompter.cut") => i18n::tr_with("prompter.cut", &[&MAX_CHARS.to_string()]),
            Some(key) => i18n::tr(key),
            None => String::new(),
        },
    }
}

pub(crate) struct PrompterPage {
    model: Rc<RefCell<Model>>,
    sample: bool,
    /// The revision and first row last pushed, with the key labels; `None` pushes both again.
    rows: Option<(u32, usize)>,
}

impl Default for PrompterPage {
    fn default() -> Self {
        let mut model = Model::new();
        let value = std::env::var("VNOTCH_PROMPTER_SAMPLE").ok();
        let sample = matches!(value.as_deref(), Some("empty" | "script"));
        if sample {
            model.opened = true;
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
        // Each callback changes the model or a setting, then asks for the tick that shows it.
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
        // The language may have changed.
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
        let offset = prompter::offset(&model.lines, model.pos);
        let first = offset as usize;
        let key = (model.revision, first);
        if self.rows != Some(key) {
            self.rows = Some(key);
            // Row 0 is the line above the current one.
            let rows: Vec<SharedString> = (0..ROWS)
                .map(|row| {
                    (first + row)
                        .checked_sub(1)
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
        bridge.set_shift((offset - first as f64) as f32);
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
            let hint = model.message.unwrap_or("prompter.emptyHint");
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
