//! The widget slot of the Media page: which widget the `ExpandedWidget` setting selects, the clock faces' geometry as
//! SVG path data for Slint, and the month label's roll.

use std::fmt::Write as _;

use vnotch_core::foundation::controls::{
    ClockTickSegment, WordClockInput, analog_clock_calculate_face_radius,
    analog_clock_compute_hand_angles, analog_clock_compute_ticks, word_clock_format_time,
};

use crate::anim::cubic_bezier;
use crate::draw::LocalTime;
use crate::i18n;

/// Side of the widget square, in DIPs.
pub(super) const SQUARE: f32 = 92.0;
/// Centre of the widget square on the page: the 130 DIP slot's middle (x 339..469), at the content top (44).
pub(super) const WIDGET_CENTER: (f32, f32) = (404.0, 90.0);
/// The widget square, `(left, top, side)`.
pub(super) const WIDGET_BOX: (f32, f32, f32) = (
    WIDGET_CENTER.0 - SQUARE / 2.0,
    WIDGET_CENTER.1 - SQUARE / 2.0,
    SQUARE,
);
/// The calendar and digital clock card, `(left, top, width, height)`.
pub(super) const CALENDAR_CARD: (f32, f32, f32, f32) = (339.0, 44.0, 130.0, 92.0);
/// Left edge and width of the system monitor and AI usage column (the card's own edges).
pub(super) const STAT_COLUMN: (f32, f32) = (CALENDAR_CARD.0, CALENDAR_CARD.2);

/// The widget in the Media page's slot: the C# `ExpandedWidget` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Slot {
    /// The day strip (and any name C# does not know).
    Calendar,
    /// The clock face the Clock page style selects; a tap opens the Timer page.
    Clock,
    /// The word clock.
    WordClock,
    /// The digital clock.
    DigitalClock,
    /// The weather (`slots.rs`); the analog face shows while no weather feed runs.
    Weather,
    /// The system monitor (`slots.rs`).
    SysMon,
    /// The AI usage stat (`slots.rs`).
    AiUsage,
    /// No widget.
    Hidden,
}

impl Slot {
    /// The slot named by the `ExpandedWidget` setting.
    pub(super) fn of(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "clock" => Self::Clock,
            "wordclock" => Self::WordClock,
            "digitalclock" => Self::DigitalClock,
            "weather" => Self::Weather,
            "sysmon" => Self::SysMon,
            "aiusage" => Self::AiUsage,
            "none" => Self::Hidden,
            _ => Self::Calendar,
        }
    }

    /// The face a plain `clock` slot draws: it follows the Clock page style.
    pub(super) fn clock_face(style: &str) -> Self {
        match style.to_ascii_lowercase().as_str() {
            "digital" => Self::DigitalClock,
            "wordclock" => Self::WordClock,
            _ => Self::Clock,
        }
    }

    /// The widget's pointer box `(left, top, width, height)`; `None` when nothing is shown. `clock_face` is the face
    /// a plain `clock` slot follows.
    pub(super) fn area(self, clock_face: Self) -> Option<(f32, f32, f32, f32)> {
        match self {
            Self::Hidden => None,
            Self::Calendar | Self::DigitalClock => Some(CALENDAR_CARD),
            Self::Clock if clock_face == Self::DigitalClock => Some(CALENDAR_CARD),
            Self::SysMon | Self::AiUsage => {
                Some((STAT_COLUMN.0, WIDGET_BOX.1, STAT_COLUMN.1, SQUARE))
            }
            _ => Some((WIDGET_BOX.0, WIDGET_BOX.1, SQUARE, SQUARE)),
        }
    }

    /// Whether a rounded card sits behind the widget (the system monitor and AI usage keep the panel's black).
    pub(super) const fn card(self) -> bool {
        !matches!(self, Self::SysMon | Self::AiUsage | Self::Hidden)
    }

    /// Whether the month label shows: only above the calendar strip (the digital card has its own date line).
    pub(super) const fn month(self) -> bool {
        matches!(self, Self::Calendar)
    }

    /// The `slot` string the Slint page switches on, given the face the `clock` slot follows.
    pub(super) const fn kind(self, clock_face: Self) -> &'static str {
        match self {
            Self::Calendar => "calendar",
            Self::Clock => match clock_face {
                Self::WordClock => "word",
                Self::DigitalClock => "digital",
                _ => "analog",
            },
            Self::WordClock => "word",
            Self::DigitalClock => "digital",
            Self::Weather => "analog",
            Self::SysMon => "sysmon",
            Self::AiUsage => "aiusage",
            Self::Hidden => "none",
        }
    }
}

