//! The folded pill's readout rows: the computer load with the headphones' charge (`PillContent::Sensors`) and the
//! running countdown (`PillContent::Timer`). A row replaces the idle clock; the clock sits in the row, and the
//! weather and the temperature keep their places at the ends of the timer's row.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use super::canvas::shim::RectF;
use super::canvas::shim::Result;
use vnotch_core::power::weather::WeatherForecast;

use super::ai_stat_widget::PillRing;
use super::canvas::{Canvas, text};
use super::pill_layout::{INSET_DIP, font_dip, mid_y, right_edge};
use super::pill_width::PillContent;
use super::privacy_dot::margin_reserved_dip;
use super::weather_glance::{self, GLYPH_DIP};
use crate::ai_feed::AiModel;
use crate::controls::stats::{Metrics, Sampler};
use crate::debug_samples;
use crate::draw::{Anchor, Color, FitText, LocalTime, Weight};
use crate::easing::now_ms;
use crate::icons::Viewbox;
use crate::local_time::now_unix_sec;
use crate::theme;

/// Sampling period of the computer load, in ms.
const SAMPLE_MS: f64 = 1000.0;
/// Stroke of the outlined icons, in pixels (as the reference's two-pixel strokes).
/// How far the outlined icons sit below the centre line of the text beside them, in DIPs (as in the reference).
const ICON_DROP_DIP: f32 = 0.6;
/// How far the text sits below the centre line, in DIPs, and how far the timer's group sits left of the centre, as
/// measured on the reference sheet.
const TEXT_DROP_DIP: f32 = 0.5;
const TIMER_SHIFT_DIP: f32 = -1.4;
/// Side of the timer's ring in DIPs, and its outline on a 24 unit canvas (outer radius 12, stroke 4.6 as the reference's
/// thick ring, so the hole is 16 px at 175 %).
const RING_DIP: f32 = 14.9;
const RING_PATH: &str = "M0,12 A12,12 0 1 0 24,12 A12,12 0 1 0 0,12 Z M4.6,12 A7.4,7.4 0 1 1 19.4,12 A7.4,7.4 0 1 1 4.6,12 Z";
/// Phosphor icons: the processor, the memory stick, the graphics card, the network arrows and the
/// headphones.
const CPU_PATH: &str = "M152 96h-48a8 8 0 0 0-8 8v48a8 8 0 0 0 8 8h48a8 8 0 0 0 8-8v-48a8 8 0 0 0-8-8m-8 48h-32v-32h32Zm88 0h-16v-32h16a8 8 0 0 0 0-16h-16V56a16 16 0 0 0-16-16h-40V24a8 8 0 0 0-16 0v16h-32V24a8 8 0 0 0-16 0v16H56a16 16 0 0 0-16 16v40H24a8 8 0 0 0 0 16h16v32H24a8 8 0 0 0 0 16h16v40a16 16 0 0 0 16 16h40v16a8 8 0 0 0 16 0v-16h32v16a8 8 0 0 0 16 0v-16h40a16 16 0 0 0 16-16v-40h16a8 8 0 0 0 0-16m-32 56H56V56h144z";
const RAM_PATH: &str = "M232 56H24A16 16 0 0 0 8 72v128a8 8 0 0 0 16 0v-16h16v16a8 8 0 0 0 16 0v-16h16v16a8 8 0 0 0 16 0v-16h16v16a8 8 0 0 0 16 0v-16h16v16a8 8 0 0 0 16 0v-16h16v16a8 8 0 0 0 16 0v-16h16v16a8 8 0 0 0 16 0v-16h16v16a8 8 0 0 0 16 0V72a16 16 0 0 0-16-16M24 72h208v96H24Zm88 80a8 8 0 0 0 8-8V96a8 8 0 0 0-8-8H48a8 8 0 0 0-8 8v48a8 8 0 0 0 8 8Zm-56-48h48v32H56Zm88 48h64a8 8 0 0 0 8-8V96a8 8 0 0 0-8-8h-64a8 8 0 0 0-8 8v48a8 8 0 0 0 8 8m8-48h48v32h-48Z";
const GPU_PATH: &str = "M232 48H16a8 8 0 0 0-8 8v152a8 8 0 0 0 16 0v-16h16v16a8 8 0 0 0 16 0v-16h16v16a8 8 0 0 0 16 0v-16h16v16a8 8 0 0 0 16 0v-16h112a16 16 0 0 0 16-16V64a16 16 0 0 0-16-16m0 128H24V64h208Zm-56-16a40 40 0 1 0-40-40a40 40 0 0 0 40 40m-24-40a23.74 23.74 0 0 1 2.35-10.34l32 32A23.74 23.74 0 0 1 176 144a24 24 0 0 1-24-24m48 0a23.74 23.74 0 0 1-2.35 10.34l-32-32A23.74 23.74 0 0 1 176 96a24 24 0 0 1 24 24M80 160a40 40 0 1 0-40-40a40 40 0 0 0 40 40m-24-40a23.74 23.74 0 0 1 2.35-10.34l32 32A23.74 23.74 0 0 1 80 144a24 24 0 0 1-24-24m48 0a23.74 23.74 0 0 1-2.35 10.34l-32-32A23.74 23.74 0 0 1 80 96a24 24 0 0 1 24 24";
const NET_PATH: &str = "m213.66 181.66l-32 32a8 8 0 0 1-11.32-11.32L188.69 184H48a8 8 0 0 1 0-16h140.69l-18.35-18.34a8 8 0 0 1 11.32-11.32l32 32a8 8 0 0 1 0 11.32m-139.32-64a8 8 0 0 0 11.32-11.32L67.31 88H208a8 8 0 0 0 0-16H67.31l18.35-18.34a8 8 0 0 0-11.32-11.32l-32 32a8 8 0 0 0 0 11.32Z";
const HEADPHONES_PATH: &str = "M201.89 54.66A103.43 103.43 0 0 0 128.79 24H128A104 104 0 0 0 24 128v56a24 24 0 0 0 24 24h16a24 24 0 0 0 24-24v-40a24 24 0 0 0-24-24H40.36A88 88 0 0 1 128 40h.67a87.71 87.71 0 0 1 87 80H192a24 24 0 0 0-24 24v40a24 24 0 0 0 24 24h16a24 24 0 0 0 24-24v-56a103.4 103.4 0 0 0-30.11-73.34M64 136a8 8 0 0 1 8 8v40a8 8 0 0 1-8 8H48a8 8 0 0 1-8-8v-48Zm152 48a8 8 0 0 1-8 8h-16a8 8 0 0 1-8-8v-40a8 8 0 0 1 8-8h24Z";
/// Gaps between the parts of a row, in DIPs, measured from the reference sheet (ink to ink, less the bearings).
const GLYPH_GAP: f32 = 7.0;
const CLOCK_GAP: f32 = 14.4;
const ICON_GAP: f32 = 3.6;
/// Gaps after the processor, the memory stick and the headphones icons: they sit a pixel or two further from their
/// readouts in the reference than the graphics card does.
const ICON_GAP_WIDE: f32 = 4.2;
const HEADPHONES_GAP: f32 = 4.2;
const READOUT_GAP: f32 = 9.8;
const TEMP_GAP: f32 = 9.7;
const RING_GAP: f32 = 6.2;
const COUNT_GAP: f32 = 11.8;
/// Room left between the readouts and the privacy dots, so they sit as far from the last readout as from the temperature.
const DOT_SLACK: f32 = 8.0;
/// Font size of the timer's label, its countdown and its clock, in DIPs (Segoe UI, measured on the reference sheet).
const LABEL_DIP: f32 = 10.5;
const COUNT_DIP: f32 = 13.3;
const TIMER_CLOCK_DIP: f32 = 13.8;
/// Size of the clock, countdown and temperature, and of the readouts, in DIPs (Segoe UI Semibold, as the reference).
const ROW_DIP: f32 = 14.0;
const READOUT_DIP: f32 = 12.0;
/// Ink of the clock, the temperature and the readouts, their icons, and the timer's state colour.
fn ink() -> Color {
    theme::ink()
}
fn readout_ink() -> Color {
    theme::ink()
}
fn icon_ink() -> Color {
    theme::ink_dim()
}
fn orange() -> Color {
    theme::warn()
}
/// The timer's label: secondary ink, as the board's "Report" caption.
fn orange_label() -> Color {
    theme::ink_dim()
}
/// Side of an AI usage ring, its stroke and the logo inside it, in DIPs.
const USAGE_DIP: f32 = 18.0;
const USAGE_STROKE_DIP: f32 = 2.4;
const USAGE_LOGO_DIP: f32 = 9.6;
/// The unfilled part of a usage ring.
fn usage_track() -> Color {
    theme::track()
}
/// Gap after a provider's readout, and after a ring with no readout, in DIPs.
const USAGE_GAP: f32 = 12.0;
/// The sample the snapshot tool draws for the AI row: every provider's ring.
const SAMPLE_RINGS: [(f64, [u8; 3], &str); 5] = [
    (73.0, [0xFF, 0x5A, 0x1F], crate::icon_data::BRAND_CLAUDE),
    (21.0, [0x00, 0xD4, 0x91], crate::icon_data::BRAND_CODEX),
    (
        52.0,
        [0x4D, 0x8B, 0xFF],
        crate::icon_data::BRAND_ANTIGRAVITY,
    ),
    (
        8.0,
        [0xCF, 0xCE, 0xCD],
        crate::icon_data::BRAND_OPENCODE,
    ),
    (
        26.0,
        [0x89, 0x57, 0xE5],
        crate::icon_data::BRAND_COPILOT,
    ),
];

