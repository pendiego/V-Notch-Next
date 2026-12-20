//! The shell's device-backed state: privacy dot, battery indicator, Bluetooth and weather,
//! with their live settings.

use std::cell::{Cell, RefCell};

use super::canvas::shim::Result;
use vnotch_core::power::battery::{
    BatterySnapshot, BluetoothDeviceType, detect_bluetooth_device_type, select_battery_source,
};
use vnotch_core::privacy::PrivacyIndicatorState;
use vnotch_core::settings::model::NotchSettings;

use super::battery_status::{self, BatteryIndicator};
use super::canvas::Canvas;
use super::canvas::shim::RectF;
use super::charging_glance::ChargingGlance;
use super::notch_chrome::NotchSpace;
use super::privacy_dot::DotAnimation;
use crate::bluetooth_feed::BluetoothFeed;
use crate::power;
use crate::privacy_feed::PrivacyFeed;
use crate::ticks::now_ticks;
use crate::weather_feed::{WeatherFeed, WeatherSettings, WeatherState};

/// How often the battery is re-read; the C# module ticks every 15 s and on power events, which a
/// one-second poll covers.
const BATTERY_POLL_MS: f64 = 1_000.0;

fn now_ms() -> f64 {
    now_ticks() as f64 / 10_000.0
}

fn weather_settings(cfg: &NotchSettings, city: String) -> WeatherSettings {
    WeatherSettings {
        enabled: cfg.enable_weather,
        local_only: cfg.enable_local_only_mode,
        allow_online: cfg.allow_online_weather,
        city,
        pause_on_saver: cfg.pause_refresh_on_battery_saver,
    }
}

/// Whether the media page's expanded widget is the weather.
fn wants_weather(cfg: &NotchSettings) -> bool {
    cfg.enable_weather || cfg.expanded_widget.eq_ignore_ascii_case("weather")
}

/// Device feeds and their widgets.
pub struct Sensors {
    privacy: PrivacyFeed,
    privacy_dot: DotAnimation,
    bluetooth: BluetoothFeed,
    /// Whether a Bluetooth device is the battery source (`BatteryDeviceId` set).
    battery_source_set: Cell<bool>,
    /// Whether the Battery Hub page is shown on an expanded notch; the Bluetooth list then refreshes too.
    battery_page: Cell<bool>,
    battery: BatteryIndicator,
    glance: ChargingGlance,
    can_glance: Cell<bool>,
    battery_now: RefCell<BatterySnapshot>,
    /// This PC's own battery reading of the last poll, whatever the battery source is.
    system_battery: RefCell<BatterySnapshot>,
    battery_polled_ms: Cell<f64>,
    battery_device_id: RefCell<String>,
    show_battery: Cell<bool>,
    weather: RefCell<Option<WeatherFeed>>,
}

impl Sensors {
    /// Starts the feeds the settings ask for.
    #[must_use]
    pub fn new(cfg: &NotchSettings) -> Self {
        let battery_source_set = !cfg.battery_device_id.is_empty();
        let sensors = Self {
            privacy: PrivacyFeed::start(cfg.enable_privacy_indicators),
            privacy_dot: DotAnimation::new(),
            bluetooth: BluetoothFeed::start(battery_source_set),
            battery_source_set: Cell::new(battery_source_set),
            battery_page: Cell::new(false),
            battery: BatteryIndicator::default(),
            glance: ChargingGlance::default(),
            can_glance: Cell::new(false),
            battery_now: RefCell::new(BatterySnapshot::default()),
            system_battery: RefCell::new(BatterySnapshot::default()),
            battery_polled_ms: Cell::new(f64::NEG_INFINITY),
            battery_device_id: RefCell::new(cfg.battery_device_id.clone()),
            show_battery: Cell::new(cfg.show_battery_indicator),
            weather: RefCell::new(
                wants_weather(cfg)
                    .then(|| WeatherFeed::start(weather_settings(cfg, cfg.manual_city.clone()))),
            ),
        };
        sensors.poll_battery(now_ms());
        sensors
    }

    /// Applies the camera, privacy, battery and weather settings to the running feeds
    /// (`SettingsApplicationService.ApplyRuntimeSettings`). The island mode stays as started, like the
    /// window's composition.
    pub fn apply_settings(&self, cfg: &NotchSettings) {
        self.privacy.set_enabled(cfg.enable_privacy_indicators);
        self.battery_source_set
            .set(!cfg.battery_device_id.is_empty());
        self.sync_bluetooth();
        self.show_battery.set(cfg.show_battery_indicator);
        if *self.battery_device_id.borrow() != cfg.battery_device_id {
            cfg.battery_device_id
                .clone_into(&mut self.battery_device_id.borrow_mut());
            self.poll_battery(now_ms());
        }
        let mut weather = self.weather.borrow_mut();
        match (wants_weather(cfg), weather.as_ref()) {
            (true, Some(feed)) => {
                feed.set_settings(weather_settings(
                    cfg,
                    crate::settings_ui::live::baseline().manual_city,
                ));
            }
            (true, None) => {
                *weather = Some(WeatherFeed::start(weather_settings(
                    cfg,
                    crate::settings_ui::live::baseline().manual_city,
                )));
            }
            (false, _) => *weather = None,
        }
    }

