//! The collapsed pill's meeting glance: while a call app uses the microphone, the pill shows the call time and a
//! microphone button that mutes or unmutes the default input.
//!
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use super::canvas::shim::{RectF, Result};
use super::battery_status::stroke_rounded_rect;
use super::canvas::{Canvas, text};
use super::pill_width::PillContent;
use vnotch_core::meeting::MeetingClock;

use crate::draw::{Anchor, Color, FitText, Weight};
use crate::{debug_samples, theme};

thread_local! {
    static RUN: RefCell<Run> = const { RefCell::new(Run { clock: MeetingClock::new(), elapsed_ms: 0 }) };
}

#[derive(Default)]
struct Run {
    clock: MeetingClock,
    elapsed_ms: i64,
}

/// The default input's mute state, refreshed when a call starts and toggled by the mic button.
static MUTED: AtomicBool = AtomicBool::new(false);

const MIC_X: f32 = 24.0;
const TEXT_X: f32 = 44.0;
const DISC_RADIUS: f32 = 11.0;
const RIGHT_INSET: f32 = MIC_X - DISC_RADIUS;
const HIT_RADIUS: f32 = 12.0;
const STROKE: f32 = 1.14;

/// Whether the snapshot tool asks for the meeting sample.
fn sample() -> bool {
    debug_samples::pill_sample() == Some(PillContent::Meeting)
}

/// Feeds the latest detection state; starts the mute check when a call starts.
pub fn update(in_call: bool, now_ms: f64) {
    if sample() {
        RUN.with(|run| run.borrow_mut().elapsed_ms = 7_000);
        return;
    }
    let started = RUN.with(|run| {
        let mut run = run.borrow_mut();
        let was = run.clock.is_active();
        run.elapsed_ms = run.clock.update(in_call, now_ms.round() as i64).unwrap_or(0);
        !was && run.clock.is_active()
    });
    if started {
        refresh_mute();
    }
}

/// Whether a call is on (or the snapshot sample asks for the meeting pill).
#[must_use]
pub fn active() -> bool {
    sample()
        || RUN.with(|run| {
            let run = run.borrow();
            run.clock.is_active()
        })
}

/// Elapsed call time in milliseconds.
#[must_use]
pub fn elapsed_ms() -> i64 {
    if sample() { 7_000 } else { RUN.with(|run| run.borrow().elapsed_ms) }
}

/// Whether the mic button is muted.
#[must_use]
pub fn muted() -> bool {
    MUTED.load(Ordering::Acquire)
}

#[cfg(windows)]
fn refresh_mute() {
    use vnotch_rust::sys::m07::mixer::capture_mute_get;
    std::thread::spawn(|| {
        if let Ok(muted) = capture_mute_get()
            && MUTED.swap(muted, Ordering::AcqRel) != muted
        {
            crate::notch::wake();
        }
    });
}

#[cfg(not(windows))]
fn refresh_mute() {}

#[cfg(windows)]
fn toggle_mute() {
    use vnotch_rust::sys::m07::mixer::{capture_mute_get, capture_mute_set};
    std::thread::spawn(|| {
        let current = capture_mute_get().unwrap_or_else(|_| MUTED.load(Ordering::Acquire));
        let next = !current;
        if capture_mute_set(next).is_ok() {
            MUTED.store(next, Ordering::Release);
            crate::notch::wake();
            crate::log::info("PILL", &format!("meeting mute -> {next}"));
        }
    });
}

#[cfg(not(windows))]
fn toggle_mute() {}

/// Handles a press at `(x, y)` in a pill of `size` (DIPs): the mic disc toggles the input mute. Returns whether it
/// hit.
pub fn click_mute(x: f32, y: f32, size: (f32, f32)) -> bool {
    if !active() {
        return false;
    }
    let center = (MIC_X, size.1 / 2.0);
    if (x - center.0).hypot(y - center.1) <= HIT_RADIUS {
        toggle_mute();
        true
    } else {
        false
    }
}