/// The sample the snapshot tool draws for the sensors and timer pills, as in the reference sheet.
const SAMPLE_METRICS: Metrics = Metrics {
    cpu: 23.0,
    memory: 61.0,
    gpu: 12.0,
    down: 2_300_000.0,
    up: 0.0,
};
const SAMPLE_HEADPHONES: i32 = 80;
const SAMPLE_TIMER: &str = "24:59";
const SAMPLE_LABEL: &str = "Report";

/// What a readout row shows, gathered by the shell for one draw.
pub struct Feed {
    clock: String,
    weather: Option<WeatherForecast>,
    metrics: Metrics,
    headphones: Option<i32>,
    timer: Option<String>,
    label: Option<&'static str>,
    rings: Vec<PillRing>,
    ring_percent: bool,
}

/// The computer load sampler and the readouts' state. The counters run only while the sensors row is shown.
#[derive(Default)]
pub struct PillReadout {
    sampler: RefCell<Option<Sampler>>,
    metrics: Cell<Metrics>,
    sampled_ms: Cell<f64>,
    second: Cell<i64>,
    ai_seen: RefCell<Option<Arc<AiModel>>>,
    ai_shown: Cell<bool>,
}

/// One part of a row.
enum Piece<'a> {
    /// The weather glyph, a `GLYPH_DIP` box.
    Glyph(&'a WeatherForecast),
    /// A line of text.
    Text(FitText<'a>),
    /// An outlined icon of `path` on a `size` box in DIPs.
    Icon {
        path: &'static str,
        size: (f32, f32),
        ink: Color,
    },
    /// The timer's ring in orange.
    Ring,
    /// An AI usage ring with its logo.
    Usage(&'a PillRing),
}

/// A part and the gap after it, in DIPs.
type Row<'a> = Vec<(Piece<'a>, f32)>;

/// Text of a row in Segoe UI Semibold, the reference's face for the pill text.
fn row_text<'a>(value: &'a str, dip: f32, color: Color, cx: &dyn Canvas) -> FitText<'a> {
    FitText {
        weight: Weight::PillText,
        ..text(value, font_dip(dip), color, cx)
    }
}

