//! The shell's device-backed state: camera page, privacy dot, battery indicator, Bluetooth and weather,
//! with their live settings.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use vnotch_core::power::battery::{
    BatterySnapshot, BluetoothBatteryDevice, BluetoothDeviceType, detect_bluetooth_device_type,
    select_battery_source,
};
use vnotch_core::privacy::PrivacyIndicatorState;
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;
#[cfg(not(windows))]
use super::canvas::shim::Result;

use super::battery_status::{self, BatteryIndicator};
use super::camera_page::CameraPage;
use super::canvas::Canvas;
#[cfg(not(windows))]
use super::canvas::shim::D2D_RECT_F;
use super::charging_glance::ChargingGlance;
use super::privacy_dot::DotAnimation;
use super::shell::NotchSpace;
use super::tooltip::Tip;
use super::weather_widget::WeatherWidget;
use crate::batteryhub_feed::{BatteryHubFeed, WirelessDevice};
use crate::bluetooth_feed::BluetoothFeed;
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::power;
use crate::privacy_feed::PrivacyFeed;
use crate::ticks::now_ticks;
use crate::weather_feed::{WeatherFeed, WeatherSettings, WeatherState};

/// How often the battery is re-read; the C# module ticks every 15 s and on power events, which a
/// one-second poll covers.
const BATTERY_POLL_MS: f64 = 1_000.0;
/// How long an offscreen snapshot waits for the camera's first frame or failure.
const SNAPSHOT_CAMERA_WAIT: Duration = Duration::from_secs(6);
/// How long an offscreen snapshot waits for the first privacy report and weather fetch.
const SNAPSHOT_DATA_WAIT: Duration = Duration::from_secs(20);

fn now_ms() -> f64 {
    now_ticks() as f64 / 10_000.0
}

fn weather_settings(cfg: &NotchSettings) -> WeatherSettings {
    WeatherSettings {
        enabled: cfg.enable_weather,
        local_only: cfg.enable_local_only_mode,
        allow_online: cfg.allow_online_weather,
        city: cfg.manual_city.clone(),
    }
}

/// Whether the media page's expanded widget is the weather.
fn wants_weather(cfg: &NotchSettings) -> bool {
    cfg.enable_weather || cfg.expanded_widget.eq_ignore_ascii_case("weather")
}

/// Device feeds and their widgets.
pub struct Sensors {
    /// The Camera page.
    pub camera: CameraPage,
    privacy: PrivacyFeed,
    privacy_dot: DotAnimation,
    bluetooth: BluetoothFeed,
    /// `BatteryHub`'s wireless devices, read while the Battery Hub page is shown.
    batteryhub: BatteryHubFeed,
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
    weather_view: WeatherWidget,
}

