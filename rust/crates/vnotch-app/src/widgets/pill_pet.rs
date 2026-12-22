//! The pet: a round "dot" character sits at the left end of the folded pill and the weather moves to the right of
//! the clock. Its eyes and face lean toward the pointer. The art is vector in DIPs from the pill's centre and top edge.

use super::canvas::shim::Matrix3x2;
use super::canvas::shim::RectF;
use super::canvas::shim::Result;
use vnotch_core::power::weather::WeatherForecast;
use vnotch_core::settings::model::NotchSettings;

use super::canvas::Canvas;
use super::idle_pill;
use super::pill_layout::INSET_DIP;
use super::pill_layout::{CLOCK_CHAR_DIP, clock_chars, font_dip};
use super::pill_readout::clock_text;
use super::weather_glance;
use crate::draw::{Color, LocalTime};
use crate::icons::{PathPaint, PathStroke};

/// The clock's centre, in DIPs from the pill's centre: the clock sits a little left of centre beside the cat.
const CLOCK_DX_DIP: f32 = -4.0;
/// The weather glyph's left edge and the temperature's right edge, in DIPs from the pill's centre.
const GLYPH_LEFT_DIP: f32 = 37.5;
const TEMP_RIGHT_DIP: f32 = 77.8;

const BODY_INK: Color = Color(0xC4, 0xC2, 0xFF, 255);
const SHADE_INK: Color = Color(0x9A, 0x97, 0xEE, 255);
const EYE_INK: Color = Color(0x2A, 0x25, 0x2E, 255);
const SPARK_INK: Color = Color(255, 255, 255, 235);
const CHEEK_INK: Color = Color(0xFF, 0x9F, 0xC0, 170);
/// The dot's body: centre (DIPs from the pill's centre and top edge) and radius.
const BODY: (f32, f32, f32) = (-64.0, 19.5, 11.5);
/// Eyes as `(x, y)` offsets from the body centre, with their radii in DIPs.
const EYE_DX: f32 = 4.9;
const EYE_DY: f32 = -0.8;
const EYE_RADII: (f32, f32) = (2.2, 3.0);
const MOUTH: &str = "M -66.2,24.4 Q -64,26.6 -61.8,24.4";
const CHEEK_DX: f32 = 7.4;
const CHEEK_DY: f32 = 4.2;

fn centre_x(area: RectF) -> f32 {
    f32::midpoint(area.left, area.right)
}

/// Window pixels of the point `dx, dy` DIPs from the pill's centre and top edge.
fn at(area: RectF, scale: f32, dx: f32, dy: f32) -> (f32, f32) {
    (centre_x(area) + dx * scale, area.top + dy * scale)
}

/// The cat's frame: DIPs from the pill's centre and top edge, scaled to the window.
fn frame(area: RectF, scale: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: scale,
        M12: 0.0,
        M21: 0.0,
        M22: scale,
        M31: centre_x(area),
        M32: area.top,
    }
}

/// How far the eyes travel toward the pointer, in DIPs (across, along the face's height).
const GAZE_REACH_DIP: (f32, f32) = (2.2, 1.7);
/// Pointer distance, in DIPs, at which the eyes reach their full travel.
const GAZE_FULL_DIP: f32 = 80.0;
/// Share of the eyes' travel the rest of the face (mouth, cheeks) follows, which gives the head depth.
const FACE_FOLLOW: f32 = 0.55;

/// Where the face at `centre` looks when the pointer is at `pointer` (window pixels): a step toward it, in pixels.
fn gaze(centre: (f32, f32), pointer: (f32, f32), scale: f32) -> (f32, f32) {
    let (dx, dy) = (pointer.0 - centre.0, pointer.1 - centre.1);
    let dist = dx.hypot(dy);
    if dist < 1e-3 {
        return (0.0, 0.0);
    }
    let pull = (dist / (GAZE_FULL_DIP * scale)).min(1.0) * scale / dist;
    (dx * pull * GAZE_REACH_DIP.0, dy * pull * GAZE_REACH_DIP.1)
}

