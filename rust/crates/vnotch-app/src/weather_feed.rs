//! Background weather fetch for the weather widget, through the FFI weather host (Open-Meteo and ipwho.is).
//!
//! Timing: the first fetch starts at once on the worker thread (the C# `WeatherModule` waited a random 1-60 s),
//! then the forecast refreshes every 15-18 min. A failed fetch reports "unavailable" and retries once the host allows it (its backoff, at least a minute for network errors).
//! The last forecast and IP location are kept on disk: the next launch shows that forecast at once and skips the
//! `ipwho.is` lookup, while the fresh fetch runs behind it.
//! Settings changes go through the host's `decide_weather_settings_change`: turning weather on or
//! changing the city refreshes at once, turning it off clears the forecast.

#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use std::thread;
#[cfg(windows)]
use std::thread::Thread;
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;

#[cfg(windows)]
use serde::{Deserialize, Serialize};
use vnotch_core::power::WeatherForecast;
#[cfg(windows)]
use vnotch_core::power::{ResolvedLocation, WeatherAction};
#[cfg(windows)]
use vnotch_rust::sys::m05::weather::{WeatherEngineHost, WeatherHostSettings};

#[cfg(windows)]
use crate::log;

/// Base refresh period (`TickInterval` = 15 min plus up to 3 min of jitter).
#[cfg(windows)]
const REFRESH_BASE: Duration = Duration::from_mins(15);
#[cfg(windows)]
const REFRESH_JITTER_SECS: f64 = 180.0;
/// Wait before fetching again after a failure that left no cooldown on the host (the host's own backoff and
/// `Retry-After` otherwise set the wait, since it will not touch the network sooner).
#[cfg(windows)]
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(30);

#[cfg(windows)]
const CACHE_FILE: &str = "weather-cache.json";
/// A saved forecast older than this is not shown at launch.
#[cfg(windows)]
const CACHE_MAX_AGE_MS: i64 = 6 * 60 * 60 * 1000;
/// A saved IP location older than this is looked up again (the network may have changed).
#[cfg(windows)]
const LOCATION_MAX_AGE_MS: i64 = 2 * 60 * 60 * 1000;

/// The forecast and IP location of the last successful fetch.
#[cfg(windows)]
#[derive(Serialize, Deserialize)]
struct DiskCache {
    saved_ms: i64,
    /// The configured city the forecast is for; empty means the IP-resolved one.
    city: String,
    forecast: WeatherForecast,
    /// The IP location and when `ipwho.is` resolved it, kept as it was resolved so it ages out for good.
    location: Option<(ResolvedLocation, i64)>,
}

#[cfg(windows)]
fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0))
}

#[cfg(windows)]
fn cache_path() -> Option<PathBuf> {
    crate::settings::local_dir().map(|dir| dir.join(CACHE_FILE))
}

#[cfg(windows)]
/// The saved fetch when it is for `city` and recent enough to show.
fn load_cache(city: &str) -> Option<DiskCache> {
    let saved: DiskCache = serde_json::from_slice(&std::fs::read(cache_path()?).ok()?).ok()?;
    let age = unix_ms() - saved.saved_ms;
    ((0..=CACHE_MAX_AGE_MS).contains(&age) && saved.city == city.trim()).then_some(saved)
}

#[cfg(windows)]
fn save_cache(city: &str, forecast: &WeatherForecast, location: Option<(ResolvedLocation, i64)>) {
    let Some(path) = cache_path() else {
        return;
    };
    let saved = DiskCache {
        saved_ms: unix_ms(),
        city: city.trim().to_owned(),
        forecast: forecast.clone(),
        location,
    };
    let tmp = path.with_extension("tmp");
    let written = serde_json::to_vec(&saved)
        .map_err(|e| e.to_string())
        .and_then(|bytes| std::fs::write(&tmp, bytes).map_err(|e| e.to_string()))
        .and_then(|()| std::fs::rename(&tmp, &path).map_err(|e| e.to_string()));
    if let Err(e) = written {
        log::error("WEATHER", &format!("saving the forecast cache failed: {e}"));
    }
}

#[cfg(windows)]
/// Shows the saved forecast for `city` and seeds the saved IP location, so launch needs no round trip to show it.
fn restore_cache(shared: &Shared, host: &WeatherEngineHost, city: &str) {
    let Some(saved) = load_cache(city) else {
        return;
    };
    if city.trim().is_empty()
        && let Some((location, resolved_ms)) = saved.location
        && (0..=LOCATION_MAX_AGE_MS).contains(&(unix_ms() - resolved_ms))
    {
        host.seed_ip_location(location, resolved_ms);
    }
    log::info("WEATHER", "showing the saved forecast");
    publish(shared, WeatherState::Ready(saved.forecast));
}

