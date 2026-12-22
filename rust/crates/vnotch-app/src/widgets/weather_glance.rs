//! The folded pill's weather: a condition glyph and the temperature, drawn as one pair beside the clock or at the
//! end of a readout row. The pet pill places the two on their own.

use super::canvas::shim::RectF;
use super::canvas::shim::Result;
use vnotch_core::power::weather::WeatherForecast;

use super::canvas::{Canvas, Faded};
use super::pill_layout::right_edge;
use super::pill_layout::{PRIMARY_DIP, figure_mid_y, left_edge, mid_y, stable};
use crate::draw::{Anchor, Color};
use crate::icons::Viewbox;

/// Side of the glyph in DIPs.
pub(crate) const GLYPH_DIP: f32 = 18.0;
/// Space between the weather glyph and the temperature, in DIPs.
pub(crate) const GLYPH_TEMP_GAP_DIP: f32 = 5.0;
/// Space between a state's subject and the weather pair, in DIPs: the readout rows' gap after the clock, so the
/// subject sits as far from both.
pub(crate) const LEAD_GAP_DIP: f32 = 14.4;

/// The weather the folded pill shows.
pub(crate) enum Weather {
    Hidden,
    Loading,
    Ready(WeatherForecast),
}

/// Width of the glyph and temperature pair in DIPs, with its digits widened.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub(crate) fn pair_width(cx: &dyn Canvas, weather: &Weather) -> Result<f32> {
    let temp = match weather {
        Weather::Hidden => return Ok(0.0),
        Weather::Loading => SKELETON_TEMP_DIP.0,
        Weather::Ready(forecast) => temperature_width(cx, forecast)?,
    };
    Ok(GLYPH_DIP + GLYPH_TEMP_GAP_DIP + temp)
}

/// Width of the glyph and temperature pair as drawn, in window pixels.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub(crate) fn pair_extent(cx: &dyn Canvas, weather: &Weather) -> Result<f32> {
    let s = cx.scale();
    let temp = match weather {
        Weather::Hidden => return Ok(0.0),
        Weather::Loading => SKELETON_TEMP_DIP.0 * s,
        Weather::Ready(forecast) => temp_width(cx, forecast)?,
    };
    Ok((GLYPH_DIP + GLYPH_TEMP_GAP_DIP) * s + temp)
}

/// `area` moved horizontally by `dx` pixels.
#[must_use]
const fn shift_x(area: RectF, dx: f32) -> RectF {
    RectF {
        left: area.left + dx,
        right: area.right + dx,
        ..area
    }
}

/// Draws the glyph and temperature pair with its left edge at pixel `x`, on the line of the pill `area`.
///
/// # Errors
/// Returns the failing painter call.
pub(crate) fn draw_pair(cx: &dyn Canvas, area: RectF, x: f32, weather: &Weather) -> Result<()> {
    let s = cx.scale();
    let glyph = shift_x(area, x + GLYPH_SHIFT_DIP * s - left_edge(area, s));
    let x = x + (GLYPH_DIP + GLYPH_TEMP_GAP_DIP) * s;
    match weather {
        Weather::Hidden => Ok(()),
        Weather::Loading => {
            draw_glyph_skeleton(cx, glyph)?;
            draw_temp_skeleton(cx, shift_x(area, x - skeleton_temp_left(area, s)))
        }
        Weather::Ready(forecast) => {
            draw_glyph(cx, glyph, forecast)?;
            let temp = shift_x(area, x - temp_left(cx, area, forecast)?);
            draw_temp(cx, temp, forecast)
        }
    }
}