/// The analog face's geometry, in the widget square's own coordinates, and its static parts as path data.
pub(super) struct Analog {
    pub(super) ticks_major: String,
    pub(super) ticks_minor: String,
    pub(super) markers: String,
    pub(super) marker_width: f32,
    pub(super) radius: f32,
    pub(super) hub: f32,
}

const FACE_PADDING: f32 = 4.0;
const CENTER: f32 = SQUARE / 2.0;

/// `x y` of the point `distance` from the face centre at `degrees` clockwise from 12 o'clock.
fn polar(degrees: f32, distance: f32) -> (f32, f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (CENTER + sin * distance, CENTER - cos * distance)
}

/// `M x1 y1 L x2 y2 ` appended to `out`.
fn segment(out: &mut String, a: (f32, f32), b: (f32, f32)) {
    let _ = write!(out, "M{:.2} {:.2} L{:.2} {:.2} ", a.0, a.1, b.0, b.1);
}

impl Analog {
    /// The face of the 92 DIP square.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::too_many_lines,
        reason = "tick coordinates are a few dozen DIPs, so f64 to f32 loses nothing visible; the face is built in one pass"
    )]
    pub(super) fn new() -> Self {
        let radius = analog_clock_calculate_face_radius(
            f64::from(SQUARE),
            f64::from(SQUARE),
            f64::from(FACE_PADDING),
        ) as f32;
        let (mut major, mut minor) = (String::new(), String::new());
        let mut segments = [ClockTickSegment::default(); 60];
        if let Ok(count) = analog_clock_compute_ticks(
            f64::from(CENTER),
            f64::from(CENTER),
            f64::from(radius),
            &mut segments,
        ) {
            for seg in &segments[..count] {
                let target = if seg.is_major { &mut major } else { &mut minor };
                segment(
                    target,
                    (seg.x1 as f32, seg.y1 as f32),
                    (seg.x2 as f32, seg.y2 as f32),
                );
            }
        }
        // Hour markers are rounded bars: a round-capped line shortened by half the thickness at each end. The 3 o'clock
        // marker gives way to the date.
        let thickness = 2.0_f32.max(radius * 0.075);
        let length = radius * 0.18;
        let centre = radius * 0.70;
        let mut markers = String::new();
        for hour in (0..12_i16).filter(|h| *h != 3) {
            let degrees = f32::from(hour) * 30.0;
            segment(
                &mut markers,
                polar(degrees, centre - length / 2.0 + thickness / 2.0),
                polar(degrees, centre + length / 2.0 - thickness / 2.0),
            );
        }
        Self {
            ticks_major: major,
            ticks_minor: minor,
            markers,
            marker_width: thickness,
            radius,
            hub: 2.5_f32.max(radius * 0.06),
        }
    }

    /// The date's centre in the square: right of the hub.
    pub(super) fn date_at(&self) -> (f32, f32) {
        (CENTER + self.radius * 0.56, CENTER)
    }

    /// The date's font size.
    pub(super) fn date_size(&self) -> f32 {
        self.radius * 0.30
    }

    /// The hour, minute and second hands for `time`: path data and thickness of each.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "hand angles are degrees below 360: f64 to f32 loses nothing visible"
    )]
    pub(super) fn hands(&self, time: &LocalTime) -> [(String, f32); 3] {
        let (hour, minute, second) =
            analog_clock_compute_hand_angles(time.hour, time.minute, time.second, time.millisecond);
        let r = self.radius;
        let hand = |degrees: f64, length: f32, tail: f32, min_thickness: f32, thickness: f32| {
            let t = min_thickness.max(r * thickness);
            let mut path = String::new();
            let degrees = degrees as f32;
            segment(
                &mut path,
                polar(degrees, r * length - t / 2.0),
                polar(degrees, -(r * tail - t / 2.0)),
            );
            (path, t)
        };
        [
            hand(hour, 0.52, 0.11, 2.5, 0.085),
            hand(minute, 0.74, 0.13, 2.0, 0.065),
            hand(second, 0.82, 0.22, 1.2, 0.022),
        ]
    }
}