impl Sensors {
    /// Starts the feeds the settings ask for.
    #[must_use]
    pub fn new(cfg: &NotchSettings) -> Self {
        let battery_source_set = !cfg.battery_device_id.is_empty();
        let sensors = Self {
            camera: CameraPage::new(&cfg.camera_device_id, cfg.enable_blur_effects),
            privacy: PrivacyFeed::start(cfg.enable_privacy_indicators),
            privacy_dot: DotAnimation::new(),
            bluetooth: BluetoothFeed::start(battery_source_set),
            batteryhub: BatteryHubFeed::start(false),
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
                wants_weather(cfg).then(|| WeatherFeed::start(weather_settings(cfg))),
            ),
            weather_view: WeatherWidget::default(),
        };
        sensors.poll_battery(now_ms());
        sensors
    }

    /// Applies the camera, privacy, battery and weather settings to the running feeds
    /// (`SettingsApplicationService.ApplyRuntimeSettings`). The island mode stays as started, like the
    /// window's composition.
    pub fn apply_settings(&self, cfg: &NotchSettings) {
        self.camera
            .apply_settings(&cfg.camera_device_id, cfg.enable_blur_effects);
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
            (true, Some(feed)) => feed.set_settings(weather_settings(cfg)),
            (true, None) => *weather = Some(WeatherFeed::start(weather_settings(cfg))),
            (false, _) => *weather = None,
        }
    }

    /// Whether the status row shows the battery (`ShowBatteryIndicator`).
    #[must_use]
    pub fn show_battery(&self) -> bool {
        self.show_battery.get()
    }

    /// The battery reading of the last poll, for the Controls page.
    #[must_use]
    pub fn battery_snapshot(&self) -> BatterySnapshot {
        self.battery_now.borrow().clone()
    }

    /// This PC's own battery reading of the last poll, for the Battery Hub; the battery source does not change it.
    #[must_use]
    pub fn system_battery_snapshot(&self) -> BatterySnapshot {
        self.system_battery.borrow().clone()
    }

    /// The Bluetooth devices with a battery reading, for the Battery Hub.
    #[must_use]
    pub fn bluetooth_battery_devices(&self) -> Vec<BluetoothBatteryDevice> {
        self.bluetooth.devices()
    }

    /// The wireless devices `BatteryHub` reports, for the Battery Hub.
    #[must_use]
    pub fn wireless_devices(&self) -> Vec<WirelessDevice> {
        self.batteryhub.devices()
    }

    /// Tells the Sensors whether the Battery Hub page is shown on an expanded notch; that page's feeds run only then.
    pub fn set_battery_page(&self, shown: bool) {
        self.battery_page.set(shown);
        self.sync_bluetooth();
        self.batteryhub.set_wanted(shown);
    }

    /// Keeps the Bluetooth refresh loop running while a battery source or the Battery Hub needs it.
    fn sync_bluetooth(&self) {
        self.bluetooth
            .set_wanted(self.battery_source_set.get() || self.battery_page.get());
    }

    /// Periodic work: re-reads the battery once a second.
    pub fn tick(&self) {
        let now = now_ms();
        if now - self.battery_polled_ms.get() >= BATTERY_POLL_MS {
            self.poll_battery(now);
        }
    }

    fn poll_battery(&self, now: f64) {
        self.battery_polled_ms.set(now);
        let system = power::battery_now();
        let snapshot = select_battery_source(
            &system,
            &self.battery_device_id.borrow(),
            &self.bluetooth.devices(),
        );
        *self.system_battery.borrow_mut() = system;
        self.battery.update(&snapshot);
        self.glance.observe(&snapshot, self.can_glance.get());
        *self.battery_now.borrow_mut() = snapshot;
    }

    /// The privacy state for the dot. While the camera preview runs its own use is not shown (C# `UpdatePrivacyIndicators`).
    #[must_use]
    pub fn privacy_state(&self) -> Option<PrivacyIndicatorState> {
        // The Sensors sample also carries the microphone and camera dots, to check the row keeps clear of them.
        if matches!(
            crate::debug_samples::pill_sample(),
            Some(super::pill_width::PillContent::Privacy | super::pill_width::PillContent::Sensors)
        ) {
            let in_use = PrivacyIndicatorState {
                microphone_in_use: true,
                camera_in_use: true,
                ..PrivacyIndicatorState::default()
            };
            return Some(in_use);
        }
        let mut state = self.privacy.latest()?;
        if self.camera.is_running() {
            state.camera_in_use = false;
            state.camera_consumers.clear();
        }
        Some(state)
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
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub fn draw_glance(&self, cx: &dyn Canvas, area: D2D_RECT_F) -> Result<()> {
        self.glance.draw(cx, area)
    }

    /// Whether the collapsed notch must keep repainting: the privacy dot changes, or the camera runs.
    #[must_use]
    pub fn wants_frames(&self) -> bool {
        let state = self.privacy_state().unwrap_or_default();
        let dot_busy = self.privacy_dot.update(&state);
        dot_busy || self.camera.wants_frames() || self.pill_weather_loading()
    }

    /// Draws the status-row battery at the top right of the expanded notch `space`.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub fn draw_battery(&self, cx: &dyn Canvas, space: &NotchSpace) -> Result<()> {
        self.battery.draw(cx, space, &self.battery_now.borrow())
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

    /// The tooltip of the battery indicator under `(x, y)` on a notch `width` DIPs wide.
    #[must_use]
    pub fn battery_tip(&self, x: f32, y: f32, width: f32) -> Option<Tip> {
        self.battery.tip((x, y), width, &self.battery_now.borrow())
    }

    /// Whether the battery saver is on: C# drives its reduced motion from it (`MainWindow.HandleBatteryUpdate`).
    #[must_use]
    pub fn battery_saver(&self) -> bool {
        self.battery_now.borrow().is_battery_saver
    }

    /// Retries the weather while no forecast shows (C# `WeatherWidget.RetryIfUnavailable`); `false` when there is
    /// nothing to retry.
    pub fn retry_weather(&self) -> bool {
        self.weather
            .borrow()
            .as_ref()
            .is_some_and(WeatherFeed::retry_if_unavailable)
    }

    /// Draws the weather widget into the clock slot `area`; returns `false` when the expanded widget
    /// is not the weather, so the clock draws instead.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    #[cfg(windows)]
    pub fn draw_weather(&self, cx: &DrawCx<'_>, area: D2D_RECT_F) -> Result<bool> {
        let weather = self.weather.borrow();
        let Some(feed) = weather.as_ref() else {
            return Ok(false);
        };
        self.weather_view.draw(cx, area, feed)?;
        Ok(true)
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
    pub fn weather_temp_left(&self, cx: &dyn Canvas, area: D2D_RECT_F) -> Result<Option<f32>> {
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
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub fn draw_weather_glance(&self, cx: &dyn Canvas, area: D2D_RECT_F) -> Result<bool> {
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

    /// Draws the weather of the music pill (Island's music layout): the glyph beside the clock and the temperature
    /// at the right. Nothing is drawn until the weather is loaded.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub fn draw_music_weather(&self, cx: &dyn Canvas, area: D2D_RECT_F) -> Result<()> {
        let Some(forecast) = self.pill_forecast() else {
            if self.pill_weather_loading() {
                let (glyph, temp) = super::music_pill::weather_areas(area, cx.scale());
                super::weather_glance::draw_glyph_skeleton(cx, glyph)?;
                super::weather_glance::draw_temp_skeleton(cx, temp)?;
            }
            return Ok(());
        };
        let (glyph, mut temp) = super::music_pill::weather_areas(area, cx.scale());
        // The reference's `0°` is one digit; wider readings (`17°`, `-3°`) grow to the right so they never touch the glyph.
        let mut sample = forecast.clone();
        sample.temperature = 0;
        let grow = super::weather_glance::temp_left(cx, temp, &sample)?
            - super::weather_glance::temp_left(cx, temp, &forecast)?;
        temp.right += grow;
        super::weather_glance::draw_glyph(cx, glyph, &forecast)?;
        super::weather_glance::draw_temp(cx, temp, &forecast)
    }

    /// Draws the privacy dot in the collapsed notch `area`; `keep_left_of` is the temperature's left edge, if shown.
    ///
    /// # Errors
    /// Returns the failing Direct2D call.
    pub fn draw_collapsed(
        &self,
        cx: &dyn Canvas,
        area: D2D_RECT_F,
        keep_left_of: Option<f32>,
    ) -> Result<()> {
        let state = self.privacy_state().unwrap_or_default();
        self.privacy_dot.draw(cx, (area, keep_left_of), &state)
    }

    /// Loads what the offscreen snapshot draws: the privacy report, the weather and, when `camera` is
    /// the page shown, the camera's first frame.
    pub fn prepare_snapshot(&self, camera: bool) {
        let privacy = self
            .privacy
            .wait_first(SNAPSHOT_DATA_WAIT)
            .unwrap_or_default();
        self.privacy_dot.settle(&privacy);
        if let Some(weather) = self.weather.borrow().as_ref() {
            weather.wait_settled(SNAPSHOT_DATA_WAIT);
            self.weather_view.settle();
        }
        if camera {
            self.camera.prepare_snapshot(SNAPSHOT_CAMERA_WAIT);
        }
    }
}