/// What the weather widget shows.
#[derive(Debug, Clone, PartialEq)]
pub enum WeatherState {
    /// Weather is off, or online weather is blocked by the privacy settings.
    Off,
    /// No forecast yet.
    Loading,
    /// The latest forecast.
    Ready(WeatherForecast),
    /// The last fetch failed; the widget says to retry later.
    Unavailable,
}

/// The weather settings the feed needs (`EnableWeather`, `EnableLocalOnlyMode`, `AllowOnlineWeather`, `ManualCity`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeatherSettings {
    /// Weather widget enabled.
    pub enabled: bool,
    /// Local-only mode blocks every online request.
    pub local_only: bool,
    /// Online weather allowed.
    pub allow_online: bool,
    /// Configured city; empty resolves the location from the IP address.
    pub city: String,
    /// Pause automatic refreshes while Windows Battery Saver is on.
    pub pause_on_saver: bool,
}

impl WeatherSettings {
    /// Whether the widget may fetch at all (`WeatherWidgetView.ApplySettings` argument).
    #[must_use]
    pub const fn allowed(&self) -> bool {
        self.enabled && !self.local_only && self.allow_online
    }

    #[cfg(windows)]
    fn host(&self) -> WeatherHostSettings {
        WeatherHostSettings {
            enable_weather: self.enabled,
            local_only: self.local_only,
            allow_online: self.allow_online,
            city: self.city.clone(),
            last_refresh_ms: 0,
            now_ms: 0,
            disable_background_actor: true,
        }
    }
}

#[cfg(windows)]
struct Shared {
    state: Mutex<WeatherState>,
    pending: Mutex<Option<WeatherSettings>>,
    retry: AtomicBool,
    stopped: AtomicBool,
}

#[cfg(windows)]
/// Holds the shared weather state; the fetch loop runs on its own thread.
pub struct WeatherFeed {
    shared: Arc<Shared>,
    worker: Thread,
}

#[cfg(windows)]
impl WeatherFeed {
    /// Starts the fetch loop for `settings`.
    #[must_use]
    pub fn start(settings: WeatherSettings) -> Self {
        let initial = if settings.allowed() {
            WeatherState::Loading
        } else {
            WeatherState::Off
        };
        let shared = Arc::new(Shared {
            state: Mutex::new(initial),
            pending: Mutex::new(None),
            retry: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
        });
        let worker_shared = Arc::clone(&shared);
        let worker = thread::spawn(move || run(&worker_shared, &settings))
            .thread()
            .clone();
        Self { shared, worker }
    }

    /// The current state.
    #[must_use]
    pub fn state(&self) -> WeatherState {
        self.shared
            .state
            .lock()
            .map_or(WeatherState::Off, |s| s.clone())
    }

    /// Applies changed weather settings (`WeatherModule.OnSettingsChanged`).
    pub fn set_settings(&self, settings: WeatherSettings) {
        if let Ok(mut pending) = self.shared.pending.lock() {
            *pending = Some(settings);
        }
        self.worker.unpark();
    }
}

#[cfg(windows)]
impl Drop for WeatherFeed {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        self.worker.unpark();
    }
}

#[cfg(windows)]
fn run(shared: &Shared, initial: &WeatherSettings) {
    if shared.stopped.load(Ordering::Acquire) {
        return;
    }
    let host = WeatherEngineHost::for_session(0);
    let _ = host.apply_settings(initial.host());
    let allowed = initial.allowed();
    if allowed {
        restore_cache(shared, &host, &initial.city);
    }
    let mut schedule = Schedule {
        allowed,
        city: initial.city.clone(),
        pause_on_saver: initial.pause_on_saver,
        forced: false,
        next_fetch: allowed.then(Instant::now),
    };
    while !shared.stopped.load(Ordering::Acquire) {
        let pending = shared.pending.lock().ok().and_then(|mut p| p.take());
        if let Some(settings) = pending {
            apply_pending(shared, &host, &settings, &mut schedule);
        }
        if shared.retry.swap(false, Ordering::AcqRel) && schedule.allowed {
            schedule.next_fetch = Some(Instant::now());
            schedule.forced = true;
        }
        if shared.stopped.load(Ordering::Acquire) {
            break;
        }
        match schedule.next_fetch {
            Some(at) if at <= Instant::now() => {
                let waiting_for_saver = schedule.pause_on_saver
                    && !schedule.forced
                    && crate::power::battery_now().is_battery_saver
                    && shared
                        .state
                        .lock()
                        .is_ok_and(|s| matches!(&*s, WeatherState::Ready(_)));
                if waiting_for_saver {
                    schedule.next_fetch = Some(Instant::now() + REFRESH_BASE);
                } else {
                    schedule.forced = false;
                    fetch_and_schedule(&host, shared, &mut schedule);
                }
            }
            Some(at) => thread::park_timeout(at - Instant::now()),
            None => thread::park(),
        }
    }
}