/// `HH:mm` of `time`, the digital clock's text.
pub(super) fn digital_text(time: &LocalTime) -> String {
    format!("{:02}:{:02}", time.hour, time.minute)
}

/// The word clock's text for `time` in the active language.
pub(super) fn word_text(time: &LocalTime) -> String {
    let lang = i18n::language();
    let prefix = i18n::tr("wordClock.prefix");
    let oclock = if time.minute == 0 {
        i18n::tr("wordClock.oclock")
    } else {
        String::new()
    };
    word_clock_format_time(&WordClockInput {
        lang: &lang,
        hour24: time.hour,
        minute: time.minute,
        prefix: &prefix,
        oclock: &oclock,
    })
}

/// The month label's roll (`NumberFlow` over letters): a 320 ms eased crossfade from the old text to the new one.
#[derive(Default)]
pub(super) struct MonthRoll {
    current: String,
    previous: String,
    started: Option<f64>,
}

/// `_easeUiOut` curve, shortened from the C# 500 ms (`_dur500`) so a month change does not drag.
const ROLL_MS: f64 = 320.0;
const ROLL_EASE: [f64; 4] = [0.23, 1.0, 0.32, 1.0];

impl MonthRoll {
    /// Shows `text` at `now` (ms): the first text appears as it is, a later one rolls from the previous.
    /// Returns `(from, to, mix)` with `mix` the share of `to`, and whether the roll still runs.
    pub(super) fn step(&mut self, text: &str, now: f64) -> (&str, &str, f32, bool) {
        if self.current != text {
            if !self.current.is_empty() {
                self.previous = std::mem::take(&mut self.current);
                self.started = Some(now);
            }
            text.clone_into(&mut self.current);
        }
        let progress = self
            .started
            .map(|at| now - at)
            .filter(|elapsed| *elapsed < ROLL_MS)
            .map(|elapsed| cubic_bezier(ROLL_EASE, elapsed / ROLL_MS));
        match progress {
            Some(p) if !self.previous.is_empty() => (
                self.previous.as_str(),
                self.current.as_str(),
                p as f32,
                true,
            ),
            _ => {
                self.previous.clear();
                self.started = None;
                ("", self.current.as_str(), 1.0, false)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_names_match_the_setting() {
        assert_eq!(Slot::of("Clock"), Slot::Clock);
        assert_eq!(Slot::of("wordclock"), Slot::WordClock);
        assert_eq!(Slot::of("anything else"), Slot::Calendar);
        assert!(!Slot::of("sysmon").card());
        assert!(Slot::of("weather").card() && !Slot::of("weather").month());
        assert_eq!(Slot::Clock.kind(Slot::DigitalClock), "digital");
        assert_eq!(Slot::Weather.kind(Slot::WordClock), "analog");
    }

    #[test]
    fn analog_face_has_sixty_ticks_and_eleven_markers() {
        let face = Analog::new();
        assert_eq!(face.ticks_major.matches('M').count(), 12);
        assert_eq!(face.ticks_minor.matches('M').count(), 48);
        assert_eq!(face.markers.matches('M').count(), 11);
        assert!((face.radius - 42.0).abs() < 1e-4);
    }

    #[test]
    fn month_rolls_only_after_the_first_text() {
        let mut roll = MonthRoll::default();
        let (from, to, mix, running) = roll.step("Dec", 0.0);
        assert_eq!((from, to, mix, running), ("", "Dec", 1.0, false));
        let (from, to, _, running) = roll.step("Jan", 100.0);
        assert_eq!((from, to, running), ("Dec", "Jan", true));
        let (from, to, mix, running) = roll.step("Jan", 700.0);
        assert_eq!((from, to, mix, running), ("", "Jan", 1.0, false));
    }
}
