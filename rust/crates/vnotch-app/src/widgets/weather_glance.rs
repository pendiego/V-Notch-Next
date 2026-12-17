//! The folded pill's weather: a condition glyph at the left end and the temperature at the right (Island's idle pill).

use std::fmt::Write as _;
use std::sync::LazyLock;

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
const CLOUD: &str = "M7,15 A4,4 0 0 1 7.3,7.05 A5.5,5.5 0 0 1 17.6,8.4 A3.8,3.8 0 0 1 17.5,15 Z";
/// How far the glyph sits left of the pill's content edge, in DIPs: matches Island's glyph inset.
pub(crate) const GLYPH_SHIFT_DIP: f32 = 1.1;
/// How far the temperature sits right of the content edge, in DIPs: the reference sets the figure a touch further out.
const TEMP_SHIFT_DIP: f32 = 1.0;
/// How far the glyph sits above the centre line, in DIPs.
const GLYPH_RISE_DIP: f32 = 1.0;
const MOON: &str = "M15,4 A8,8 0 1 0 20,15 A6.5,6.5 0 0 1 15,4 Z";
fn cloud_ink() -> Color {
    crate::theme::ink()
}
fn sun_ink() -> Color {
    crate::theme::warn()
}
/// Vertical centre of the cloud path on its 24 unit canvas, with and without the drops under it.
const CLOUD_CENTER: f32 = 8.5;
const CLOUD_DROPS_CENTER: f32 = 11.0;

/// Whether WMO `code` falls as drops or flakes, which the glyph shows as three dots under the cloud.
const fn precipitates(code: i32) -> bool {
    matches!(code, 51..=67 | 71..=77 | 80..=99)
}

/// The sun on a 24 unit canvas: a disc with eight short rays.
static SUN: LazyLock<String> = LazyLock::new(|| {
    let mut path = String::from("M12,7.2 A4.8,4.8 0 1 1 11.99,7.2 Z");
    for ray in 0..8_u8 {
        let (sin, cos) = (f32::from(ray) * std::f32::consts::FRAC_PI_4).sin_cos();
        let point = |radius: f32, side: f32| {
            format!(
                "{:.2},{:.2}",
                12.0 + radius * sin - side * cos,
                12.0 - radius * cos - side * sin
            )
        };
        let _ = write!(
            path,
            " M{} L{} L{} L{} Z",
            point(8.0, -0.95),
            point(11.2, -0.95),
            point(11.2, 0.95),
            point(8.0, 0.95)
        );
    }
    path
});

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
        Sky::Clear if forecast.is_day => cx.icon_canvas(&SUN, &view, sun_ink())?,
        Sky::Clear => cx.icon_canvas(MOON, &view, cloud_ink())?,
        Sky::Rain | Sky::Cloud => cx.icon_canvas(CLOUD, &view, cloud_ink())?,
    }
    if drops {
        draw_drops(cx, (left, view.dest.1 + 19.3 / 24.0 * size), size)?;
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
