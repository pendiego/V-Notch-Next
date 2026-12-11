//! The Media page's widget slot when it shows the system monitor, the AI usage stat or the weather
//! (`ui/notch/pages/media_slots.slint`). The models are the Direct2D widgets' (`widgets/system_monitor_widget.rs`,
//! `widgets/ai_stat_widget/view.rs`, `widgets/weather_widget.rs`); this pushes their values to [`MediaSlotBridge`].

use std::cell::RefCell;

use slint::ComponentHandle;
use vnotch_core::power::WeatherForecast;

use super::face::Slot;
use crate::easing::{Anim, Ease};
use crate::slint_ui::generated::{
    MediaBridge, MediaSlotBridge, MediaSysmon, MediaWeather, NotchWindow,
};
use crate::weather_feed::WeatherState;
use crate::widgets::ai_stat_widget::view::{AiStat, StatInput};
use crate::widgets::system_monitor_widget::{Presence, SystemMonitor};
use crate::{i18n, local_time};

/// The weather reveal: 420 ms, exponential out, sliding up from 8 DIPs (`weather_widget.rs`).
const REVEAL_MS: f64 = 420.0;
const REVEAL_SLIDE_DIP: f64 = 8.0;
/// The loading skeleton breathes `0.55 -> 1` and back, 950 ms each way.
const SHIMMER_HALF_MS: f64 = 950.0;
const SHIMMER_LOW: f64 = 0.55;

thread_local! {
    /// The weather the folded pill's feed last reported; `None` while no feed runs (the slot then shows the clock).
    static WEATHER: RefCell<Option<WeatherState>> = const { RefCell::new(None) };
}

/// Hands the Media page the weather state of the notch's one weather feed. Called by the shell each frame the Media
/// page shows.
pub(crate) fn set_weather(state: Option<WeatherState>) {
    WEATHER.with(|w| *w.borrow_mut() = state);
}

/// The slot widgets' motion state.
#[derive(Default)]
pub(super) struct Slots {
    sysmon: SystemMonitor,
    ai: AiStat,
    /// When the forecast was first shown, for its reveal.
    weather_since: Option<f64>,
}

impl Slots {
    /// Pushes the content of `slot` when it is one of the three, and returns whether it still moves; `None` for the
    /// other slots (and the weather without a feed, which shows the analog face), which the page draws itself.
    /// Bars jump in a snapshot.
    pub(super) fn push(&mut self, ui: &NotchWindow, slot: Slot, now: f64) -> Option<bool> {
        let (media, slots) = (
            ui.global::<MediaBridge<'_>>(),
            ui.global::<MediaSlotBridge<'_>>(),
        );
        let reduce = ui.get_snapshot();
        let presence = |on: bool| Presence {
            shown: on,
            reduce_motion: reduce,
        };
        self.sysmon.tick(presence(slot == Slot::SysMon));
        self.ai.set_shown(presence(slot == Slot::AiUsage), now);
        match slot {
            Slot::SysMon => Some(self.push_sysmon(&slots, now)),
            Slot::AiUsage => Some(self.push_ai(&slots, reduce, now)),
            Slot::Weather => {
                let busy = self.push_weather(&slots, now);
                media.set_slot(if busy.is_some() { "weather" } else { "analog" }.into());
                busy
            }
            _ => {
                self.weather_since = None;
                None
            }
        }
    }

    /// The page left the screen: the system monitor drops its counters and the AI stat reveals again next time.
    pub(super) fn hide(&mut self) {
        let off = Presence {
            shown: false,
            reduce_motion: false,
        };
        self.sysmon.tick(off);
        self.ai.set_shown(off, 0.0);
        self.weather_since = None;
    }

