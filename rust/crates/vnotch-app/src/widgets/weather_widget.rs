//! The weather widget in the media page's clock slot (C# `WeatherWidget`): a breathing skeleton while
//! loading, the forecast revealed with a fade and slide, or a status when weather is off or unavailable.

use std::cell::Cell;

#[cfg(windows)]
use vnotch_core::power::WeatherForecast;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

#[cfg(windows)]
use crate::draw::{Anchor, Color, DrawCx, FitText, TextOptions, Weight};
#[cfg(windows)]
use crate::easing::{Anim, Ease};
#[cfg(windows)]
use crate::i18n;
#[cfg(windows)]
use crate::icons::Viewbox;
#[cfg(windows)]
use crate::theme;
use crate::ticks::now_ticks;
#[cfg(windows)]
use crate::weather_feed::{WeatherFeed, WeatherState};

#[cfg(windows)]
/// Location glyph after the city name, on a 24 x 24 canvas.
const LOCATION_ARROW: &str = "M21 3L3 10.53v.98l6.84 2.65L12.48 21h.98L21 3z";
#[cfg(windows)]
const LOCATION_INK: Color = Color(255, 255, 255, 0xF2);
#[cfg(windows)]
const CONDITION_INK: Color = Color(255, 255, 255, 0xE6);
#[cfg(windows)]
const RANGE_INK: Color = theme::INK_DIM;
#[cfg(windows)]
/// The skeleton fades `0.55 -> 1` and back, 950 ms each way (sine in-out).
#[cfg(windows)]
const SHIMMER_HALF_MS: f64 = 950.0;
#[cfg(windows)]
const SHIMMER_LOW: f64 = 0.55;
#[cfg(windows)]
/// `MaxWidth` of the location and condition lines.
#[cfg(windows)]
const CITY_MAX_DIP: f32 = 118.0;
#[cfg(windows)]
const CONDITION_MAX_DIP: f32 = 130.0;
/// The reveal: 420 ms, exponential out (5), sliding up from 8 DIPs.
const REVEAL_MS: f64 = 420.0;
#[cfg(windows)]
const REVEAL_SLIDE_DIP: f64 = 8.0;

#[cfg(windows)]
/// The four lines of the content view.
struct Lines<'a> {
    location: &'a str,
    temperature: &'a str,
    condition: &'a str,
    range: &'a str,
    /// The location glyph follows the city only for a real forecast.
    arrow: bool,
}

/// Reveal bookkeeping (`_hasWeatherData` and the reveal storyboard).
#[derive(Debug, Default)]
pub struct WeatherWidget {
    has_data: Cell<bool>,
    reveal_start: Cell<f64>,
}

fn now_ms() -> f64 {
    now_ticks() as f64 / 10_000.0
}

impl WeatherWidget {
#[cfg(windows)]
    /// Draws the widget for `feed` into the clock slot `area` (window pixels).
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub(super) fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, feed: &WeatherFeed) -> Result<()> {
        let now = now_ms();
        match feed.state() {
            WeatherState::Loading => {
                self.has_data.set(false);
                draw_skeleton(cx, area, now)
            }
            WeatherState::Ready(forecast) => {
                if !self.has_data.replace(true) {
                    self.reveal_start.set(now);
                }
                let elapsed = now - self.reveal_start.get();
                let opacity = Anim::new(0.0, 1.0, REVEAL_MS, Ease::ExpOut(5.0)).value(elapsed);
                let slide =
                    Anim::new(REVEAL_SLIDE_DIP, 0.0, REVEAL_MS, Ease::ExpOut(5.0)).value(elapsed);
                draw_forecast(&cx.faded(opacity as f32), area, &forecast, slide as f32)
            }
            state => {
                self.has_data.set(false);
                let enabled = state == WeatherState::Unavailable;
                draw_status(cx, area, enabled)
            }
        }
    }

    /// Marks the reveal as finished, so a single offscreen frame shows the forecast in full.
    pub(super) fn settle(&self) {
        self.has_data.set(true);
        self.reveal_start.set(now_ms() - REVEAL_MS);
    }
}

#[cfg(windows)]
/// Top-left of a block `height_dip` tall, vertically centred in `area`.
fn block_origin(cx: &DrawCx<'_>, area: D2D_RECT_F, height_dip: f32) -> (f32, f32) {
    let top = area.top + (area.bottom - area.top - height_dip * cx.scale) / 2.0;
    (area.left, top)
}

