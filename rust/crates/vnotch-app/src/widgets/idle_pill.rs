//! The folded pill's resting clock and its charging row (Island's "Time and charge" pill): the clock, then a battery
//! with the percentage beside it, centred as one group while the battery is on power.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Result};
use vnotch_core::power::battery::BatterySnapshot;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

use super::battery_status::stroke_rounded_rect;
use super::canvas::Canvas;
use super::pill_layout::{PRIMARY_DIP, mid_y};
use crate::draw::{Anchor, Color, FitText, Weight};
use crate::theme;
use crate::widgets::pill_width::PillContent;

/// Upward offset of the battery percentage from the pill's centre, in DIPs.
const PERCENT_RISE_DIP: f32 = 0.6;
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
/// Downward offset of the battery glyph from the row's centre line, in DIPs.
const BATTERY_DROP_DIP: f32 = 0.7;
/// Horizontal offset of the clock row from the pill's centre, in DIPs: the reference centres the row slightly left.
const ROW_SHIFT_DIP: f32 = -0.7;
const RIM: Color = theme::INK_FAINT;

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
    FitText {
        text,
        size: size_dip * cx.scale(),
        line_height: size_dip * 1.3 * cx.scale(),
        weight: Weight::PillText,
        color,
        centered: false,
    }
}

/// Draws the clock `text` centred in the folded pill `area`; with `charge`, the charging row is centred instead:
/// clock, battery and percentage.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub fn draw_clock(
    cx: &dyn Canvas,
    area: D2D_RECT_F,
    text: &str,
    charge: Option<&Charge>,
) -> Result<()> {
    let s = cx.scale();
    let center = (
        f32::midpoint(area.left, area.right) + ROW_SHIFT_DIP * s,
        mid_y(area),
    );
    let clock = figure(text, PRIMARY_DIP, theme::INK, cx);
    let Some(charge) = charge else {
        return cx.text_anchored(&clock, center, Anchor::Center);
    };
    let percent = figure(&charge.percent, PERCENT_DIP, theme::INK, cx);
    let clock_w = cx.text_width(&clock)?;
    let percent_w = cx.text_width(&percent)?;
    let body_w = BODY_DIP.0 * s;
    let nub_w = NUB_DIP.0 * s;
    let row_w = clock_w + CLOCK_GAP_DIP * s + body_w + nub_w + PERCENT_GAP_DIP * s + percent_w;
    let left = center.0 - row_w / 2.0;
    cx.text_anchored(&clock, (left, center.1), Anchor::Left)?;
    let body_left = left + clock_w + CLOCK_GAP_DIP * s;
    draw_battery(
        cx,
        (body_left, center.1 + BATTERY_DROP_DIP * s),
        charge.ratio,
    )?;
    let percent_left = body_left + body_w + nub_w + PERCENT_GAP_DIP * s;
    cx.text_anchored(
        &percent,
        (percent_left, center.1 - PERCENT_RISE_DIP * s),
        Anchor::Left,
    )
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
        (RIM_DIP * s, RIM),
    )?;
    let inset = FILL_INSET_DIP * s;
    let fill_w = (w - 2.0 * inset) * ratio.clamp(0.0, 1.0);
    cx.rounded_rect(
        (left + inset, top + inset, fill_w, h - 2.0 * inset),
        FILL_RADIUS_DIP * s,
        theme::OK,
    )?;
    let (nub_w, nub_h) = (NUB_DIP.0 * s, NUB_DIP.1 * s);
    cx.rounded_rect(
        (left + w, mid - nub_h / 2.0, nub_w, nub_h),
        nub_w / 2.0,
        RIM,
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
