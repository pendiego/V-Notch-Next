//! The folded pill's weather: a condition glyph at the left end and the temperature at the right (Island's idle pill).

use super::canvas::shim::RectF;
use super::canvas::shim::Result;
use vnotch_core::power::weather::WeatherForecast;

use super::canvas::{Canvas, Faded};
use super::pill_layout::right_edge;
use super::pill_layout::{PRIMARY_DIP, left_edge, mid_y};
use crate::draw::{Anchor, Color};
use crate::icons::Viewbox;

/// Side of the glyph in DIPs.
pub(crate) const GLYPH_DIP: f32 = 18.0;
const CLOUD: &str = "M12 3.25Q18.39 3.25 18.73 9.29Q20.28 9.47 21.56 10.39Q23.75 11.97 23.75 15Q23.75 18.03 21.56 19.61Q19.98 20.75 18 20.75L6 20.75Q4.02 20.75 2.44 19.61Q0.25 18.03 0.25 15Q0.25 11.97 2.44 10.39Q3.72 9.47 5.27 9.29Q5.61 3.25 12 3.25ZM12 4.75Q6.75 4.75 6.75 10Q6.75 10.31 6.53 10.53Q6.31 10.75 6 10.75Q1.75 10.75 1.75 15Q1.75 19.25 6 19.25L18 19.25Q22.25 19.25 22.25 15Q22.25 10.75 18 10.75Q17.69 10.75 17.47 10.53Q17.25 10.31 17.25 10Q17.25 4.75 12 4.75Z";
/// How far the glyph sits left of the pill's content edge, in DIPs: matches Island's glyph inset.
pub(crate) const GLYPH_SHIFT_DIP: f32 = 1.1;
/// How far the temperature sits right of the content edge, in DIPs: the reference sets the figure a touch further out.
const TEMP_SHIFT_DIP: f32 = 1.0;
/// How far the glyph sits above the centre line, in DIPs.
const GLYPH_RISE_DIP: f32 = 1.0;
const MOON: &str = "M2.25 11.51Q2.25 5.16 7.94 2.33Q8.1 2.25 8.27 2.25Q8.59 2.25 8.8 2.47Q9.02 2.69 9.02 3Q9.02 9.07 11.98 12.02Q14.93 14.98 21 14.98Q21.18 14.98 21.33 15.05Q21.61 15.19 21.71 15.49Q21.81 15.78 21.67 16.06Q18.84 21.75 12.49 21.75Q8.25 21.75 5.25 18.75Q2.25 15.75 2.25 11.51ZM3.75 11.51Q3.75 15.13 6.31 17.69Q8.87 20.25 12.49 20.25Q17.29 20.25 19.73 16.44Q13.98 16.15 10.92 13.08Q7.85 10.02 7.56 4.27Q3.75 6.71 3.75 11.51Z";
fn cloud_ink() -> Color {
    crate::theme::ink()
}
fn sun_ink() -> Color {
    crate::theme::warn()
}
/// Vertical centre of the cloud path on its 24 unit canvas, with and without the drops under it.
const CLOUD_CENTER: f32 = 12.0;
const CLOUD_DROPS_CENTER: f32 = 13.3;

/// Whether WMO `code` falls as drops or flakes, which the glyph shows as three dots under the cloud.
const fn precipitates(code: i32) -> bool {
    matches!(code, 51..=67 | 71..=77 | 80..=99)
}

