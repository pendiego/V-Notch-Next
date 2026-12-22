//! The folded pill's resting clock and its charging row (Island's "Time and charge" pill): the clock, then a battery
//! with the percentage beside it, centred as one group while the battery is on power.

use crate::widgets::canvas::shim::{RectF, Result};
use vnotch_core::power::battery::BatterySnapshot;

use super::battery_status::stroke_rounded_rect;
use super::canvas::Canvas;
use super::pill_layout::{CLOCK_GAP_DIP as SIDE_GAP_DIP, INSET_DIP, PRIMARY_DIP, figure_mid_y, font_dip, mid_y};
use super::weather_glance::{self, LEAD_GAP_DIP, Weather};
use crate::draw::{Anchor, Color, FitText, Weight};
use crate::theme;
use crate::widgets::pill_width::PillContent;

/// Font size of the battery percentage, in DIPs.
const PERCENT_DIP: f32 = 12.0;
/// Gap between the clock's ink and the battery body, in DIPs.
const CLOCK_GAP_DIP: f32 = 12.0;
/// Outer width and height of the battery body, in DIPs.
const BODY_DIP: (f32, f32) = (20.0, 12.0);
/// Corner radius of the battery body, in DIPs.
const BODY_RADIUS_DIP: f32 = 3.5;
/// Width of the body's rim, in DIPs.
const RIM_DIP: f32 = 1.14;
/// Gap between the body's rim and its charge fill, in DIPs.
const FILL_INSET_DIP: f32 = 2.3;
/// Corner radius of the charge fill, in DIPs.
const FILL_RADIUS_DIP: f32 = 1.2;
/// Size of the terminal nub on the battery's right, in DIPs.
const NUB_DIP: (f32, f32) = (2.3, 4.6);
/// Gap between the terminal nub and the percentage, in DIPs.
const PERCENT_GAP_DIP: f32 = 12.0;
/// Horizontal offset of the clock row from the pill's centre, in DIPs: the reference centres the row slightly left.
pub(crate) const ROW_SHIFT_DIP: f32 = -0.7;
fn rim() -> Color {
    theme::ink_faint()
}

/// The battery readout the charging row shows: the percentage text and the charge ratio the fill is drawn at.
#[derive(Debug, Clone, PartialEq)]
pub struct Charge {
    /// Percentage text, such as `82%`.
    pub percent: String,
    /// Charge in `0..=1`.
    pub ratio: f32,
}

/// The charging row for the folded pill: the battery's readout while power is connected, or the sample's `82%` when
/// the snapshot tool forces the charging pill.
#[must_use]
pub fn charge_for(battery: &BatterySnapshot, sample: Option<PillContent>) -> Option<Charge> {
    match sample {
        Some(PillContent::Charging) => Some(Charge {
            percent: "82%".to_owned(),
            ratio: 0.82,
        }),
        Some(_) => None,
        None => battery.is_power_connected().then(|| Charge {
            percent: battery.percentage_text(),
            ratio: battery.fill_ratio() as f32,
        }),
    }
}

/// A figure of the folded pill (clock, temperature, battery percentage): semibold, left-aligned.
pub(crate) fn figure<'a>(
    text: &'a str,
    size_dip: f32,
    color: Color,
    cx: &dyn Canvas,
) -> FitText<'a> {
    let size_dip = font_dip(size_dip);
    FitText {
        text,
        size: size_dip * cx.scale(),
        line_height: size_dip * 1.3 * cx.scale(),
        weight: Weight::PillText,
        color,
        centered: false,
    }
}

/// Width of the idle clock in DIPs, reserving the widest clock label the settings can draw.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn clock_width(cx: &dyn Canvas) -> Result<f32> {
    let cfg = crate::settings_ui::live::current();
    let (label, afternoon) = match (cfg.pill_clock_24h, cfg.pill_clock_seconds) {
        (true, true) => ("88:88:88", None),
        (true, false) => ("88:88", None),
        (false, true) => ("88:88:88 AM", Some("88:88:88 PM")),
        (false, false) => ("88:88 AM", Some("88:88 PM")),
    };
    let s = cx.scale();
    let measure = |text: &str| -> Result<f32> {
        let block = figure(text, PRIMARY_DIP, theme::ink(), cx);
        Ok(cx.text_width(&block)? / s)
    };
    let morning = measure(label)?;
    match afternoon {
        Some(label) => Ok(morning.max(measure(label)?)),
        None => Ok(morning),
    }
}

/// Full pill width of the charging row, in DIPs: clock, battery, the widest percentage (`100%`) and the weather,
/// with the symmetric insets.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub(crate) fn charging_width(cx: &dyn Canvas, weather: &Weather) -> Result<f32> {
    let s = cx.scale();
    let clock = clock_width(cx)?;
    let percent = figure("100%", PERCENT_DIP, theme::ink(), cx);
    let percent_w = cx.text_width(&percent)? / s;
    let lead = if matches!(weather, Weather::Hidden) {
        0.0
    } else {
        LEAD_GAP_DIP
    };
    Ok(clock
        + CLOCK_GAP_DIP
        + BODY_DIP.0
        + NUB_DIP.0
        + PERCENT_GAP_DIP
        + percent_w
        + lead
        + weather_glance::pair_width(cx, weather)?
        + 2.0 * INSET_DIP)
}

