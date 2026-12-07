//! The calendar strip of the media page's expanded widget (C# `CalendarPresenter`): eleven days in a row with the
//! centred day in a white disc. The wheel moves the strip one day per detent. The strip and the disc glide with their
//! own motions, and the day names and numbers follow the wall clock.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Result};
use std::cell::{Cell, RefCell};

use vnotch_core::foundation::controls::{
    CALENDAR_CELL_WIDTH, CALENDAR_HIGHLIGHT_DIAMETER, CALENDAR_TOTAL_DAYS,
    calendar_compute_scroll_step, calendar_highlight_x_for_index, calendar_strip_x_for_index,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

#[cfg(windows)]
use super::shell::{NotchSpace, text};
use crate::calendar::{add_days, weekday};
use crate::draw::{Anchor, Color, LocalTime};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::easing::{Ease, Motion, keyframes, now_ms};
use crate::i18n;
use crate::theme;

/// The centred day's index; today sits in the middle (C# `CalendarScrollMath.TodayIndex`).
const TODAY: i32 = CALENDAR_TOTAL_DAYS / 2;
/// Top-left corner of the strip's clip on the Media page, in DIPs from the notch's top-left.
const ORIGIN: (f32, f32) = (358.4, 60.3);
/// Width and height of the window the strip shows through, in DIPs (C# `CalendarStripClip`, 95 x 48).
const CLIP: (f32, f32) = (95.0, 48.0);
/// Day cell width in DIPs.
const CELL: f32 = CALENDAR_CELL_WIDTH as f32;
/// Centre height of the day names and of the disc, measured from the clip's top, in DIPs.
const NAME_Y: f32 = 6.0;
const DISC_Y: f32 = 28.0;
/// Shortest time between two wheel steps, in ms (C# `HandleMouseWheel`, 70 ms).
const STEP_GAP_MS: f64 = 70.0;
/// Glide back to today after the notch collapses, in ms (C# `ResetCalendarScroll`).
const RESET_MS: f64 = 300.0;
/// Curve of every glide (C# `_easeExpOut6`).
const GLIDE: Ease = Ease::ExpOut(6.0);
/// Curve of the disc's squash (C# `_easeSineInOut`).
const SQUASH: Ease = Ease::SineInOut;
/// Colour of the day names (C# `SmallText` brush, approximated).
const NAME: Color = theme::INK_DIM;
/// The centred day's number (C# `BrushBlack`).
const BLACK: Color = Color(0, 0, 0, 255);

/// The strip at one moment, for a page drawn with Slint (the Direct2D [`CalendarStrip::draw`] draws the same numbers).
#[derive(Debug, Clone, Copy)]
pub(crate) struct StripView {
    /// The strip's offset in the clip, in DIPs.
    pub strip: f32,
    /// The disc's left edge in the clip (strip offset included), in DIPs.
    pub disc: f32,
    /// The disc's squash scale `(x, y)`.
    pub squash: (f32, f32),
    /// The centred day's index.
    pub center: i32,
    /// Whether a glide or the squash still runs.
    pub animating: bool,
}

/// Number of days the strip holds.
pub(crate) const DAYS: i32 = CALENDAR_TOTAL_DAYS;
/// The centred day's index while the strip rests on today.
pub(crate) const TODAY_INDEX: i32 = TODAY;

/// `time` moved by `days`, keeping its clock.
pub(crate) fn shifted(time: &LocalTime, days: i32) -> LocalTime {
    let (year, month, day) = add_days(time.year, time.month, time.day, days);
    LocalTime {
        day,
        month,
        year,
        ..*time
    }
}

/// Left edge of cell `index` in clip DIPs, when the cell shows through the clip at all.
fn visible_cell(strip: f32, index: i32) -> Option<f32> {
    let left = strip + index as f32 * CELL;
    (left + CELL > 0.0 && left < CLIP.0).then_some(left)
}

/// The strip's wheel and glide state.
pub struct CalendarStrip {
    /// The centred day's index (C# `_currentCalendarCenterIdx`).
    center: Cell<i32>,
    /// Wheel delta not yet a whole detent (C# `_calendarScrollAccumulator`).
    accumulator: Cell<f64>,
    /// Time of the last step applied, in ms (C# `_lastCalendarScrollTimeUtc`).
    last_step_ms: Cell<f64>,
    /// Strip offset the last glide ends at (C# `_calendarScrollX`).
    strip_target: Cell<f64>,
    /// Strip offset in DIPs.
    strip: RefCell<Motion>,
    /// Disc offset in DIPs.
    disc: RefCell<Motion>,
    /// Start and length in ms of the disc's squash after a step.
    pulse: Cell<Option<(f64, f64)>>,
}

impl Default for CalendarStrip {
    fn default() -> Self {
        Self::new()
    }
}

impl CalendarStrip {
    /// The strip centred on today, at rest.
    #[must_use]
    pub fn new() -> Self {
        let strip = calendar_strip_x_for_index(TODAY);
        Self {
            center: Cell::new(TODAY),
            accumulator: Cell::new(0.0),
            last_step_ms: Cell::new(f64::NEG_INFINITY),
            strip_target: Cell::new(strip),
            strip: RefCell::new(Motion::at(strip)),
            disc: RefCell::new(Motion::at(calendar_highlight_x_for_index(TODAY))),
            pulse: Cell::new(None),
        }
    }

    /// The date of the centred day, which the title shows (C# `ApplyCalendarCenterVisualState`).
    #[must_use]
    pub fn highlighted(&self, time: &LocalTime) -> LocalTime {
        shifted(time, self.center.get() - TODAY)
    }

    /// Whether a glide or the disc's squash still runs at `now` (ms).
    #[must_use]
    pub fn animating(&self, now: f64) -> bool {
        !self.strip.borrow().done(now)
            || !self.disc.borrow().done(now)
            || self.pulse.get().is_some_and(|(start, ms)| now - start < ms)
    }

    /// A wheel of `delta` (120 per detent) at `now` ms. Returns whether the strip moved, so the notch repaints.
    pub fn wheel(&self, delta: i32, now: f64) -> bool {
        let step = calendar_compute_scroll_step(self.accumulator.get(), delta, self.center.get());
        self.accumulator.set(step.remaining);
        if step.step_count == 0 || now - self.last_step_ms.get() < STEP_GAP_MS {
            return false;
        }
        self.last_step_ms.set(now);
        if step.new_idx == step.old_idx {
            return false;
        }
        let moved = (step.new_idx - step.old_idx).abs();
        let ms = f64::from(180 + moved * 60).clamp(180.0, 360.0);
        self.glide(step.new_idx, now, (ms, true));
        true
    }

    /// Glides back to today once the notch collapses (C# `ResetCalendarScroll`).
    pub fn reset(&self, now: f64) {
        self.center.set(TODAY);
        if (self.strip_target.get() - calendar_strip_x_for_index(TODAY)).abs() < 0.1 {
            return;
        }
        self.accumulator.set(0.0);
        self.glide(TODAY, now, (RESET_MS, false));
    }

    /// Moves the strip and the disc to centre `idx` over `timing` (ms, and whether the disc squashes on the way).
    fn glide(&self, idx: i32, now: f64, (ms, pulse): (f64, bool)) {
        let strip = calendar_strip_x_for_index(idx);
        self.center.set(idx);
        self.strip_target.set(strip);
        self.strip.borrow_mut().retarget(now, strip, (ms, GLIDE));
        self.disc
            .borrow_mut()
            .retarget(now, calendar_highlight_x_for_index(idx), (ms, GLIDE));
        self.pulse.set(pulse.then_some((now, ms)));
    }

    /// The strip, the disc and the squash at `now`.
    pub(crate) fn view(&self, now: f64) -> StripView {
        let strip = self.strip_at(now);
        let (sx, sy) = self.squash(now);
        StripView {
            strip,
            disc: strip + self.disc.borrow().value(now) as f32,
            squash: (sx as f32, sy as f32),
            center: self.center.get(),
            animating: self.animating(now),
        }
    }

    /// The strip offset in DIPs at `now`.
    fn strip_at(&self, now: f64) -> f32 {
        self.strip.borrow().value(now) as f32
    }

    /// The disc's scale `(x, y)` at `now` (C# `squashX` and `squashY` keyframes).
    fn squash(&self, now: f64) -> (f64, f64) {
        let Some((start, ms)) = self.pulse.get() else {
            return (1.0, 1.0);
        };
        let (first, mid, last) = (0.28 * ms, 0.62 * ms, ms);
        let scale_x = [
            (first, 1.085, SQUASH),
            (mid, 0.975, SQUASH),
            (last, 1.0, SQUASH),
        ];
        let scale_y = [
            (first, 0.93, SQUASH),
            (mid, 1.02, SQUASH),
            (last, 1.0, SQUASH),
        ];
        (
            keyframes(1.0, &scale_x, now - start),
            keyframes(1.0, &scale_y, now - start),
        )
    }

    #[cfg(windows)]
    /// Draws the strip through its clip on the Media page, for the wall-clock date `time`.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` or brush call.
    pub fn draw(&self, cx: &DrawCx<'_>, space: &NotchSpace, time: &LocalTime) -> Result<()> {
        let now = now_ms();
        let clip = D2D_RECT_F {
            left: space.x(ORIGIN.0),
            top: space.y(ORIGIN.1),
            right: space.x(ORIGIN.0 + CLIP.0),
            bottom: space.y(ORIGIN.1 + CLIP.1),
        };
        cx.clipped(clip, || {
            self.draw_names(cx, space, time)?;
            self.draw_disc(cx, space, now)?;
            self.draw_numbers(cx, space, time)
        })
    }

    #[cfg(windows)]
    /// The day names above the disc, one per visible cell.
    fn draw_names(&self, cx: &DrawCx<'_>, space: &NotchSpace, time: &LocalTime) -> Result<()> {
        let strip = self.strip_at(now_ms());
        let culture = i18n::culture();
        for index in 0..CALENDAR_TOTAL_DAYS {
            let Some(left) = visible_cell(strip, index) else {
                continue;
            };
            let day = shifted(time, index - TODAY);
            let name =
                crate::draw::weekday_abbreviation(&culture, weekday(day.year, day.month, day.day));
            let label = text(&name, 9.0, NAME, cx);
            let x = ORIGIN.0 + left + CELL / 2.0;
            cx.text_anchored(
                &label,
                (space.x(x), space.y(ORIGIN.1 + NAME_Y)),
                Anchor::Center,
            )?;
        }
        Ok(())
    }

    #[cfg(windows)]
    /// The white disc behind the centred day, squashed while it glides.
    fn draw_disc(&self, cx: &DrawCx<'_>, space: &NotchSpace, now: f64) -> Result<()> {
        let disc_x = self.strip_at(now) + self.disc.borrow().value(now) as f32;
        let (sx, sy) = self.squash(now);
        let radius = CALENDAR_HIGHLIGHT_DIAMETER as f32 / 2.0;
        let center = (
            space.x(ORIGIN.0 + disc_x + radius),
            space.y(ORIGIN.1 + DISC_Y),
        );
        let radii = (radius * sx as f32 * cx.scale, radius * sy as f32 * cx.scale);
        cx.ellipse(center, radii, Color::WHITE)
    }

    #[cfg(windows)]
    /// The day numbers on the disc; the centred one is black.
    fn draw_numbers(&self, cx: &DrawCx<'_>, space: &NotchSpace, time: &LocalTime) -> Result<()> {
        let strip = self.strip_at(now_ms());
        let center = self.center.get();
        for index in 0..CALENDAR_TOTAL_DAYS {
            let Some(left) = visible_cell(strip, index) else {
                continue;
            };
            let number = shifted(time, index - TODAY).day.to_string();
            let color = if index == center { BLACK } else { Color::WHITE };
            let label = text(&number, 11.0, color, cx);
            let x = ORIGIN.0 + left + CELL / 2.0;
            cx.text_anchored(
                &label,
                (space.x(x), space.y(ORIGIN.1 + DISC_Y)),
                Anchor::Center,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_detent_moves_one_day_and_steps_inside_the_gap_wait() {
        let strip = CalendarStrip::new();
        assert!(strip.wheel(-120, 1_000.0));
        assert_eq!(strip.center.get(), TODAY + 1);
        assert!(!strip.wheel(-120, 1_030.0));
        assert_eq!(strip.center.get(), TODAY + 1);
        assert!(strip.wheel(-120, 1_100.0));
        assert_eq!(strip.center.get(), TODAY + 2);
    }

    #[test]
    fn reset_glides_home_only_when_away() {
        let strip = CalendarStrip::new();
        strip.reset(0.0);
        assert!(!strip.animating(0.0));
        strip.wheel(120, 1_000.0);
        strip.reset(1_500.0);
        assert_eq!(strip.center.get(), TODAY);
        assert!(strip.animating(1_500.0));
        assert!(!strip.animating(1_500.0 + RESET_MS));
    }
}