#[cfg(windows)]
fn draw_skeleton(cx: &DrawCx<'_>, area: D2D_RECT_F, now: f64) -> Result<()> {
    // Bars as `(top, width, height, corner radius, alpha)` in DIPs, stacked with the XAML margins.
    const BARS: [(f32, f32, f32, f32, u8); 4] = [
        (2.0, 68.0, 12.0, 6.0, 0x4D),
        (20.0, 52.0, 28.0, 7.0, 0x5E),
        (57.0, 80.0, 12.0, 6.0, 0x46),
        (73.0, 62.0, 10.0, 5.0, 0x38),
    ];
    let phase = now.rem_euclid(2.0 * SHIMMER_HALF_MS) / SHIMMER_HALF_MS;
    let t = if phase < 1.0 { phase } else { 2.0 - phase };
    let shimmer = SHIMMER_LOW + (1.0 - SHIMMER_LOW) * Ease::SineInOut.apply(t);
    let cx = cx.faded(shimmer as f32);
    let (left, top) = block_origin(&cx, area, 83.0);
    for (y, w, h, radius, alpha) in BARS {
        let rect = (left, top + y * cx.scale, w * cx.scale, h * cx.scale);
        cx.rounded_rect(rect, radius * cx.scale, Color(255, 255, 255, alpha))?;
    }
    Ok(())
}

#[cfg(windows)]
/// A single-line bold text block; `(size_dip, line_dip)` are its font size and line height.
fn line<'a>(
    content: &'a str,
    (size_dip, line_dip): (f32, f32),
    color: Color,
    cx: &DrawCx<'_>,
) -> FitText<'a> {
    FitText {
        text: content,
        size: size_dip * cx.scale,
        line_height: line_dip * cx.scale,
        weight: Weight::Bold,
        color,
        centered: false,
    }
}

#[cfg(windows)]
fn draw_forecast(
    cx: &DrawCx<'_>,
    area: D2D_RECT_F,
    forecast: &WeatherForecast,
    slide_dip: f32,
) -> Result<()> {
    let city = if forecast.city.trim().is_empty() {
        "\u{2014}"
    } else {
        forecast.city.as_str()
    };
    let temperature = format!("{}\u{b0}", forecast.temperature);
    let condition = i18n::tr(&forecast.localization_key);
    let range = i18n::tr("weather.highLow")
        .replacen("{0}", &forecast.high.to_string(), 1)
        .replacen("{1}", &forecast.low.to_string(), 1);
    let lines = Lines {
        location: city,
        temperature: &temperature,
        condition: &condition,
        range: &range,
        arrow: true,
    };
    draw_lines(cx, area, &lines, slide_dip)
}

#[cfg(windows)]
/// `ShowStatus`: why there is no forecast, with the temperature shown as `—°`.
fn draw_status(cx: &DrawCx<'_>, area: D2D_RECT_F, enabled: bool) -> Result<()> {
    let (title, hint) = if enabled {
        ("weather.unavailable", "weather.retryLater")
    } else {
        ("weather.disabled", "weather.enableInSettings")
    };
    let (title, hint) = (i18n::tr(title), i18n::tr(hint));
    let lines = Lines {
        location: &title,
        temperature: "\u{2014}\u{b0}",
        condition: &hint,
        range: "",
        arrow: false,
    };
    draw_lines(cx, area, &lines, 0.0)
}

#[cfg(windows)]
/// The 10-DIP location glyph with its left edge at `at.0` and vertical centre at `at.1`.
fn draw_location_arrow(cx: &DrawCx<'_>, at: (f32, f32)) -> Result<()> {
    let size = 10.0 * cx.scale;
    let view = Viewbox {
        canvas: (24.0, 24.0),
        dest: (at.0, at.1 - size / 2.0, size, size),
    };
    cx.icon_canvas(LOCATION_ARROW, &view, LOCATION_INK)
}

#[cfg(windows)]
fn draw_lines(cx: &DrawCx<'_>, area: D2D_RECT_F, lines: &Lines<'_>, slide_dip: f32) -> Result<()> {
    let (left, top) = block_origin(cx, area, 84.0);
    let y = |dip: f32, height: f32| top + (dip + slide_dip + height / 2.0) * cx.scale;
    let trimmed = |max_dip: f32| TextOptions {
        anchor: Anchor::Left,
        italic: false,
        max_width: Some(max_dip * cx.scale),
    };

    let location = line(lines.location, (11.5, 14.0), LOCATION_INK, cx);
    let city_width = cx.text_with(&location, (left, y(0.0, 14.0)), trimmed(CITY_MAX_DIP))?;
    if lines.arrow {
        draw_location_arrow(cx, (left + city_width + 5.0 * cx.scale, y(0.5, 14.0)))?;
    }

    let temp = line(lines.temperature, (31.0, 34.0), Color::WHITE, cx);
    cx.text_anchored(&temp, (left - cx.scale, y(16.0, 34.0)), Anchor::Left)?;

    let condition = line(lines.condition, (11.0, 13.0), CONDITION_INK, cx);
    cx.text_with(
        &condition,
        (left, y(58.0, 13.0)),
        trimmed(CONDITION_MAX_DIP),
    )?;

    if lines.range.is_empty() {
        return Ok(());
    }
    let range = line(lines.range, (10.5, 12.0), RANGE_INK, cx);
    cx.text_anchored(&range, (left, y(72.0, 12.0)), Anchor::Left)
}
