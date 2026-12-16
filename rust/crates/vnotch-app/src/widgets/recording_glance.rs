//! The collapsed pill's recording glances: a screen recording shows its elapsed time, the format, the region icon and a
//! Stop button; a voice-typing dictation shows its level bars, the live transcript (or the elapsed time), a cancel
//! cross and a stop button.
//! Positions are DIPs from the pill's top left, measured from Island's pills (`ref/live-pills.png`, 175% scale).

use std::time::Duration;

use super::canvas::shim::{RectF, Result};

use super::battery_status::stroke_rounded_rect;
use super::canvas::{Canvas, text};
use super::pill_layout::{INSET_DIP, PRIMARY_DIP, SECONDARY_DIP};
use super::pill_width::PillContent;
use crate::draw::{Anchor, Color, FitText, Weight};
use crate::speech::{Live, LivePhase};
use crate::{debug_samples, i18n, recorder, speech, theme};

/// Which recording glance the pill shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glance {
    /// A screen recording.
    Screen,
    /// A voice-to-text recording.
    Voice,
}

fn red() -> Color {
    theme::danger()
}
fn dot_red() -> Color {
    theme::danger()
}
fn stop_ink() -> Color {
    theme::ink()
}
/// The Stop button's chip, and the voice glance's round buttons.
fn stop_fill() -> Color {
    theme::surface_2()
}
fn grey() -> Color {
    theme::ink_dim()
}
/// The voice cross's ink.
fn cross() -> Color {
    theme::ink_dim()
}
fn icon_grey() -> Color {
    theme::ink_dim()
}
fn disc() -> Color {
    theme::surface_2()
}

/// Elapsed time the screen sample shows.
const SAMPLE_SCREEN: Duration = Duration::from_secs(84);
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
    }
}

/// Vertical offset of the screen row below the pill's middle, and of the voice row.
const SCREEN_ROW: f32 = 1.0;
const VOICE_ROW: f32 = 2.4;
const DOT_RADIUS: f32 = 5.7;
const TIME_LEFT: f32 = 39.0;
const FORMAT_RIGHT_INSET: f32 = 118.5;
const ICON_RIGHT_INSET: f32 = 92.5;
const ICON_SIZE: f32 = 13.1;
/// The Stop capsule: 4.6 DIPs from the right edge, 64 x 27.4 DIPs.
const STOP_RIGHT_INSET: f32 = 3.9;
const STOP_WIDTH: f32 = 64.0;
const STOP_HEIGHT: f32 = 27.4;
const STOP_SQUARE_LEFT: f32 = 13.9;
const STOP_LABEL_LEFT: f32 = 25.2;
const SQUARE: f32 = 9.1;
const SQUARE_RADIUS: f32 = 2.0;
const STROKE: f32 = 1.14;
const DASH: f32 = 2.4;
const GAP: f32 = 1.6;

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
/// The red dot's soft halo: radius in DIPs and alpha (`theme::danger()` at the soft alpha 0x2E).
const DOT_GLOW: [(f32, u8); 1] = [(8.6, 0x2E)];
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

/// The glance the pill shows now: a sampled kind, else a running screen recording.
#[must_use]
pub fn active() -> Option<Glance> {
    match debug_samples::pill_sample() {
        Some(PillContent::Recording) => Some(Glance::Screen),
        Some(PillContent::Voice) => Some(Glance::Voice),
        Some(_) => None,
        None if speech::is_live() => Some(Glance::Voice),
        None => recorder::elapsed().map(|_| Glance::Screen),
    }
}

/// Whether `(x, y)` in a pill of `size` (DIPs) is on the Stop button of a running screen recording.
#[must_use]
pub fn stop_hit(x: f32, y: f32, size: (f32, f32)) -> bool {
    if active() != Some(Glance::Screen) {
        return false;
    }
    let (left, top, width, height) = stop_box(size.0, size.1 / 2.0 + SCREEN_ROW);
    x >= left && x <= left + width && y >= top && y <= top + height
}

/// Handles a press at `(x, y)` in a pill of `size` (DIPs): the Stop button of a screen recording stops it; on the
/// voice glance, the stop disc ends the dictation (it is typed) and the cross cancels it. Returns whether it hit.
pub fn click_stop(x: f32, y: f32, size: (f32, f32)) -> bool {
    if active() == Some(Glance::Voice) {
        let row = size.1 / 2.0 + VOICE_ROW;
        let within = |right_inset: f32, radius: f32| {
            (x - (size.0 - right_inset)).hypot(y - row) <= radius
        };
        if within(DISC_RIGHT_INSET, DISC_RADIUS) {
            speech::stop();
            return true;
        }
        if within(CROSS_RIGHT_INSET, CROSS_DISC_RADIUS) {
            speech::cancel();
            return true;
        }
        return false;
    }
    let hit = stop_hit(x, y, size);
    if hit {
        recorder::stop();
    }
    hit
}

/// The Stop capsule's box (left, top, width, height) in a pill `width` DIPs wide, centred on `row`.
fn stop_box(width: f32, row: f32) -> (f32, f32, f32, f32) {
    (
        width - STOP_RIGHT_INSET - STOP_WIDTH,
        row - STOP_HEIGHT / 2.0,
        STOP_WIDTH,
        STOP_HEIGHT,
    )
}

/// Draws the glance inside the collapsed notch `area` (window pixels) while a recording runs; returns whether it
/// drew, so the clock and the weather leave the pill to it.
///
/// # Errors
/// Returns the failing painter call.
pub fn draw(cx: &dyn Canvas, area: RectF) -> Result<bool> {
    if active() != Some(Glance::Screen) {
        return Ok(false);
    }
    let elapsed = if debug_samples::pill_sample().is_some() {
        SAMPLE_SCREEN
    } else {
        recorder::elapsed().unwrap_or_default()
    };
    draw_screen(&Frame::new(cx, area), elapsed)?;
    Ok(true)
}

