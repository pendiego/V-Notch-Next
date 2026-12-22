//! The collapsed pill's voice glance: a voice-typing dictation shows its level bars, the live transcript (or the
//! elapsed time), a cancel cross and a stop button.
//! Positions are DIPs from the pill's top left, measured from Island's pills (`ref/live-pills.png`, 175% scale).

use std::time::Duration;

use super::canvas::shim::{RectF, Result};

use super::battery_status::stroke_rounded_rect;
use super::canvas::{Canvas, text};
use super::pill_layout::{PRIMARY_DIP, font_dip};
use super::pill_width::PillContent;
use crate::draw::{Anchor, CHECK_GLYPH, COPY_GLYPH, Color, FitText, Weight};
use crate::speech::{Live, LivePhase};
use crate::{audio_common, debug_samples, i18n, speech, theme};

fn red() -> Color {
    theme::danger()
}
/// The voice cross's ink.
fn cross() -> Color {
    theme::ink_dim()
}
fn disc() -> Color {
    theme::surface_2()
}
/// The voice sample (snapshots): `VNOTCH_PILL_VOICE=time|transcribing` picks the variant, else it shows a partial.
fn sample_voice() -> Live {
    let variant = std::env::var("VNOTCH_PILL_VOICE").unwrap_or_default();
    Live {
        phase: if variant == "transcribing" {
            LivePhase::Transcribing
        } else {
            LivePhase::Listening
        },
        elapsed: Duration::from_secs(7),
        levels: [0.85, 0.55, 0.3],
        partial: if variant == "time" {
            String::new()
        } else {
            "ask not what your country can do for you".to_owned()
        },
        copied: false,
    }
}

/// Vertical offset of the voice row below the pill's middle.
const VOICE_ROW: f32 = 2.4;
const SQUARE: f32 = 9.1;
const SQUARE_RADIUS: f32 = 2.0;
const STROKE: f32 = 1.14;

/// Voice level bars: their centres from the left, and their heights.
const BARS: [(f32, f32); 5] = [
    (40.5, 10.3),
    (47.4, 14.9),
    (54.4, 18.3),
    (61.3, 14.9),
    (68.3, 10.3),
];
const BAR_WIDTH: f32 = 3.43;
/// Air between the voice text and the cancel chip's left edge.
const TEXT_GAP: f32 = 6.0;
/// The most characters of a live transcript considered for the voice text: only its tail can fit.
const TAIL_CHARS: usize = 48;
/// Seconds the bars take to pulse once while the final transcription runs.
const PULSE_SECS: f32 = 1.2;
const VOICE_TIME_LEFT: f32 = 78.4;
const CROSS_RIGHT_INSET: f32 = 55.9;
const CROSS_HALF: f32 = 4.0;
/// The round chip behind the cancel cross, in DIPs.
const CROSS_DISC_RADIUS: f32 = 11.0;
const DISC_RIGHT_INSET: f32 = 19.9;
const DISC_RADIUS: f32 = 13.7;
/// The microphone: its centre column, the capsule's centreline, and the arc of its stand.
const MIC_X: f32 = 21.7;
const MIC_CAPSULE: (f32, f32, f32, f32) = (19.4, 12.6, 4.6, 8.5);
const MIC_ARC_Y: f32 = 17.6;
const MIC_ARC_R: f32 = 4.93;
const MIC_STEM_END: f32 = 26.1;

/// Whether the voice glance is showing: a voice sample, else the speech state.
#[must_use]
pub fn active() -> bool {
    match debug_samples::pill_sample() {
        Some(PillContent::Voice) => true,
        Some(_) => false,
        None => speech::is_showing(),
    }
}

/// Handles a press at `(x, y)` in a pill of `size` (DIPs): the stop disc ends the dictation (it is typed) and the
/// cross cancels it. Returns whether it hit.
pub fn click_stop(x: f32, y: f32, size: (f32, f32)) -> bool {
    if !active() {
        return false;
    }
    let row = size.1 / 2.0 + VOICE_ROW;
    let within = |right_inset: f32, radius: f32| {
        (x - (size.0 - right_inset)).hypot(y - row) <= radius
    };
    if within(DISC_RIGHT_INSET, DISC_RADIUS) {
        if speech::transcript_done() {
            speech::copy_transcript();
        } else {
            speech::stop();
        }
        return true;
    }
    if within(CROSS_RIGHT_INSET, CROSS_DISC_RADIUS) {
        if speech::transcript_done() {
            speech::dismiss_transcript();
        } else {
            speech::cancel();
        }
        return true;
    }
    false
}

/// Draws the voice glance over the whole collapsed notch `area` when a dictation runs. `still` keeps the bars at rest
/// (reduced motion, battery saver).
///
/// # Errors
/// Returns the failing painter call.
pub fn draw_voice_glance(cx: &dyn Canvas, area: RectF, still: bool) -> Result<()> {
    let Some(live) = current_live() else {
        return Ok(());
    };
    draw_voice(&Frame::new(cx, area), &live, still)
}