    /// Whether the status row shows the battery (`ShowBatteryIndicator`).
    #[must_use]
    pub fn show_battery(&self) -> bool {
        self.show_battery.get()
    }

    #[must_use]
    pub fn battery_present(&self) -> bool {
        self.show_battery.get() && self.battery_now.borrow().has_battery
    }

    /// The battery reading of the last poll, for the Controls page.
    #[must_use]
    pub fn battery_snapshot(&self) -> BatterySnapshot {
        self.battery_now.borrow().clone()
    }

    /// Keeps the Bluetooth refresh loop running while a battery source or the Battery Hub needs it.
    fn sync_bluetooth(&self) {
        self.bluetooth
            .set_wanted(self.battery_source_set.get() || self.battery_page.get());
    }

    /// Periodic work: re-reads the battery once a second.
    pub fn tick(&self) {
        let now = now_ms();
        self.update_meeting(now);
        if now - self.battery_polled_ms.get() >= BATTERY_POLL_MS {
            self.poll_battery(now);
        }
    }

    fn update_meeting(&self, now: f64) {
        let state = self.privacy_state();
        let consumers: &[String] = state
            .as_ref()
            .filter(|s| s.microphone_in_use)
            .map_or(&[], |s| s.microphone_consumers.as_slice());
        let browser_call = consumers
            .iter()
            .any(|c| vnotch_core::meeting::is_browser(c));
        crate::calendar_feed::set_call_active(browser_call);
        let in_call = consumers
            .iter()
            .any(|c| vnotch_core::meeting::is_call_app(c))
            || (browser_call && crate::calendar_feed::join_now(crate::local_time::now_unix_sec()));
        crate::widgets::meeting_glance::update(in_call, now);
    }

    fn poll_battery(&self, now: f64) {
        self.battery_polled_ms.set(now);
        let system = power::battery_now();
        let devices = power::fake_bluetooth_devices(crate::local_time::now_unix_sec())
            .unwrap_or_else(|| self.bluetooth.devices());
        let snapshot = select_battery_source(&system, &self.battery_device_id.borrow(), &devices);
        *self.system_battery.borrow_mut() = system;
        self.battery.update(&snapshot);
        self.glance.observe(&self.system_battery.borrow(), self.can_glance.get());
        *self.battery_now.borrow_mut() = snapshot;
    }

    /// The privacy state for the dot.
    #[must_use]
    pub fn privacy_state(&self) -> Option<PrivacyIndicatorState> {
        // The Sensors and Meeting samples also carry the microphone and camera dots: a call always has the microphone open.
        if matches!(
            crate::debug_samples::pill_sample(),
            Some(
                super::pill_width::PillContent::Privacy
                    | super::pill_width::PillContent::Sensors
                    | super::pill_width::PillContent::Meeting
            )
        ) {
            let in_use = PrivacyIndicatorState {
                microphone_in_use: true,
                camera_in_use: true,
                ..PrivacyIndicatorState::default()
            };
            return Some(in_use);
        }
        self.privacy.latest()
    }

    /// Whether the notch rests collapsed with no animation; the privacy dot shows only then.
    pub fn set_compact(&self, compact: bool) {
        self.privacy_dot.set_compact(compact);
    }

    /// Whether a plug or unplug may show the charging glance now: the notch rests collapsed and no
    /// greeting plays.
    pub fn set_can_glance(&self, can: bool) {
        self.can_glance.set(can);
    }

    /// Ends the charging glance at once.
    pub fn cancel_glance(&self) {
        self.glance.cancel();
    }

    /// Whether the charging glance occupies the collapsed pill.
    #[must_use]
    pub fn glance_visible(&self) -> bool {
        self.glance.is_visible()
    }

    /// Draws the charging glance in the collapsed notch `area`.
    ///
    /// # Errors
    /// Returns the failing painter call.
    pub fn draw_glance(&self, cx: &dyn Canvas, area: RectF) -> Result<()> {
        self.glance.draw(cx, area)
    }

    /// Whether the collapsed notch must keep repainting: the privacy dot changes, or the camera runs.
    #[must_use]
    pub fn wants_frames(&self) -> bool {
        let state = self.privacy_state().unwrap_or_default();
        let dot_busy = self.privacy_dot.update(&state);
        dot_busy || self.pill_weather_loading()
    }

    /// Draws the status-row battery at the top right of the expanded notch `space`.
    ///
    /// # Errors
    /// Returns the failing painter call.
    pub fn draw_battery(&self, cx: &dyn Canvas, space: &NotchSpace) -> Result<()> {
        self.battery.draw(cx, space, &self.battery_now.borrow())
    }