fn readout<'a>(cx: &dyn Canvas, value: &'a str) -> Piece<'a> {
    Piece::Text(row_text(value, READOUT_DIP, readout_ink(), cx))
}

/// An outlined icon on a `(width, height)` DIP box.
fn icon(path: &'static str, size: (f32, f32)) -> Piece<'static> {
    Piece::Icon {
        path,
        size,
        ink: icon_ink(),
    }
}

/// A percentage with no decimals.
fn percent(value: f64) -> String {
    format!("{value:.0}%")
}

/// A byte rate as a short figure with its unit letter, as the reference shows it (`2.3M`).
fn compact_rate(bytes_per_sec: f64) -> String {
    const UNITS: [(&str, f64); 3] = [("G", 1e9), ("M", 1e6), ("K", 1e3)];
    for (unit, scale) in UNITS {
        if bytes_per_sec >= scale {
            return format!("{:.1}{unit}", bytes_per_sec / scale);
        }
    }
    format!("{bytes_per_sec:.0}B")
}

/// The folded pill's clock for `time`, in the format of the clock settings (the same as the idle clock).
#[must_use]
pub fn clock_text(time: &LocalTime) -> String {
    let cfg = crate::settings_ui::live::current();
    let seconds = if cfg.pill_clock_seconds {
        format!(":{:02}", time.second)
    } else {
        String::new()
    };
    if cfg.pill_clock_24h {
        return format!("{:02}:{:02}{seconds}", time.hour, time.minute);
    }
    let hour = match time.hour % 12 {
        0 => 12,
        h => h,
    };
    let suffix = if time.hour < 12 { " AM" } else { " PM" };
    format!("{hour}:{:02}{seconds}{suffix}", time.minute)
}

/// The temperature label of `forecast`, as the weather glance writes it.
fn temp_label(forecast: &WeatherForecast) -> String {
    format!("{}\u{b0}", forecast.temperature)
}

/// Width of one part in pixels.
fn width(cx: &dyn Canvas, piece: &Piece<'_>) -> Result<f32> {
    let s = cx.scale();
    match piece {
        Piece::Glyph(_) => Ok(GLYPH_DIP * s),
        Piece::Text(block) => cx.text_width(block),
        Piece::Icon { size, .. } => Ok(size.0 * s),
        Piece::Ring => Ok(RING_DIP * s),
        Piece::Usage(_) => Ok(USAGE_DIP * s),
    }
}

/// Width of a whole row in pixels, without the gap after its last part.
fn extent(cx: &dyn Canvas, row: &[(Piece<'_>, f32)]) -> Result<f32> {
    let mut total = 0.0;
    for (i, (piece, gap)) in row.iter().enumerate() {
        total += width(cx, piece)?;
        if i + 1 < row.len() {
            total += gap * cx.scale();
        }
    }
    Ok(total)
}

/// The area that starts `x` pixels in: the weather glyph draws `INSET_DIP` in from its area's left edge.
fn area_from(area: RectF, x: f32, scale: f32) -> RectF {
    RectF {
        left: x - INSET_DIP * scale,
        ..area
    }
}

/// An AI usage ring starting at `x` on the line `mid`: its track, its fill and the provider's logo.
fn draw_usage(cx: &dyn Canvas, ring: &PillRing, (x, mid): (f32, f32)) -> Result<()> {
    let s = cx.scale();
    let d = USAGE_DIP * s;
    let center = (x + d / 2.0, mid);
    let stroke = USAGE_STROKE_DIP * s;
    let radius = (d - stroke) / 2.0;
    cx.ring_arc((center, radius, stroke), 1.0, usage_track())?;
    if let Some(p) = ring.percent {
        let ink = Color(ring.rgb[0], ring.rgb[1], ring.rgb[2], 255);
        cx.ring_arc((center, radius, stroke), fraction(p), ink)?;
    }
    let l = USAGE_LOGO_DIP * s;
    cx.icon(
        ring.logo,
        (center.0 - l / 2.0, center.1 - l / 2.0, l, l),
        ink(),
    )
}

fn draw_piece(cx: &dyn Canvas, area: RectF, piece: &Piece<'_>, x: f32) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    match piece {
        Piece::Glyph(forecast) => weather_glance::draw_glyph(cx, area_from(area, x, s), forecast),
        Piece::Text(block) => cx.text_anchored(block, (x, mid + TEXT_DROP_DIP * s), Anchor::Left),
        Piece::Icon { path, size, ink } => {
            let (w, h) = (size.0 * s, size.1 * s);
            cx.icon(path, (x, mid - h / 2.0 + ICON_DROP_DIP * s, w, h), *ink)
        }
        Piece::Ring => {
            let d = RING_DIP * s;
            let view = Viewbox {
                canvas: (24.0, 24.0),
                dest: (x, mid - d / 2.0, d, d),
            };
            cx.icon_canvas(RING_PATH, &view, orange())
        }
        Piece::Usage(ring) => draw_usage(cx, ring, (x, mid)),
    }
}

/// Draws `row` in a line from `x`; returns where its last part starts.
fn draw_line(cx: &dyn Canvas, area: RectF, row: &[(Piece<'_>, f32)], mut x: f32) -> Result<f32> {
    let mut last = x;
    for (piece, gap) in row {
        draw_piece(cx, area, piece, x)?;
        last = x;
        x += width(cx, piece)? + gap * cx.scale();
    }
    Ok(last)
}

/// The live values a readout row is drawn from; the snapshot tool replaces some of them with its sample.
pub struct Live {
    pub clock: String,
    pub weather: Option<WeatherForecast>,
    pub headphones: Option<i32>,
    pub timer: Option<String>,
    pub rings: Vec<PillRing>,
    pub ring_percent: bool,
}

impl PillReadout {
    /// The feed for one draw. In the snapshot tool the reference's values replace the live ones.
    #[must_use]
    pub fn feed(&self, live: Live) -> Feed {
        let Live {
            clock,
            weather,
            headphones,
            timer,
            rings,
            ring_percent,
        } = live;
        if debug_samples::pill_sample().is_some() {
            let rings = sample_rings();
            return Feed {
                clock,
                weather,
                metrics: SAMPLE_METRICS,
                headphones: Some(SAMPLE_HEADPHONES),
                timer: Some(SAMPLE_TIMER.to_owned()),
                label: Some(SAMPLE_LABEL),
                rings,
                ring_percent,
            };
        }
        Feed {
            clock,
            weather,
            metrics: self.metrics.get(),
            headphones,
            timer,
            label: None,
            rings,
            ring_percent,
        }
    }

    /// Samples the computer load while the sensors row shows, once a second; the timer row only needs the new
    /// second. Returns whether there is something new to draw.
    pub fn tick(&self, shown: PillContent) -> bool {
        if debug_samples::pill_sample().is_some() {
            return false;
        }
        match shown {
            PillContent::Sensors => self.sample(now_ms()),
            PillContent::Timer => {
                *self.sampler.borrow_mut() = None;
                self.new_second()
            }
            _ => {
                *self.sampler.borrow_mut() = None;
                false
            }
        }
    }

    fn sample(&self, now: f64) -> bool {
        let mut slot = self.sampler.borrow_mut();
        let Some(sampler) = slot.as_mut() else {
            *slot = Some(Sampler::start());
            self.sampled_ms.set(now);
            return false;
        };
        if now - self.sampled_ms.get() < SAMPLE_MS {
            return false;
        }
        self.sampled_ms.set(now);
        self.metrics.set(sampler.sample());
        true
    }

    fn new_second(&self) -> bool {
        let second = now_unix_sec();
        self.second.replace(second) != second
    }

    /// Whether the AI row came on or went off since the last call, so the pill must redraw and resize.
    pub fn ai_edge(&self, shown: bool) -> bool {
        self.ai_shown.replace(shown) != shown
    }

    /// Whether `model` is not the one the AI row last saw, so the shell must draw a frame.
    pub fn ai_changed(&self, model: &Arc<AiModel>) -> bool {
        let mut seen = self.ai_seen.borrow_mut();
        let changed = seen.as_ref().is_none_or(|last| !Arc::ptr_eq(last, model));
        if changed {
            *seen = Some(Arc::clone(model));
        }
        changed
    }
}

/// Draws the row `shown` (sensors or timer) in the collapsed notch `area`; returns the temperature's left edge in
/// pixels when the row ends with one, so the privacy dot can keep clear of it. `place` is the area and the room the
/// dot takes left of the temperature (see `privacy_dot::reserved_dip`), which the sensors row leaves free.
///
/// # Errors
/// Returns the failing painter call.
pub fn draw(
    cx: &dyn Canvas,
    place: (RectF, f32),
    shown: PillContent,
    feed: &Feed,
) -> Result<Option<f32>> {
    let (area, dot_dip) = place;
    if shown == PillContent::Timer {
        return draw_timer(cx, area, feed);
    }
    if shown == PillContent::Ai {
        return draw_ai(cx, area, feed, dot_dip);
    }
    draw_sensors(cx, area, feed, dot_dip)
}

/// How many readouts the sensors row may give up, least important first (headphones, network, graphics,
/// memory), when it would not fit the pill.
const MAX_DROPPED: usize = 4;

/// The computer load row: the clock, the processor, memory, graphics and network readouts, the headphones'
/// charge, and the temperature, in one line centred in the pill. When everything does not fit between the
/// pill's insets it gives up readouts (see [`MAX_DROPPED`]) instead of spilling over the pill's ends.
fn draw_sensors(cx: &dyn Canvas, area: RectF, feed: &Feed, dot_dip: f32) -> Result<Option<f32>> {
    let mut room = (area.right - area.left) - 2.0 * INSET_DIP * cx.scale();
    if dot_dip > 0.0 && feed.weather.is_none() {
        // No temperature to keep clear of: the dot sits at the pill's right margin, over the row's end.
        room -= 2.0 * (margin_reserved_dip(dot_dip) - INSET_DIP).max(0.0) * cx.scale();
    }
    let m = feed.metrics;
    let texts = SensorTexts {
        cpu: percent(m.cpu),
        ram: percent(m.memory),
        gpu: percent(m.gpu),
        net: compact_rate(m.down),
        headphones: feed.headphones.map(|p| percent(f64::from(p))),
        temp: feed.weather.as_ref().map(temp_label),
    };
    let mut dropped = 0;
    let row = loop {
        let row = sensors_row(cx, feed, &texts, (dropped, dot_dip));
        if dropped == MAX_DROPPED || extent(cx, &row)? <= room {
            break row;
        }
        dropped += 1;
    };
    let start = f32::midpoint(area.left, area.right) - extent(cx, &row)? / 2.0;
    let last = draw_line(cx, area, &row, start)?;
    Ok(texts.temp.is_some().then_some(last))
}

/// The rings the snapshot tool draws.
fn sample_rings() -> Vec<PillRing> {
    SAMPLE_RINGS
        .iter()
        .map(|&(percent, rgb, logo)| PillRing {
            logo,
            rgb,
            percent: Some(percent),
        })
        .collect()
}

/// A ring's fill as a fraction of the circle.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a percent clamped to 0..=100 fits in f32"
)]
fn fraction(percent: f64) -> f32 {
    (percent / 100.0).clamp(0.0, 1.0) as f32
}

/// The AI usage row: the weather, the clock, one ring (with its percentage when the setting is on) per provider, and
/// the temperature, in one line centred in the pill.
fn draw_ai(cx: &dyn Canvas, area: RectF, feed: &Feed, dot_dip: f32) -> Result<Option<f32>> {
    let room = (area.right - area.left) - 2.0 * INSET_DIP * cx.scale();
    let labels: Vec<String> = feed
        .rings
        .iter()
        .map(|r| r.percent.map_or_else(|| "\u{2014}".to_owned(), percent))
        .collect();
    let temp = feed.weather.as_ref().map(temp_label);
    let fits = [(feed.ring_percent, true), (false, true), (false, false)];
    let mut row = Vec::new();
    let mut weather = false;
    for (i, &(percents, with_weather)) in fits.iter().enumerate() {
        weather = with_weather;
        let shown_temp = temp.as_deref().filter(|_| weather);
        row = ai_row(cx, feed, &labels, percents, shown_temp, dot_dip);
        if i + 1 == fits.len() || extent(cx, &row)? <= room {
            break;
        }
    }
    let start = f32::midpoint(area.left, area.right) - extent(cx, &row)? / 2.0;
    let last = draw_line(cx, area, &row, start)?;
    Ok((weather && temp.is_some()).then_some(last))
}

fn ai_row<'a>(
    cx: &dyn Canvas,
    feed: &'a Feed,
    labels: &'a [String],
    percents: bool,
    temp: Option<&'a str>,
    dot_dip: f32,
) -> Row<'a> {
    let mut row: Row<'_> = Vec::with_capacity(12);
    if let Some(forecast) = feed.weather.as_ref().filter(|_| temp.is_some()) {
        row.push((Piece::Glyph(forecast), GLYPH_GAP));
    }
    row.push((
        Piece::Text(row_text(&feed.clock, ROW_DIP, ink(), cx)),
        CLOCK_GAP,
    ));
    for (ring, label) in feed.rings.iter().zip(labels) {
        if percents {
            row.push((Piece::Usage(ring), ICON_GAP));
            row.push((readout(cx, label), USAGE_GAP));
        } else {
            row.push((Piece::Usage(ring), USAGE_GAP));
        }
    }
    if let (Some(label), Some(last)) = (temp, row.last_mut()) {
        // The privacy dot sits left of the temperature: leave its room in the gap before it.
        last.1 = TEMP_GAP.max(dot_dip + DOT_SLACK);
        row.push((Piece::Text(row_text(label, ROW_DIP, ink(), cx)), 0.0));
    }
    row
}