/// "00:07", or "1:02:03" past an hour.
fn format_elapsed(ms: i64) -> String {
    let secs = u64::try_from(ms.max(0)).unwrap_or(0) / 1000;
    let (hours, minutes, seconds) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// Width of the folded pill for the meeting glance: the mic disc, the call time and symmetric insets, capped at
/// the room the time has at the resting width.
///
/// # Errors
/// Returns the failing text measurement.
pub fn width(cx: &dyn Canvas) -> Result<f32> {
    if !active() {
        return Ok(0.0);
    }
    let resting_width = PillContent::Meeting.width_dip() as f32;
    let elapsed = format_elapsed(elapsed_ms());
    let stable = super::pill_layout::stable(&elapsed);
    let size = super::pill_layout::font_dip(super::pill_layout::PRIMARY_DIP);
    let block = FitText {
        weight: Weight::PillText,
        ..text(&stable, size, theme::ink(), cx)
    };
    let text_w = cx.text_width(&block)? / cx.scale();
    let room = resting_width - TEXT_X - RIGHT_INSET;
    Ok(TEXT_X + text_w.min(room) + RIGHT_INSET)
}

/// Draws the meeting glance over the whole collapsed notch `area`: a mic disc (crossed when muted) and the call time.
///
/// # Errors
/// Returns the failing painter call.
pub fn draw_meeting_glance(cx: &dyn Canvas, area: RectF, _still: bool) -> Result<()> {
    if !active() {
        return Ok(());
    }
    let scale = cx.scale();
    let left = area.left;
    let top = area.top;
    let width = (area.right - area.left) / scale;
    let height = (area.bottom - area.top) / scale;
    let mid = height / 2.0;
    let at = |(x, y): (f32, f32)| (left + x * scale, top + y * scale);
    let disc = at((MIC_X, mid));
    cx.circle(disc, DISC_RADIUS * scale, theme::surface_2())?;
    let mic = if muted() { theme::danger() } else { theme::ink() };
    let (left_cap, top_cap, cap_w, cap_h) = (MIC_X - 2.6, mid - 5.2, 5.2, 9.2);
    let center_px = at((left_cap, top_cap));
    stroke_rounded_rect(
        cx,
        (center_px.0, center_px.1, cap_w * scale, cap_h * scale),
        cap_w * scale / 2.0,
        (STROKE * scale, mic),
    )?;
    let arc = |i: u32| {
        let angle = std::f32::consts::PI * i as f32 / 8.0;
        (MIC_X + 4.6 * angle.cos(), mid - 1.2 + 4.6 * angle.sin())
    };
    for i in 1..=8 {
        cx.line(at(arc(i - 1)), at(arc(i)), crate::draw::Stroke { width: STROKE * scale, color: mic })?;
    }
    cx.line(
        at((MIC_X, mid + 3.4)),
        at((MIC_X, mid + 6.9)),
        crate::draw::Stroke { width: STROKE * scale, color: mic },
    )?;
    if muted() {
        let (x, y) = at((MIC_X, mid));
        let half = 6.0 * scale;
        let stroke = crate::draw::Stroke { width: STROKE * scale, color: mic };
        cx.line((x - half, y - half), (x + half, y + half), stroke)?;
        cx.line((x + half, y - half), (x - half, y + half), stroke)?;
    }
    let elapsed = format_elapsed(elapsed_ms());
    let ink: Color = theme::ink();
    let size = super::pill_layout::font_dip(super::pill_layout::PRIMARY_DIP);
    let block = FitText {
        weight: Weight::PillText,
        ..text(&elapsed, size, ink, cx)
    };
    let max_room = width - TEXT_X - RIGHT_INSET;
    if cx.text_width(&block).is_ok_and(|w| w / scale <= max_room) {
        cx.text_anchored(&block, at((TEXT_X, mid)), Anchor::Left)?;
    } else {
        let short = format_elapsed(elapsed_ms() % 3_600_000);
        let block = FitText {
            weight: Weight::PillText,
            ..text(&short, size, ink, cx)
        };
        cx.text_anchored(&block, at((TEXT_X, mid)), Anchor::Left)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::format_elapsed;

    #[test]
    fn elapsed_formats_minutes_and_hours() {
        assert_eq!(format_elapsed(7_000), "00:07");
        assert_eq!(format_elapsed(3_723_000), "1:02:03");
    }
}
