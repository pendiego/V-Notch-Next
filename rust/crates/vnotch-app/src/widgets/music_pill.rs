//! The folded pill while music plays (Island's music layout): the artwork at the left, the clock and the weather in
//! one centred row, the four artwork-tinted bars at the right, and the quick ripple on the pill's edge. The
//! snapshot tool forces this state with a procedural sunset, a fixed bar pose and a fixed ripple phase, so the
//! comparison with `ref/live-pills.png` is deterministic.

use crate::widgets::canvas::shim::{RectF, Result};
use std::f32::consts::TAU;
use std::sync::{Arc, LazyLock};

use vnotch_core::power::weather::WeatherForecast;

use super::canvas::Canvas;
use super::pill_layout::{PRIMARY_DIP, left_edge, mid_y};
use super::weather_glance::{self, GLYPH_DIP, GLYPH_SHIFT_DIP, SKELETON_TEMP_DIP};
use crate::draw::{Anchor, Color};
use crate::media_art::Artwork;

/// Space between the clock and the weather glyph, in DIPs.
const CLOCK_GLYPH_GAP_DIP: f32 = 10.0;
/// Space between the weather glyph and the temperature, in DIPs.
const GLYPH_TEMP_GAP_DIP: f32 = 5.0;
/// Period of the music ripple on the pill's edge, in milliseconds.
const RIPPLE_CYCLE_MS: f64 = 700.0;
/// Ripple phase of the snapshot pose, in radians at the pill's left edge (fitted to Island's sheet: line and sag).
pub(crate) const SAMPLE_RIPPLE_PHASE: f32 = 2.90;
/// Bar heights of the snapshot pose, as fractions of the visualizer height (fitted to Island's sheet, 1 px taller).
pub(crate) const SAMPLE_BAR_HEIGHTS: [f64; 4] = [0.568, 0.836, 0.702, 0.836];
/// Tint of the snapshot's bars and edge: the reference's bar colour, fixed so the sample is deterministic.
pub(crate) const SAMPLE_TINT: Color = Color(207, 81, 113, 255);
/// Side of the sample artwork in pixels.
const SAMPLE_SIDE: u32 = 96;
/// Generation of the sample artwork, distinct from any decoded image.
const SAMPLE_GENERATION: u64 = u64::MAX - 1;

/// Phase of the music ripple at `now_ms`, in radians.
#[must_use]
pub(crate) fn ripple_phase(now_ms: f64) -> f32 {
    let turns = (now_ms % RIPPLE_CYCLE_MS) / RIPPLE_CYCLE_MS;
    (turns * f64::from(TAU)) as f32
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

/// The weather beside the music pill's clock.
pub(crate) enum Weather {
    Hidden,
    Loading,
    Ready(WeatherForecast),
}

/// Draws the clock `text` with the weather after it, the row centred on the pill `area`.
///
/// # Errors
/// Returns the failing painter call.
pub(crate) fn draw_clock_row(
    cx: &dyn Canvas,
    area: RectF,
    text: &str,
    weather: &Weather,
) -> Result<()> {
    let s = cx.scale();
    let clock = super::idle_pill::figure(text, PRIMARY_DIP, crate::theme::ink(), cx);
    let clock_w = cx.text_width(&clock)?;
    let temp_w = match weather {
        Weather::Hidden => None,
        Weather::Loading => Some(SKELETON_TEMP_DIP.0 * s),
        Weather::Ready(forecast) => Some(weather_glance::temp_width(cx, forecast)?),
    };
    let weather_w = temp_w.map_or(0.0, |w| {
        (CLOCK_GLYPH_GAP_DIP + GLYPH_DIP + GLYPH_TEMP_GAP_DIP) * s + w
    });
    let mut x = f32::midpoint(area.left, area.right) - f32::midpoint(clock_w, weather_w);
    cx.text_anchored(&clock, (x, mid_y(area)), Anchor::Left)?;
    x += clock_w + CLOCK_GLYPH_GAP_DIP * s;
    let glyph = shift_x(area, x + GLYPH_SHIFT_DIP * s - left_edge(area, s));
    x += (GLYPH_DIP + GLYPH_TEMP_GAP_DIP) * s;
    match weather {
        Weather::Hidden => Ok(()),
        Weather::Loading => {
            weather_glance::draw_glyph_skeleton(cx, glyph)?;
            let temp = shift_x(area, x - weather_glance::skeleton_temp_left(area, s));
            weather_glance::draw_temp_skeleton(cx, temp)
        }
        Weather::Ready(forecast) => {
            weather_glance::draw_glyph(cx, glyph, forecast)?;
            let temp = shift_x(area, x - weather_glance::temp_left(cx, area, forecast)?);
            weather_glance::draw_temp(cx, temp, forecast)
        }
    }
}

/// The sample artwork of the snapshot's Music pill, built once.
#[must_use]
pub(crate) fn sample_artwork() -> Arc<Artwork> {
    static ART: LazyLock<Arc<Artwork>> = LazyLock::new(|| Arc::new(sunset(SAMPLE_SIDE)));
    Arc::clone(&ART)
}

/// A square sunset over dark hills, as premultiplied BGRA (fully opaque, so premultiplied equals straight).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "Sample pixel coordinates are small; channel values are clamped to 0..=255 before the cast"
)]
fn sunset(side: u32) -> Artwork {
    let mut bgra = Vec::with_capacity((side * side * 4) as usize);
    for row in 0..side {
        for column in 0..side {
            let across = (column as f32 + 0.5) / side as f32;
            let down = (row as f32 + 0.5) / side as f32;
            let [red, green, blue] =
                sunset_rgb(across, down).map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
            bgra.extend_from_slice(&[blue, green, red, 255]);
        }
    }
    Artwork {
        generation: SAMPLE_GENERATION,
        width: side,
        height: side,
        bgra,
        subject: None,
    }
}