/// The sun (Iconoir `sun-light`) on a 24 unit canvas.
const SUN: &str =
    "M12 18.75Q9.2 18.75 7.23 16.77Q5.25 14.8 5.25 12Q5.25 9.2 7.23 7.23Q9.2 5.25 12 5.25Q14.8 5.25 16.77 7.23Q18.75 9.2 18.75 12Q18.75 14.8 16.77 16.77Q14.8 18.75 12 18.75ZM12 17.25Q14.18 17.25 15.71 15.71Q17.25 14.18 17.25 12Q17.25 9.82 15.71 8.29Q14.18 6.75 12 6.75Q9.82 6.75 8.29 8.29Q6.75 9.82 6.75 12Q6.75 14.18 8.29 15.71Q9.82 17.25 12 17.25ZM20.53 4.53L19.53 5.53Q19.31 5.75 19 5.75Q18.69 5.75 18.47 5.53Q18.25 5.31 18.25 5Q18.25 4.69 18.47 4.47L19.47 3.47Q19.69 3.25 20 3.25Q20.31 3.25 20.53 3.47Q20.75 3.69 20.75 4Q20.75 4.31 20.53 4.53ZM19.47 20.53L18.47 19.53Q18.25 19.31 18.25 19Q18.25 18.69 18.47 18.47Q18.69 18.25 19 18.25Q19.31 18.25 19.53 18.47L20.53 19.47Q20.75 19.69 20.75 20Q20.75 20.31 20.53 20.53Q20.31 20.75 20 20.75Q19.69 20.75 19.47 20.53ZM4.53 3.47L5.53 4.47Q5.75 4.69 5.75 5Q5.75 5.31 5.53 5.53Q5.31 5.75 5 5.75Q4.69 5.75 4.47 5.53L3.47 4.53Q3.25 4.31 3.25 4Q3.25 3.69 3.47 3.47Q3.69 3.25 4 3.25Q4.31 3.25 4.53 3.47ZM3.47 19.47L4.47 18.47Q4.69 18.25 5 18.25Q5.31 18.25 5.53 18.47Q5.75 18.69 5.75 19Q5.75 19.31 5.53 19.53L4.53 20.53Q4.31 20.75 4 20.75Q3.69 20.75 3.47 20.53Q3.25 20.31 3.25 20Q3.25 19.69 3.47 19.47ZM11.25 2L11.25 1Q11.25 0.69 11.47 0.47Q11.69 0.25 12 0.25Q12.31 0.25 12.53 0.47Q12.75 0.69 12.75 1L12.75 2Q12.75 2.31 12.53 2.53Q12.31 2.75 12 2.75Q11.69 2.75 11.47 2.53Q11.25 2.31 11.25 2ZM22 11.25L23 11.25Q23.31 11.25 23.53 11.47Q23.75 11.69 23.75 12Q23.75 12.31 23.53 12.53Q23.31 12.75 23 12.75L22 12.75Q21.69 12.75 21.47 12.53Q21.25 12.31 21.25 12Q21.25 11.69 21.47 11.47Q21.69 11.25 22 11.25ZM1 11.25L2 11.25Q2.31 11.25 2.53 11.47Q2.75 11.69 2.75 12Q2.75 12.31 2.53 12.53Q2.31 12.75 2 12.75L1 12.75Q0.69 12.75 0.47 12.53Q0.25 12.31 0.25 12Q0.25 11.69 0.47 11.47Q0.69 11.25 1 11.25ZM11.25 23L11.25 22Q11.25 21.69 11.47 21.47Q11.69 21.25 12 21.25Q12.31 21.25 12.53 21.47Q12.75 21.69 12.75 22L12.75 23Q12.75 23.31 12.53 23.53Q12.31 23.75 12 23.75Q11.69 23.75 11.47 23.53Q11.25 23.31 11.25 23Z";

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
        canvas: (24.0, 24.0),
        dest: (
            left,
            mid_y(area) - size / 2.0 + (12.0 - glyph_center(sky)) / 24.0 * size
                - GLYPH_RISE_DIP * s,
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
        draw_drops(cx, (left, view.dest.1 + 22.3 / 24.0 * size), size)?;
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
        Sky::Clear => 12.0,
        Sky::Rain => CLOUD_DROPS_CENTER,
        Sky::Cloud => CLOUD_CENTER,
    }
}

/// The three rain dots under the cloud, with `origin` at the glyph's top-left and `size` its width.
fn draw_drops(cx: &dyn Canvas, (left, y): (f32, f32), size: f32) -> Result<()> {
    for x in [8.5, 12.0, 15.5] {
        cx.circle((left + x / 24.0 * size, y), 1.1 / 24.0 * size, cloud_ink())?;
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
            mid_y(area),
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
        mid_y(area) - GLYPH_RISE_DIP * s,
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