/// Draws the dot at the left end of the pet pill `area`, looking at `pointer` (window pixels).
fn draw_dot(cx: &dyn Canvas, area: RectF, pointer: (f32, f32)) -> Result<()> {
    let s = cx.scale();
    let (bx, by, radius) = BODY;
    let body = at(area, s, bx, by);
    let (gx, gy) = gaze(body, pointer, s);
    let (fx, fy) = (gx * FACE_FOLLOW, gy * FACE_FOLLOW);
    cx.circle((body.0, body.1 + 0.9 * s), radius * s, SHADE_INK)?;
    cx.circle(body, radius * s, BODY_INK)?;
    for side in [-1.0_f32, 1.0] {
        let cheek = at(area, s, bx + side * CHEEK_DX, by + CHEEK_DY);
        cx.ellipse((cheek.0 + fx, cheek.1 + fy), (1.9 * s, 1.3 * s), CHEEK_INK)?;
        let eye = at(area, s, bx + side * EYE_DX, by + EYE_DY);
        let eye = (eye.0 + gx, eye.1 + gy);
        cx.ellipse(eye, (EYE_RADII.0 * s, EYE_RADII.1 * s), EYE_INK)?;
        cx.circle((eye.0 + 0.7 * s, eye.1 - 1.0 * s), 0.85 * s, SPARK_INK)?;
    }
    let mouth = PathStroke {
        width: 0.7,
        color: EYE_INK,
        round_join: true,
    };
    let frame = Matrix3x2 {
        M31: centre_x(area) + fx,
        M32: area.top + fy,
        ..frame(area, s)
    };
    cx.path(
        MOUTH,
        frame,
        &PathPaint {
            fill: None,
            stroke: Some(mouth),
        },
    )
}

/// Half of how much wider a clock longer than `HH:MM` (seconds, 12-hour) is, in DIPs: the clock grows this far to
/// each side of its centre, so the dot moves this far left and the weather this far right, and the pill widens by
/// twice this.
#[must_use]
pub fn clock_shift_dip(cfg: &NotchSettings) -> f32 {
    clock_chars(cfg).saturating_sub(5) as f32 * CLOCK_CHAR_DIP / 2.0
}

/// Reach of the pet's face from the pill's centre to the left, in DIPs, with the clock shift applied.
#[must_use]
pub fn face_reach_dip(cfg: &NotchSettings) -> f32 {
    -(BODY.0 - BODY.2) + clock_shift_dip(cfg)
}

/// Reach of the pet's weather from the pill's centre to the right, in DIPs, with the clock shift applied.
#[must_use]
pub fn weather_reach_dip(cfg: &NotchSettings) -> f32 {
    TEMP_RIGHT_DIP + weather_glance::TEMP_SHIFT_DIP + clock_shift_dip(cfg)
}

/// Full pill width of the pet, in DIPs, symmetric about its content, including the clock shift and the weather
/// when `weather` is shown.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn width(cx: &dyn Canvas, weather: bool) -> Result<f32> {
    let cfg = crate::settings_ui::live::current();
    let clock = idle_pill::clock_width(cx)?;
    let centre = CLOCK_DX_DIP + idle_pill::ROW_SHIFT_DIP;
    let left = face_reach_dip(&cfg).max(clock / 2.0 - centre);
    let right_clock = clock / 2.0 + centre;
    let right = if weather {
        right_clock.max(weather_reach_dip(&cfg))
    } else {
        right_clock
    };
    Ok(2.0 * (left.max(right) + INSET_DIP))
}

/// The clock's area: the pill moved so the clock centres `CLOCK_DX_DIP` from the pill's centre.
fn clock_area(area: RectF, scale: f32) -> RectF {
    let dx = CLOCK_DX_DIP * scale;
    RectF {
        left: area.left + dx,
        right: area.right + dx,
        ..area
    }
}

/// The area whose left inset puts the weather glyph's left edge at `GLYPH_LEFT_DIP`.
fn glyph_area(area: RectF, scale: f32) -> RectF {
    RectF {
        left: centre_x(area)
            + (GLYPH_LEFT_DIP + clock_shift_dip(&crate::settings_ui::live::current()) - INSET_DIP)
                * scale,
        ..area
    }
}

/// The area whose right inset puts the temperature's right edge at `TEMP_RIGHT_DIP`.
fn temp_area(area: RectF, scale: f32) -> RectF {
    RectF {
        right: centre_x(area)
            + (TEMP_RIGHT_DIP + clock_shift_dip(&crate::settings_ui::live::current()) + INSET_DIP)
                * scale,
        ..area
    }
}