/// The ink of the line inside the pill's edge: the artwork tint at three quarters brightness.
#[must_use]
pub(crate) fn edge_ink(tint: Color) -> Color {
    let dim = |channel: u8| u8::try_from(u16::from(channel) * 3 / 4).unwrap_or(u8::MAX);
    Color(dim(tint.0), dim(tint.1), dim(tint.2), tint.3)
}

/// Side of the reference tile in pixels, the grid the sunset below is fitted on (the 25 DIP thumbnail at 175 %).
const FIT_PX: f32 = 44.0;
/// Sky colours at the top-left, top-right, bottom-left and bottom-right corners (sRGB 0..=1), fitted to Island's tile.
const SKY_TL: [f32; 3] = [0.9805, 0.4777, 0.2640];
const SKY_TR: [f32; 3] = [0.9173, 0.2010, 0.4026];
const SKY_BL: [f32; 3] = [0.9166, 0.2082, 0.4096];
const SKY_BR: [f32; 3] = [0.3122, 0.0957, 0.5485];
/// Sun centre (across, down) and radius, in fractions of the tile.
const SUN_CENTRE: (f32, f32) = (22.02 / FIT_PX, 23.31 / FIT_PX);
const SUN_RADIUS: f32 = 9.58 / FIT_PX;
const SUN: [f32; 3] = [0.9880, 0.8024, 0.5741];
/// Horizontal bands over the sun and the sky: first row, period and duty in tile pixels, and their ink and opacity.
const BAND_START: f32 = 24.42;
const BAND_PERIOD: f32 = 2.86;
const BAND_DUTY: f32 = 0.55;
const BAND_INK: [f32; 3] = [0.1059, 0.0636, 0.3828];
const BAND_ALPHA: f32 = 0.4586;
/// The mountain line in tile pixels at across `0`, `1/4`, `1/2`, `3/4` and `1`, and the mountains' colour.
const HILL_LINE: [f32; 5] = [34.73, 28.24, 34.83, 30.51, 34.79];
const HILLS: [f32; 3] = [0.1137, 0.0558, 0.2986];

/// The sunset's sRGB colour at `across` and `down` in `0..=1` from the top-left corner.
fn sunset_rgb(across: f32, down: f32) -> [f32; 3] {
    let y = down * FIT_PX;
    if y > hill_line(across) {
        return HILLS;
    }
    let (cx, cy) = SUN_CENTRE;
    let mut rgb = sky(across, down);
    if ((across - cx).powi(2) + (down - cy).powi(2)).sqrt() < SUN_RADIUS {
        rgb = SUN;
    }
    if y >= BAND_START && ((y - BAND_START) / BAND_PERIOD).fract() < BAND_DUTY {
        rgb = lerp3(rgb, BAND_INK, BAND_ALPHA);
    }
    rgb
}

/// The sky's colour before the sun and the bands: bilinear between the four corners.
fn sky(across: f32, down: f32) -> [f32; 3] {
    lerp3(
        lerp3(SKY_TL, SKY_TR, across),
        lerp3(SKY_BL, SKY_BR, across),
        down,
    )
}

/// The mountain line's height in tile pixels at `across`, linear between its knots.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The segment index is clamped to 0..=3 before the cast"
)]
fn hill_line(across: f32) -> f32 {
    let t = across.clamp(0.0, 1.0) * 4.0;
    let i = (t.floor() as usize).min(3);
    HILL_LINE[i] + (HILL_LINE[i + 1] - HILL_LINE[i]) * (t - i as f32)
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