/// The dictation the pill shows, else `None`.
fn current_live() -> Option<Live> {
    if debug_samples::pill_sample().is_some() {
        Some(sample_voice())
    } else {
        speech::live()
    }
}

/// Width of the folded pill for the voice glance. A live or finished transcript keeps the resting width so its tail
/// does not jump every word; the elapsed-time form hugs its text.
///
/// # Errors
/// Returns the failing text measurement.
#[allow(clippy::cast_possible_truncation, reason = "pill widths are exact DIPs")]
pub fn width(cx: &dyn Canvas) -> Result<f32> {
    let Some(live) = current_live() else {
        return Ok(0.0);
    };
    let today = PillContent::Voice.width_dip() as f32;
    if live.phase == LivePhase::Done || !live.partial.is_empty() {
        return Ok(today);
    }
    let words = if live.phase == LivePhase::Transcribing {
        i18n::tr("speech.transcribing")
    } else {
        super::pill_layout::stable(&audio_common::format_elapsed(live.elapsed))
    };
    let block = FitText {
        weight: Weight::PillText,
        ..text(&words, font_dip(PRIMARY_DIP), theme::ink(), cx)
    };
    let text_w = cx.text_width(&block)? / cx.scale();
    let room = today - (VOICE_TIME_LEFT + TEXT_GAP + CROSS_DISC_RADIUS + CROSS_RIGHT_INSET);
    Ok(VOICE_TIME_LEFT + text_w.min(room) + TEXT_GAP + CROSS_DISC_RADIUS + CROSS_RIGHT_INSET)
}

/// A point in DIPs from the pill's top left.
type Pt = (f32, f32);

/// A run of text in the pill: its size, ink and anchor point in DIPs.
#[derive(Clone, Copy)]
struct Label<'a> {
    text: &'a str,
    size: f32,
    color: Color,
    at: Pt,
    anchor: Anchor,
}

/// The pill's geometry mapped to window pixels.
struct Frame<'c> {
    cx: &'c dyn Canvas,
    left: f32,
    top: f32,
    scale: f32,
    width: f32,
    mid: f32,
}

impl<'c> Frame<'c> {
    fn new(cx: &'c dyn Canvas, area: RectF) -> Self {
        let scale = cx.scale();
        Self {
            cx,
            left: area.left,
            top: area.top,
            scale,
            width: (area.right - area.left) / scale,
            mid: (area.bottom - area.top) / (2.0 * scale),
        }
    }