const CLOUD: &str = "M160 40a88.09 88.09 0 0 0-78.71 48.67A64 64 0 1 0 72 216h88a88 88 0 0 0 0-176m0 160H72a48 48 0 0 1 0-96c1.1 0 2.2 0 3.29.11A88 88 0 0 0 72 128a8 8 0 0 0 16 0a72 72 0 1 1 72 72";
/// How far the glyph sits left of the pill's content edge, in DIPs: matches Island's glyph inset.
pub(crate) const GLYPH_SHIFT_DIP: f32 = 1.1;
/// How far the temperature sits right of the content edge, in DIPs: the reference sets the figure a touch further out.
pub(crate) const TEMP_SHIFT_DIP: f32 = 1.0;
const MOON: &str = "M233.54 142.23a8 8 0 0 0-8-2a88.08 88.08 0 0 1-109.8-109.8a8 8 0 0 0-10-10a104.84 104.84 0 0 0-52.91 37A104 104 0 0 0 136 224a103.1 103.1 0 0 0 62.52-20.88a104.84 104.84 0 0 0 37-52.91a8 8 0 0 0-1.98-7.98m-44.64 48.11A88 88 0 0 1 65.66 67.11a89 89 0 0 1 31.4-26A106 106 0 0 0 96 56a104.11 104.11 0 0 0 104 104a106 106 0 0 0 14.92-1.06a89 89 0 0 1-26.02 31.4";
fn cloud_ink() -> Color {
    crate::theme::ink()
}
fn sun_ink() -> Color {
    crate::theme::warn()
}
/// Vertical centre of the cloud path on its 256 unit canvas, with and without the drops under it.
const CLOUD_CENTER: f32 = 128.0;
const CLOUD_DROPS_CENTER: f32 = 141.87;

/// Whether WMO `code` falls as drops or flakes, which the glyph shows as three dots under the cloud.
const fn precipitates(code: i32) -> bool {
    matches!(code, 51..=67 | 71..=77 | 80..=99)
}

/// The sun on a 256 unit canvas.
const SUN: &str =
    "M120 40V16a8 8 0 0 1 16 0v24a8 8 0 0 1-16 0m72 88a64 64 0 1 1-64-64a64.07 64.07 0 0 1 64 64m-16 0a48 48 0 1 0-48 48a48.05 48.05 0 0 0 48-48M58.34 69.66a8 8 0 0 0 11.32-11.32l-16-16a8 8 0 0 0-11.32 11.32Zm0 116.68l-16 16a8 8 0 0 0 11.32 11.32l16-16a8 8 0 0 0-11.32-11.32M192 72a8 8 0 0 0 5.66-2.34l16-16a8 8 0 0 0-11.32-11.32l-16 16A8 8 0 0 0 192 72m5.66 114.34a8 8 0 0 0-11.32 11.32l16 16a8 8 0 0 0 11.32-11.32ZM48 128a8 8 0 0 0-8-8H16a8 8 0 0 0 0 16h24a8 8 0 0 0 8-8m80 80a8 8 0 0 0-8 8v24a8 8 0 0 0 16 0v-24a8 8 0 0 0-8-8m112-88h-24a8 8 0 0 0 0 16h24a8 8 0 0 0 0-16";

/// Draws the condition glyph of `forecast` at the left end of the folded pill `area`.
///
/// # Errors
/// Returns the failing painter call.
pub(crate) fn draw_glyph(cx: &dyn Canvas, area: RectF, forecast: &WeatherForecast) -> Result<()> {
    let s = cx.scale();
    let size = GLYPH_DIP * s;
    let left = left_edge(area, s) - GLYPH_SHIFT_DIP * s;
    let code = forecast.weather_code;
    let drops = precipitates(code);
    let sky = if code <= 1 {
        Sky::Clear
    } else if drops {
        Sky::Rain
    } else {
        Sky::Cloud
    };
    let view = Viewbox {
        canvas: (128.0 * 2.0, 128.0 * 2.0),
        dest: (
            left,
            mid_y(area) - size / 2.0 + (128.0 - glyph_center(sky)) / 256.0 * size,
            size,
            size,
        ),
    };
    match sky {
        Sky::Clear if forecast.is_day => cx.icon_canvas(SUN, &view, sun_ink())?,
        Sky::Clear => cx.icon_canvas(MOON, &view, cloud_ink())?,
        Sky::Rain | Sky::Cloud => cx.icon_canvas(CLOUD, &view, cloud_ink())?,
    }
    if drops {
        draw_drops(cx, (left, view.dest.1 + 237.87 / 256.0 * size), size)?;
    }
    Ok(())
}

/// The sky a glyph shows, from the weather code.
#[derive(Clone, Copy)]
enum Sky {
    Clear,
    Rain,
    Cloud,
}

/// Vertical centre of the glyph's art on its 24 unit canvas, by sky.
fn glyph_center(sky: Sky) -> f32 {
    match sky {
        Sky::Clear => 128.0,
        Sky::Rain => CLOUD_DROPS_CENTER,
        Sky::Cloud => CLOUD_CENTER,
    }
}

/// The three rain dots under the cloud, with `origin` at the glyph's top-left and `size` its width.
fn draw_drops(cx: &dyn Canvas, (left, y): (f32, f32), size: f32) -> Result<()> {
    for x in [90.67, 128.0, 165.33] {
        cx.circle((left + x / 256.0 * size, y), 11.73 / 256.0 * size, cloud_ink())?;
    }
    Ok(())
}