/// The readout strings of one sensors row.
struct SensorTexts {
    cpu: String,
    ram: String,
    gpu: String,
    net: String,
    headphones: Option<String>,
    temp: Option<String>,
}

/// The sensors row with its `dropped` least important readouts left out.
fn sensors_row<'a>(
    cx: &dyn Canvas,
    feed: &'a Feed,
    t: &'a SensorTexts,
    fit: (usize, f32),
) -> Row<'a> {
    let (dropped, dot_dip) = fit;
    // The privacy dot is drawn after the row, left of the temperature: leave its room in the gap before it.
    let temp_gap = TEMP_GAP.max(dot_dip + DOT_SLACK);
    let headphones = t.headphones.as_ref().filter(|_| dropped < 1);
    let mut row: Row<'_> = Vec::with_capacity(16);
    if let Some(forecast) = &feed.weather {
        row.push((Piece::Glyph(forecast), GLYPH_GAP));
    }
    row.push((
        Piece::Text(row_text(&feed.clock, ROW_DIP, ink(), cx)),
        CLOCK_GAP,
    ));
    row.push((icon(CPU_PATH, (11.4, 11.4)), ICON_GAP_WIDE));
    row.push((readout(cx, &t.cpu), READOUT_GAP));
    if dropped < 4 {
        row.push((icon(RAM_PATH, (11.4, 8.0)), ICON_GAP_WIDE));
        row.push((readout(cx, &t.ram), READOUT_GAP));
    }
    if dropped < 3 {
        row.push((icon(GPU_PATH, (11.4, 10.3)), ICON_GAP));
        row.push((readout(cx, &t.gpu), 8.6));
    }
    if dropped < 2 {
        row.push((icon(NET_PATH, (8.0, 9.1)), 6.8));
        let after_net = if headphones.is_some() { 8.0 } else { temp_gap };
        row.push((readout(cx, &t.net), after_net));
    }
    if let Some(battery) = headphones {
        row.push((icon(HEADPHONES_PATH, (11.4, 11.4)), HEADPHONES_GAP));
        row.push((readout(cx, battery), temp_gap));
    }
    if let (Some(label), Some(last)) = (&t.temp, row.last_mut()) {
        // Whichever readout ends the row (readouts may have been dropped), keep the dot's room before the temperature.
        last.1 = last.1.max(temp_gap);
        row.push((Piece::Text(row_text(label, ROW_DIP, ink(), cx)), 0.0));
    }
    row
}