    fn at(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.left + x * self.scale, self.top + y * self.scale)
    }

    fn line(&self, (from, to): (Pt, Pt), (width, color): (f32, Color)) -> Result<()> {
        let stroke = crate::draw::Stroke {
            width: width * self.scale,
            color,
        };
        self.cx.line(self.at(from), self.at(to), stroke)
    }

    fn fill_rect(
        &self,
        (left, top, width, height): (f32, f32, f32, f32),
        radius: f32,
        color: Color,
    ) -> Result<()> {
        let (x, y) = self.at((left, top));
        self.cx.rounded_rect(
            (x, y, width * self.scale, height * self.scale),
            radius * self.scale,
            color,
        )
    }

    fn disc(&self, center: (f32, f32), radius: f32, color: Color) -> Result<()> {
        self.cx.circle(self.at(center), radius * self.scale, color)
    }

    fn icon(&self, data: &str, center: (f32, f32), size: f32, color: Color) -> Result<()> {
        let (x, y) = self.at(center);
        let side = size * self.scale;
        self.cx.icon(data, (x - side / 2.0, y - side / 2.0, side, side), color)
    }

    fn square(&self, center: (f32, f32), color: Color) -> Result<()> {
        let half = SQUARE / 2.0;
        self.fill_rect(
            (center.0 - half, center.1 - half, SQUARE, SQUARE),
            SQUARE_RADIUS,
            color,
        )
    }

    fn label(&self, label: Label<'_>) -> Result<()> {
        self.cx
            .text_anchored(&self.block(&label), self.at(label.at), label.anchor)
    }

    fn block<'a>(&self, label: &Label<'a>) -> FitText<'a> {
        FitText {
            weight: Weight::PillText,
            ..text(label.text, font_dip(label.size), label.color, self.cx)
        }
    }

    /// The end of `full` that fits in `room` DIPs, with a leading ellipsis when it was cut.
    fn tail(&self, full: &str, room: f32) -> String {
        let chars = full.chars().count();
        let full = full
            .char_indices()
            .nth(chars.saturating_sub(TAIL_CHARS))
            .map_or(full, |(i, _)| &full[i..]);
        let fits = |t: &str| {
            let label = Label {
                text: t,
                size: PRIMARY_DIP,
                color: theme::ink(),
                at: (0.0, 0.0),
                anchor: Anchor::Left,
            };
            self.cx
                .text_width(&self.block(&label))
                .is_ok_and(|w| w / self.scale <= room)
        };
        if fits(full) && chars <= TAIL_CHARS {
            return full.to_owned();
        }
        let starts: Vec<usize> = full.char_indices().map(|(i, _)| i).collect();
        let cut = |k: usize| format!("…{}", full[starts[k]..].trim_start());
        // Fewest cut characters whose text fits: the width only shrinks as `k` grows.
        let (mut lo, mut hi) = (usize::from(chars <= TAIL_CHARS), starts.len());
        while lo < hi {
            let mid = usize::midpoint(lo, hi);
            if fits(&cut(mid)) {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        if lo < starts.len() { cut(lo) } else { "…".to_owned() }
    }
}

fn draw_voice(f: &Frame<'_>, live: &Live, still: bool) -> Result<()> {
    let row = f.mid + VOICE_ROW;
    let transcribing = live.phase == LivePhase::Transcribing;
    let done = live.phase == LivePhase::Done;
    draw_mic(f, if done { theme::ok() } else { red() })?;
    if !done {
        // The newest level in the middle bar, older ones rippling outwards; at rest the bars keep their sample heights.
        let [now, older, oldest] = live.levels;
        let Color(r, g, b, _) = red();
        let bar_ink = if transcribing {
            let phase = live.elapsed.as_secs_f32() / PULSE_SECS * std::f32::consts::TAU;
            let pulse = if still {
                0.5
            } else {
                phase.sin().mul_add(0.5, 0.5)
            };
            Color(r, g, b, (255.0 * pulse.mul_add(0.45, 0.35)) as u8)
        } else {
            red()
        };
        for ((x, tall), level) in BARS.into_iter().zip([oldest, older, now, older, oldest]) {
            let height = if still || transcribing {
                tall
            } else {
                (tall - BAR_WIDTH).mul_add(level.clamp(0.0, 1.0), BAR_WIDTH)
            };
            f.fill_rect(
                (x - BAR_WIDTH / 2.0, row - height / 2.0, BAR_WIDTH, height),
                BAR_WIDTH / 2.0,
                bar_ink,
            )?;
        }
    }
    let room = f.width - CROSS_RIGHT_INSET - CROSS_DISC_RADIUS - TEXT_GAP - VOICE_TIME_LEFT;
    let words = if done || !live.partial.is_empty() {
        f.tail(&live.partial, room)
    } else if transcribing {
        i18n::tr("speech.transcribing")
    } else {
        audio_common::format_elapsed(live.elapsed)
    };
    f.label(Label {
        text: &words,
        size: PRIMARY_DIP,
        color: theme::ink(),
        at: (VOICE_TIME_LEFT, row),
        anchor: Anchor::Left,
    })?;
    let cross = (f.width - CROSS_RIGHT_INSET, row);
    f.disc(cross, CROSS_DISC_RADIUS, disc())?;
    draw_cross(f, cross)?;
    let right = (f.width - DISC_RIGHT_INSET, row);
    f.disc(right, DISC_RADIUS, disc())?;
    if done {
        let (glyph, color) = if live.copied {
            (CHECK_GLYPH, theme::ok())
        } else {
            (COPY_GLYPH, theme::ink())
        };
        f.icon(glyph, right, 13.0, color)
    } else {
        f.square(right, red())
    }
}

/// The microphone outline: a capsule, its stand arc and the stem.
fn draw_mic(f: &Frame<'_>, ink: Color) -> Result<()> {
    let (left, top, width, height) = MIC_CAPSULE;
    let (px_left, px_top) = f.at((left, top));
    let stroke = (STROKE * f.scale, ink);
    stroke_rounded_rect(
        f.cx,
        (px_left, px_top, width * f.scale, height * f.scale),
        width * f.scale / 2.0,
        stroke,
    )?;
    let arc = |i: u32| {
        let angle = std::f32::consts::PI * i as f32 / 8.0;
        (
            MIC_X + MIC_ARC_R * angle.cos(),
            MIC_ARC_Y + MIC_ARC_R * angle.sin(),
        )
    };
    for i in 1..=8 {
        f.line((arc(i - 1), arc(i)), (STROKE, ink))?;
    }
    f.line(
        ((MIC_X, MIC_ARC_Y + MIC_ARC_R), (MIC_X, MIC_STEM_END)),
        (STROKE, ink),
    )
}

/// The cancel cross, centred on `center`.
fn draw_cross(f: &Frame<'_>, (x, y): (f32, f32)) -> Result<()> {
    f.line(
        (
            (x - CROSS_HALF, y - CROSS_HALF),
            (x + CROSS_HALF, y + CROSS_HALF),
        ),
        (STROKE, cross()),
    )?;
    f.line(
        (
            (x + CROSS_HALF, y - CROSS_HALF),
            (x - CROSS_HALF, y + CROSS_HALF),
        ),
        (STROKE, cross()),
    )
}