/// Draws the dot and the clock of the pet pill `area`; the dot looks at `pointer` (window pixels).
///
/// # Errors
/// Returns the failing painter call.
pub fn draw_face(
    cx: &dyn Canvas,
    area: RectF,
    time: &LocalTime,
    pointer: (f32, f32),
) -> Result<()> {
    let back = clock_shift_dip(&crate::settings_ui::live::current()) * cx.scale();
    let dot_area = RectF {
        left: area.left - back,
        right: area.right - back,
        ..area
    };
    draw_dot(cx, dot_area, pointer)?;
    idle_pill::draw_clock(cx, clock_area(area, cx.scale()), &clock_text(time))
}

/// Draws the weather of `forecast` beside the clock of the pet pill `area`; placeholders while it `loading`.
///
/// # Errors
/// Returns the failing painter call.
pub fn draw_weather(
    cx: &dyn Canvas,
    area: RectF,
    forecast: Option<&WeatherForecast>,
    loading: bool,
) -> Result<()> {
    let Some(forecast) = forecast else {
        if loading {
            weather_glance::draw_glyph_skeleton(cx, glyph_area(area, cx.scale()))?;
            weather_glance::draw_temp_skeleton(cx, temp_area(area, cx.scale()))?;
        }
        return Ok(());
    };
    let s = cx.scale();
    let temp_left =
        (weather_glance::temp_left(cx, temp_area(area, s), forecast)? - centre_x(area)) / s;
    let cfg = crate::settings_ui::live::current();
    let shift = clock_shift_dip(&cfg);
    let clock_right = CLOCK_DX_DIP + clock_chars(&cfg) as f32 * font_dip(CLOCK_CHAR_DIP) / 2.0;
    let left = glyph_left_dip(temp_left, clock_right, GLYPH_LEFT_DIP + shift);
    let glyph = RectF {
        left: centre_x(area) + (left + weather_glance::GLYPH_SHIFT_DIP - INSET_DIP) * s,
        ..area
    };
    weather_glance::draw_glyph(cx, glyph, forecast)?;
    weather_glance::draw_temp(cx, temp_area(area, s), forecast)
}

/// Gap kept between the weather glyph and the temperature, and the least kept between the clock and the glyph.
const GLYPH_TEMP_GAP_DIP: f32 = 3.0;
const CLOCK_GLYPH_GAP_DIP: f32 = 1.0;

/// Where the glyph's left edge goes, in DIPs from the pill's centre: its usual place, moved left when a wide
/// temperature (`temp_left`, from the real font width) would touch it, but never over the clock (`clock_right`).
fn glyph_left_dip(temp_left: f32, clock_right: f32, usual_left: f32) -> f32 {
    let usual = usual_left - weather_glance::GLYPH_SHIFT_DIP;
    let clear = temp_left - GLYPH_TEMP_GAP_DIP - weather_glance::GLYPH_DIP;
    usual.min(clear).max(clock_right + CLOCK_GLYPH_GAP_DIP)
}

/// Left edge of the temperature of the pet pill `area`, when the weather is loaded.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn temp_left(
    cx: &dyn Canvas,
    area: RectF,
    forecast: Option<&WeatherForecast>,
) -> Result<Option<f32>> {
    forecast
        .map(|forecast| weather_glance::temp_left(cx, temp_area(area, cx.scale()), forecast))
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_stays_put_when_the_temperature_is_narrow() {
        assert!(
            (glyph_left_dip(70.0, 17.0, GLYPH_LEFT_DIP)
                - (GLYPH_LEFT_DIP - weather_glance::GLYPH_SHIFT_DIP))
                .abs()
                < f32::EPSILON
        );
    }

    #[test]
    fn glyph_clears_a_wide_temperature() {
        // "27°" starting at 50: the glyph ends 3 DIPs before it.
        let left = glyph_left_dip(50.0, 17.0, GLYPH_LEFT_DIP);
        assert!((left + weather_glance::GLYPH_DIP - (50.0 - GLYPH_TEMP_GAP_DIP)).abs() < 1e-4);
    }

    #[test]
    fn glyph_never_crosses_the_clock() {
        assert!(
            (glyph_left_dip(30.0, 17.0, GLYPH_LEFT_DIP) - (17.0 + CLOCK_GLYPH_GAP_DIP)).abs()
                < f32::EPSILON
        );
    }
}