    /// The battery indicator's far pointer edge from its last draw; the nav row's content ends before it.
    #[must_use]
    pub fn battery_far(&self) -> Option<f32> {
        self.battery.far()
    }

    /// Opens the battery's Windows page when `(x, y)` is on the indicator (C# `Battery_Click`). Returns whether the
    /// press was on it.
    #[must_use]
    pub fn press_battery(&self, x: f32, y: f32, width: f32) -> bool {
        if !self.battery.hit(x, y, width) {
            return false;
        }
        battery_status::open_page(&self.battery_now.borrow());
        true
    }

    /// Whether the battery saver is on: C# drives its reduced motion from it (`MainWindow.HandleBatteryUpdate`).
    #[must_use]
    pub fn battery_saver(&self) -> bool {
        self.battery_now.borrow().is_battery_saver
    }

    /// The weather feed's state; `None` while no feed runs (the weather is neither on nor the expanded widget).
    pub(crate) fn weather_state(&self) -> Option<WeatherState> {
        self.weather.borrow().as_ref().map(WeatherFeed::state)
    }

    /// The forecast to show in the pill, when the weather is loaded.
    pub(crate) fn pill_forecast(&self) -> Option<vnotch_core::power::weather::WeatherForecast> {
        if crate::debug_samples::pill_sample().is_some() {
            return Some(crate::debug_samples::pill_forecast());
        }
        match self.weather.borrow().as_ref().map(WeatherFeed::state) {
            Some(WeatherState::Ready(forecast)) => Some(forecast),
            _ => None,
        }
    }

    /// Whether the folded pill shows weather placeholders: the pill weather is on and the first forecast is pending.
    pub(crate) fn pill_weather_loading(&self) -> bool {
        crate::settings_ui::live::current().pill_show_weather
            && matches!(
                self.weather.borrow().as_ref().map(WeatherFeed::state),
                Some(WeatherState::Loading)
            )
    }

    /// The charge of the headphones, when a connected Bluetooth headset reports one.
    pub(crate) fn headphones_battery(&self) -> Option<i32> {
        self.bluetooth
            .devices()
            .iter()
            .find(|d| {
                d.has_reading()
                    && detect_bluetooth_device_type(&d.name) == BluetoothDeviceType::Headphones
            })
            .map(|d| d.percentage)
    }

    /// Left edge of the folded pill's temperature, in window pixels, when the weather glance shows it.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` call.
    pub fn weather_temp_left(&self, cx: &dyn Canvas, area: RectF) -> Result<Option<f32>> {
        let Some(forecast) = self.pill_forecast() else {
            return Ok(None);
        };
        let left = super::weather_glance::temp_left(cx, area, &forecast)?;
        Ok(Some(left))
    }

    /// Draws the folded pill's weather: the glyph at the left end and the temperature at the right. A part is left
    /// out when it would touch the centred clock. Returns whether the weather is loaded.
    ///
    /// # Errors
    /// Returns the failing painter call.
    pub fn draw_weather_glance(&self, cx: &dyn Canvas, area: RectF) -> Result<bool> {
        let loading = self.pill_weather_loading();
        let forecast = self.pill_forecast();
        if forecast.is_none() && !loading {
            return Ok(false);
        }
        let cfg = crate::settings_ui::live::current();
        let chars = super::pill_layout::clock_chars(&cfg);
        let s = cx.scale();
        let glyph_end =
            super::pill_layout::left_edge(area, s) + super::weather_glance::GLYPH_DIP * s;
        if super::pill_layout::room_before_clock(area, s, glyph_end, chars) > 0.0 {
            match &forecast {
                Some(f) => super::weather_glance::draw_glyph(cx, area, f)?,
                None => super::weather_glance::draw_glyph_skeleton(cx, area)?,
            }
        }
        let temp_left = match &forecast {
            Some(f) => super::weather_glance::temp_left(cx, area, f)?,
            None => super::weather_glance::skeleton_temp_left(area, s),
        };
        if super::pill_layout::room_after_clock(area, s, temp_left, chars) > 0.0 {
            match &forecast {
                Some(f) => super::weather_glance::draw_temp(cx, area, f)?,
                None => super::weather_glance::draw_temp_skeleton(cx, area)?,
            }
        }
        Ok(true)
    }

    pub(crate) fn music_weather(&self) -> super::music_pill::Weather {
        use super::music_pill::Weather;
        match self.pill_forecast() {
            Some(forecast) => Weather::Ready(forecast),
            None if self.pill_weather_loading() => Weather::Loading,
            None => Weather::Hidden,
        }
    }

    /// Draws the privacy dot in the collapsed notch `area`; `keep_left_of` is the temperature's left edge, if shown.
    ///
    /// # Errors
    /// Returns the failing painter call.
    pub fn draw_collapsed(
        &self,
        cx: &dyn Canvas,
        area: RectF,
        keep_left_of: Option<f32>,
    ) -> Result<()> {
        let state = self.privacy_state().unwrap_or_default();
        self.privacy_dot.draw(cx, (area, keep_left_of), &state)
    }
}