    fn push_sysmon(&self, bridge: &MediaSlotBridge<'_>, now: f64) -> bool {
        let ([cpu, ram, down, up], [cpu_fill, ram_fill]) = self.sysmon.readout(now);
        bridge.set_sysmon(MediaSysmon {
            cpu: cpu.into(),
            ram: ram.into(),
            down: down.into(),
            up: up.into(),
            cpu_fill,
            ram_fill,
        });
        // A new sample arrives every second.
        true
    }

    fn push_ai(&mut self, bridge: &MediaSlotBridge<'_>, reduce: bool, now: f64) -> bool {
        let model = super::super::ai_usage::shared_feed().model();
        let ticks = local_time::now_dotnet_ticks();
        if self.ai.needs_frame(&model, ticks, now) {
            let input = StatInput {
                model: &model,
                now: ticks,
                compact: crate::settings_ui::live::current().ai_usage_compact,
                reduce,
            };
            bridge.set_stat(self.ai.frame(&input, now));
        }
        // The texts follow the clock.
        true
    }

    /// The weather; `None` when no feed runs.
    fn push_weather(&mut self, bridge: &MediaSlotBridge<'_>, now: f64) -> Option<bool> {
        let state = WEATHER.with(|w| w.borrow().clone())?;
        let (view, busy) = match state {
            WeatherState::Loading => {
                self.weather_since = None;
                let phase = now.rem_euclid(2.0 * SHIMMER_HALF_MS) / SHIMMER_HALF_MS;
                let t = if phase < 1.0 { phase } else { 2.0 - phase };
                let shimmer = SHIMMER_LOW + (1.0 - SHIMMER_LOW) * Ease::SineInOut.apply(t);
                let view = MediaWeather {
                    state: 0,
                    shimmer: narrow(shimmer),
                    ..MediaWeather::default()
                };
                (view, true)
            }
            WeatherState::Ready(forecast) => {
                let since = *self.weather_since.get_or_insert(now);
                let elapsed = now - since;
                let ease = Ease::ExpOut(5.0);
                let opacity = Anim::new(0.0, 1.0, REVEAL_MS, ease).value(elapsed);
                let slide = Anim::new(REVEAL_SLIDE_DIP, 0.0, REVEAL_MS, ease).value(elapsed);
                let view = MediaWeather {
                    opacity: narrow(opacity),
                    slide: narrow(slide),
                    ..forecast_view(&forecast)
                };
                (view, elapsed < REVEAL_MS)
            }
            other => {
                self.weather_since = None;
                (status_view(other == WeatherState::Unavailable), false)
            }
        };
        bridge.set_weather(view);
        Some(busy)
    }
}

/// A forecast's four lines (`weather_widget::draw_forecast`).
fn forecast_view(forecast: &WeatherForecast) -> MediaWeather {
    let city = if forecast.city.trim().is_empty() {
        "\u{2014}"
    } else {
        forecast.city.as_str()
    };
    let range = i18n::tr("weather.highLow")
        .replacen("{0}", &forecast.high.to_string(), 1)
        .replacen("{1}", &forecast.low.to_string(), 1);
    MediaWeather {
        state: 1,
        location: city.into(),
        temperature: format!("{}\u{b0}", forecast.temperature).into(),
        condition: i18n::tr(&forecast.localization_key).into(),
        range: range.into(),
        arrow: true,
        opacity: 1.0,
        ..MediaWeather::default()
    }
}

/// Why there is no forecast (`weather_widget::draw_status`): weather unavailable when `enabled`, else off.
fn status_view(enabled: bool) -> MediaWeather {
    let (title, hint) = if enabled {
        ("weather.unavailable", "weather.retryLater")
    } else {
        ("weather.disabled", "weather.enableInSettings")
    };
    MediaWeather {
        state: 2,
        location: i18n::tr(title).into(),
        temperature: "\u{2014}\u{b0}".into(),
        condition: i18n::tr(hint).into(),
        opacity: 1.0,
        ..MediaWeather::default()
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "opacities and DIP offsets fit in f32"
)]
const fn narrow(value: f64) -> f32 {
    value as f32
}