fn temp_label(forecast: &WeatherForecast) -> String {
    format!("{}\u{b0}", forecast.temperature)
}

/// Width of the temperature text of `forecast` in window pixels.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub(crate) fn temp_width(cx: &dyn Canvas, forecast: &WeatherForecast) -> Result<f32> {
    let label = temp_label(forecast);
    cx.text_width(&super::idle_pill::figure(
        &label,
        PRIMARY_DIP,
        crate::theme::ink(),
        cx,
    ))
}

/// Width of the temperature of `forecast` in DIPs, with its digits widened.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub(crate) fn temperature_width(cx: &dyn Canvas, forecast: &WeatherForecast) -> Result<f32> {
    let label = stable(&temp_label(forecast));
    let block = super::idle_pill::figure(&label, PRIMARY_DIP, crate::theme::ink(), cx);
    Ok(cx.text_width(&block)? / cx.scale())
}

/// Left edge of the temperature text of `forecast` in window pixels, so other content can stay clear of it.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub(crate) fn temp_left(cx: &dyn Canvas, area: RectF, forecast: &WeatherForecast) -> Result<f32> {
    Ok(right_edge(area, cx.scale()) + TEMP_SHIFT_DIP * cx.scale() - temp_width(cx, forecast)?)
}

/// Draws the temperature of `forecast` at the right end of the folded pill `area`.
///
/// # Errors
/// Returns the failing painter call.
pub(crate) fn draw_temp(cx: &dyn Canvas, area: RectF, forecast: &WeatherForecast) -> Result<()> {
    let label = temp_label(forecast);
    let block = super::idle_pill::figure(&label, PRIMARY_DIP, crate::theme::ink(), cx);
    cx.text_anchored(
        &block,
        (
            right_edge(area, cx.scale()) + TEMP_SHIFT_DIP * cx.scale(),
            figure_mid_y(area, cx.scale()),
        ),
        Anchor::Right,
    )
}

/// Placeholder ink of the folded pill while the forecast loads.
fn skeleton_ink() -> Color {
    crate::theme::ink_faint()
}
/// Size of the temperature placeholder in DIPs.
pub(crate) const SKELETON_TEMP_DIP: (f32, f32) = (14.0, 11.0);
/// The placeholders fade `0.55 -> 1` and back, 950 ms each way (the weather widget's skeleton).
const SKELETON_HALF_MS: f64 = 950.0;

/// The placeholder's opacity, a sine in-out pulse.
fn skeleton_pulse() -> f32 {
    let now = crate::ticks::now_ticks() as f64 / 10_000.0;
    let phase = (now / SKELETON_HALF_MS * std::f64::consts::PI).sin().abs();
    (0.55 + 0.45 * phase) as f32
}

/// Draws the glyph placeholder where [`draw_glyph`] puts the glyph.
///
/// # Errors
/// Returns the failing painter call.
pub(crate) fn draw_glyph_skeleton(cx: &dyn Canvas, area: RectF) -> Result<()> {
    let s = cx.scale();
    let size = GLYPH_DIP * s;
    let center = (
        left_edge(area, s) - GLYPH_SHIFT_DIP * s + size / 2.0,
        mid_y(area),
    );
    Faded::new(cx, skeleton_pulse()).circle(center, size * 0.36, skeleton_ink())
}

/// Left edge of the temperature placeholder in window pixels.
pub(crate) fn skeleton_temp_left(area: RectF, scale: f32) -> f32 {
    right_edge(area, scale) + TEMP_SHIFT_DIP * scale - SKELETON_TEMP_DIP.0 * scale
}

/// Draws the temperature placeholder where [`draw_temp`] puts the figure.
///
/// # Errors
/// Returns the failing painter call.
pub(crate) fn draw_temp_skeleton(cx: &dyn Canvas, area: RectF) -> Result<()> {
    let s = cx.scale();
    let (w, h) = (SKELETON_TEMP_DIP.0 * s, SKELETON_TEMP_DIP.1 * s);
    let right = right_edge(area, s) + TEMP_SHIFT_DIP * s;
    Faded::new(cx, skeleton_pulse()).rounded_rect(
        (right - w, mid_y(area) - h / 2.0, w, h),
        h / 2.0,
        skeleton_ink(),
    )
}