#[cfg(windows)]
/// Whether the worker may fetch, and when it next does.
struct Schedule {
    allowed: bool,
    /// The configured city fetches are for.
    city: String,
    /// Pause automatic refreshes while Battery Saver is on.
    pause_on_saver: bool,
    /// A manual refresh or retry skips the Battery Saver pause.
    forced: bool,
    next_fetch: Option<Instant>,
}

#[cfg(windows)]
/// Fetches now, then schedules the next fetch: the refresh period after a forecast, else when the host allows
/// another try (its backoff or `Retry-After`).
fn fetch_and_schedule(host: &WeatherEngineHost, shared: &Shared, schedule: &mut Schedule) {
    let delay = if fetch_once(host, shared, &schedule.city) {
        REFRESH_BASE + jittered(0.0, REFRESH_JITTER_SECS)
    } else {
        host.retry_after().unwrap_or(RETRY_AFTER_FAILURE) + Duration::from_secs(1)
    };
    schedule.next_fetch = Some(Instant::now() + delay);
}

#[cfg(windows)]
/// Applies settings changed while the worker ran: off stops fetching, a start or refresh fetches now.
fn apply_pending(
    shared: &Shared,
    host: &WeatherEngineHost,
    settings: &WeatherSettings,
    schedule: &mut Schedule,
) {
    let action = host.apply_settings(settings.host());
    let was_allowed = std::mem::replace(&mut schedule.allowed, settings.allowed());
    schedule.city.clone_from(&settings.city);
    schedule.pause_on_saver = settings.pause_on_saver;
    if matches!(action, WeatherAction::Refresh) {
        schedule.forced = true;
    }
    if !schedule.allowed {
        schedule.next_fetch = None;
        publish(shared, WeatherState::Off);
    } else if matches!(action, WeatherAction::Start | WeatherAction::Refresh) {
        if !was_allowed {
            publish(shared, WeatherState::Loading);
        }
        schedule.next_fetch = Some(Instant::now());
    }
}

#[cfg(windows)]
/// `base_secs` plus a random share of `jitter_secs`.
fn jittered(base_secs: f64, jitter_secs: f64) -> Duration {
    let mut bytes = [0u8; 8];
    let sample = if getrandom::fill(&mut bytes).is_ok() {
        (u64::from_le_bytes(bytes) >> 11) as f64 / (1u64 << 53) as f64
    } else {
        0.5
    };
    Duration::from_secs_f64(base_secs + sample * jitter_secs)
}

/// Fetches once and publishes the outcome; a missing forecast reports unavailable (`PublishWeather(null)`).
#[cfg(windows)]
/// Returns whether a forecast was published.
fn fetch_once(host: &WeatherEngineHost, shared: &Shared, city: &str) -> bool {
    match host.refresh(false) {
        Ok(Some(forecast)) => {
            log::info(
                "WEATHER",
                &format!(
                    "forecast temp={} high={} low={} code={}",
                    forecast.temperature, forecast.high, forecast.low, forecast.weather_code
                ),
            );
            save_cache(city, &forecast, host.ip_location());
            publish(shared, WeatherState::Ready(forecast));
            true
        }
        Ok(None) => {
            publish_unavailable(shared);
            false
        }
        Err(e) => {
            log::error("WEATHER", &format!("fetch failed: {e}"));
            publish_unavailable(shared);
            false
        }
    }
}

#[cfg(windows)]
/// A failed fetch keeps a forecast already shown (the saved one) and otherwise reports unavailable.
fn publish_unavailable(shared: &Shared) {
    if let Ok(mut slot) = shared.state.lock()
        && !matches!(*slot, WeatherState::Ready(_))
    {
        *slot = WeatherState::Unavailable;
    }
}

#[cfg(windows)]
fn publish(shared: &Shared, next: WeatherState) {
    if let Ok(mut slot) = shared.state.lock() {
        *slot = next;
    }
    crate::notch::wake();
}

/// Weather needs the Windows m05 weather engine; on this platform nothing is fetched.
#[cfg(not(windows))]
pub struct WeatherFeed {
    state: WeatherState,
}

#[cfg(not(windows))]
impl WeatherFeed {
    /// `Off` when the widget may not fetch, else `Unavailable`: no weather source exists here.
    #[must_use]
    pub fn start(settings: WeatherSettings) -> Self {
        let state = if settings.allowed() {
            WeatherState::Unavailable
        } else {
            WeatherState::Off
        };
        Self { state }
    }

    /// The fixed state of this platform.
    #[must_use]
    pub fn state(&self) -> WeatherState {
        self.state.clone()
    }

    /// No fetch loop on this platform; the settings are not applied.
    pub fn set_settings(&self, _settings: WeatherSettings) {}

    /// Never retries: nothing can be fetched on this platform.
    pub fn retry_if_unavailable(&self) -> bool {
        false
    }

    /// Nothing is fetched, so there is nothing to wait for.
    pub fn wait_settled(&self, _timeout: Duration) {}
}