/// The timer row: the weather at the left end, the temperature at the right, and between them the label (when
/// the timer has one), the ring, the countdown and the clock, centred in the pill.
fn draw_timer(cx: &dyn Canvas, area: RectF, feed: &Feed) -> Result<Option<f32>> {
    if let Some(f) = &feed.weather {
        weather_glance::draw_glyph(cx, area, f)?;
    }
    let temp_left = feed
        .weather
        .as_ref()
        .map(|f| draw_temp(cx, area, f))
        .transpose()?;
    let mut row: Row<'_> = Vec::with_capacity(4);
    if let Some(label) = feed.label {
        row.push((
            Piece::Text(FitText {
                weight: Weight::Regular,
                ..text(label, font_dip(LABEL_DIP), orange_label(), cx)
            }),
            RING_GAP,
        ));
    }
    let countdown = feed.timer.as_deref().unwrap_or_default();
    row.push((Piece::Ring, RING_GAP));
    row.push((
        Piece::Text(row_text(countdown, COUNT_DIP, orange(), cx)),
        COUNT_GAP,
    ));
    row.push((
        Piece::Text(row_text(&feed.clock, TIMER_CLOCK_DIP, ink(), cx)),
        0.0,
    ));
    let start = f32::midpoint(area.left, area.right) - extent(cx, &row)? / 2.0
        + TIMER_SHIFT_DIP * cx.scale();
    draw_line(cx, area, &row, start)?;
    Ok(temp_left)
}

/// The temperature at the right end of the pill, in the row's face; returns its left edge in pixels.
fn draw_temp(cx: &dyn Canvas, area: RectF, forecast: &WeatherForecast) -> Result<f32> {
    let label = temp_label(forecast);
    let block = row_text(&label, ROW_DIP, ink(), cx);
    let right = right_edge(area, cx.scale());
    cx.text_anchored(
        &block,
        (right, mid_y(area) + TEXT_DROP_DIP * cx.scale()),
        Anchor::Right,
    )?;
    Ok(right - cx.text_width(&block)?)
}

#[cfg(test)]
mod tests {
    use super::{compact_rate, percent};

    #[test]
    fn rates_read_as_a_figure_with_a_unit_letter() {
        assert_eq!(compact_rate(2_300_000.0), "2.3M");
        assert_eq!(compact_rate(1_500.0), "1.5K");
        assert_eq!(compact_rate(512.0), "512B");
    }

    #[test]
    fn percentages_round_to_whole_numbers() {
        assert_eq!(percent(22.6), "23%");
        assert_eq!(percent(61.0), "61%");
    }
}