/// Draws the voice-typing glance over the whole collapsed notch `area`. `still` keeps the bars at rest (reduced
/// motion, battery saver).
///
/// # Errors
/// Returns the failing painter call.
pub fn draw_voice_glance(cx: &dyn Canvas, area: RectF, still: bool) -> Result<()> {
    let live = if debug_samples::pill_sample().is_some() {
        sample_voice()
    } else if let Some(live) = speech::live() {
        live
    } else {
        return Ok(());
    };
    draw_voice(&Frame::new(cx, area), &live, still)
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

    /// A dashed line from `from` to `to`, in DIPs.
    fn dash(&self, (from, to): (Pt, Pt), (width, color): (f32, Color)) -> Result<()> {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let len = dx.hypot(dy);
        let point = |t: f32| (from.0 + dx / len * t, from.1 + dy / len * t);
        let mut t = 0.0;
        while t < len {
            self.line((point(t), point((t + DASH).min(len))), (width, color))?;
            t += DASH + GAP;
        }
        Ok(())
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
            ..text(label.text, label.size, label.color, self.cx)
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

fn draw_screen(f: &Frame<'_>, elapsed: Duration) -> Result<()> {
    let row = f.mid + SCREEN_ROW;
    let center = (INSET_DIP + DOT_RADIUS, row);
    for (radius, alpha) in DOT_GLOW {
        f.disc(center, radius, Color(red().0, red().1, red().2, alpha))?;
    }
    f.disc(center, DOT_RADIUS, dot_red())?;
    f.label(Label {
        text: &recorder::format_elapsed(elapsed),
        size: PRIMARY_DIP,
        color: theme::ink(),
        at: (TIME_LEFT, row),
        anchor: Anchor::Left,
    })?;
    f.label(Label {
        text: "MP4",
        size: SECONDARY_DIP,
        color: grey(),
        at: (f.width - FORMAT_RIGHT_INSET, row),
        anchor: Anchor::Right,
    })?;
    draw_region_icon(f, (f.width - ICON_RIGHT_INSET, row))?;
    draw_stop(f, row)
}

/// The region-select icon: a dashed square with a pointer at its corner, centred on `center`.
fn draw_region_icon(f: &Frame<'_>, center: (f32, f32)) -> Result<()> {
    let origin = (center.0 - ICON_SIZE / 2.0, center.1 - ICON_SIZE / 2.0);
    let p = |x: f32, y: f32| (origin.0 + x, origin.1 + y);
    let corners = [p(0.0, 0.0), p(12.0, 0.0), p(12.0, 11.6), p(0.0, 11.6)];
    for side in 0..4 {
        f.dash(
            (corners[side], corners[(side + 1) % 4]),
            (STROKE, icon_grey()),
        )?;
    }
    let pointer = [p(6.6, 5.3), p(12.8, 9.6), p(8.6, 11.7)];
    for side in 0..3 {
        f.line(
            (pointer[side], pointer[(side + 1) % 3]),
            (STROKE, icon_grey()),
        )?;
    }
    Ok(())
}

fn draw_stop(f: &Frame<'_>, row: f32) -> Result<()> {
    let (left, top, width, height) = stop_box(f.width, row);
    f.fill_rect((left, top, width, height), height / 2.0, stop_fill())?;
    f.square((left + STOP_SQUARE_LEFT, row), red())?;
    f.label(Label {
        text: "Stop",
        size: SECONDARY_DIP,
        color: stop_ink(),
        at: (left + STOP_LABEL_LEFT, row),
        anchor: Anchor::Left,
    })
}

fn draw_voice(f: &Frame<'_>, live: &Live, still: bool) -> Result<()> {
    let row = f.mid + VOICE_ROW;
    let transcribing = live.phase == LivePhase::Transcribing;
    draw_mic(f)?;
    // The newest level in the middle bar, older ones rippling outwards; at rest the bars keep their sample heights.
    let [now, older, oldest] = live.levels;
    let bar_ink = if transcribing {
        let phase = live.elapsed.as_secs_f32() / PULSE_SECS * std::f32::consts::TAU;
        let pulse = if still {
            0.5
        } else {
            phase.sin().mul_add(0.5, 0.5)
        };
        Color(
            red().0,
            red().1,
            red().2,
            (255.0 * pulse.mul_add(0.45, 0.35)) as u8,
        )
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
    let room = f.width - CROSS_RIGHT_INSET - CROSS_DISC_RADIUS - TEXT_GAP - VOICE_TIME_LEFT;
    let words = if !live.partial.is_empty() {
        f.tail(&live.partial, room)
    } else if transcribing {
        i18n::tr("speech.transcribing")
    } else {
        recorder::format_elapsed(live.elapsed)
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
    f.disc((f.width - DISC_RIGHT_INSET, row), DISC_RADIUS, disc())?;
    f.square((f.width - DISC_RIGHT_INSET, row), red())
}

/// The microphone outline: a capsule, its stand arc and the stem.
fn draw_mic(f: &Frame<'_>) -> Result<()> {
    let (left, top, width, height) = MIC_CAPSULE;
    let (px_left, px_top) = f.at((left, top));
    let stroke = (STROKE * f.scale, red());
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
        f.line((arc(i - 1), arc(i)), (STROKE, red()))?;
    }
    f.line(
        ((MIC_X, MIC_ARC_Y + MIC_ARC_R), (MIC_X, MIC_STEM_END)),
        (STROKE, red()),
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