/// Pixels a label starting at `x` has before it touches a centred clock `clock` DIPs wide; negative when it
/// overlaps the clock.
pub(crate) fn clearance_before(area: RectF, scale: f32, x: f32, clock: f32) -> f32 {
    f32::midpoint(area.left, area.right) - (clock / 2.0 + SIDE_GAP_DIP) * scale - x
}

/// Where the clock and the charging row sit: the centre of the folded pill `area`, moved by [`ROW_SHIFT_DIP`].
fn row_center(area: RectF, scale: f32) -> (f32, f32) {
    (
        f32::midpoint(area.left, area.right) + ROW_SHIFT_DIP * scale,
        figure_mid_y(area, scale),
    )
}

/// Draws the clock `text` centred in the folded pill `area`.
///
/// # Errors
/// Returns the failing painter call.
pub fn draw_clock(cx: &dyn Canvas, area: RectF, text: &str) -> Result<()> {
    let clock = figure(text, PRIMARY_DIP, theme::ink(), cx);
    cx.text_anchored(&clock, row_center(area, cx.scale()), Anchor::Center)
}

/// Draws the charging row centred in the folded pill `area`: the clock `text`, the battery, its percentage and the
/// weather.
///
/// # Errors
/// Returns the failing painter call.
pub(crate) fn draw_charging(
    cx: &dyn Canvas,
    area: RectF,
    text: &str,
    charge: &Charge,
    weather: &Weather,
) -> Result<()> {
    let s = cx.scale();
    let center = row_center(area, s);
    let clock = figure(text, PRIMARY_DIP, theme::ink(), cx);
    let percent = figure(&charge.percent, PERCENT_DIP, theme::ink(), cx);
    let clock_w = cx.text_width(&clock)?;
    let percent_w = cx.text_width(&percent)?;
    let body_w = BODY_DIP.0 * s;
    let nub_w = NUB_DIP.0 * s;
    let lead = if matches!(weather, Weather::Hidden) {
        0.0
    } else {
        LEAD_GAP_DIP * s
    };
    let row_w = clock_w
        + CLOCK_GAP_DIP * s
        + body_w
        + nub_w
        + PERCENT_GAP_DIP * s
        + percent_w
        + lead
        + weather_glance::pair_extent(cx, weather)?;
    let left = center.0 - row_w / 2.0;
    cx.text_anchored(&clock, (left, center.1), Anchor::Left)?;
    let body_left = left + clock_w + CLOCK_GAP_DIP * s;
    draw_battery(
        cx,
        (body_left, mid_y(area)),
        charge.ratio,
    )?;
    let percent_left = body_left + body_w + nub_w + PERCENT_GAP_DIP * s;
    cx.text_anchored(
        &percent,
        (percent_left, center.1),
        Anchor::Left,
    )?;
    weather_glance::draw_pair(cx, area, percent_left + percent_w + lead, weather)
}

/// The battery glyph with its left edge at `left` and vertical centre at `mid`: a faint rim, the charge fill (green)
/// scaled to `ratio` of the usable width, and the terminal nub on the right.
fn draw_battery(cx: &dyn Canvas, (left, mid): (f32, f32), ratio: f32) -> Result<()> {
    let s = cx.scale();
    let (w, h) = (BODY_DIP.0 * s, BODY_DIP.1 * s);
    let top = mid - h / 2.0;
    let half_rim = RIM_DIP * s / 2.0;
    stroke_rounded_rect(
        cx,
        (
            left + half_rim,
            top + half_rim,
            w - 2.0 * half_rim,
            h - 2.0 * half_rim,
        ),
        BODY_RADIUS_DIP * s - half_rim,
        (RIM_DIP * s, rim()),
    )?;
    let inset = FILL_INSET_DIP * s;
    let fill_w = (w - 2.0 * inset) * ratio.clamp(0.0, 1.0);
    cx.rounded_rect(
        (left + inset, top + inset, fill_w, h - 2.0 * inset),
        FILL_RADIUS_DIP * s,
        theme::ok(),
    )?;
    let (nub_w, nub_h) = (NUB_DIP.0 * s, NUB_DIP.1 * s);
    cx.rounded_rect(
        (left + w, mid - nub_h / 2.0, nub_w, nub_h),
        nub_w / 2.0,
        rim(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_shows_the_charging_row_and_nothing_else() {
        let battery = BatterySnapshot::default();
        assert_eq!(
            charge_for(&battery, Some(PillContent::Charging)),
            Some(Charge {
                percent: "82%".to_owned(),
                ratio: 0.82
            })
        );
        assert_eq!(charge_for(&battery, Some(PillContent::Idle)), None);
    }

    #[test]
    fn no_battery_or_unplugged_shows_no_charging_row() {
        assert_eq!(charge_for(&BatterySnapshot::default(), None), None);
    }
}
