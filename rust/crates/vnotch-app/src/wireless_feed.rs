//! Wireless devices read by the app itself (2.4 GHz receivers, cabled devices).
//!
//! While the Battery page is shown, a worker thread polls [`crate::wireless::poll_all`] every
//! [`REFRESH_INTERVAL`]: each vendor driver talks to its receiver over HID and reports the devices behind it. A device
//! a receiver stops reporting (asleep, out of range) keeps its last level for the driver's grace time.

#[cfg(windows)]
use std::collections::HashMap;
#[cfg(windows)]
use std::fs;
#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use std::thread::{self, Thread};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use serde::Deserialize;

#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::wireless::{self, DeviceStatus};

/// Re-poll interval while the Battery page is shown.
#[cfg(windows)]
const REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// A saved device list older than this is not shown while the first poll is still going.
#[cfg(windows)]
const CACHE_MAX_AGE: Duration = Duration::from_hours(24);

/// A connected wireless device as the drivers report it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WirelessDevice {
    /// Stable identity across polls and USB ports; empty when unknown.
    pub key: String,
    /// Display name.
    pub name: String,
    /// Level `0..=100`, or `None` when no level is known.
    pub percent: Option<u8>,
    /// Charging right now.
    pub charging: bool,
    /// Asleep: the level is the last one read.
    pub asleep: bool,
    /// Seconds the last level stays shown when the receiver stops reporting the device.
    pub grace_sec: u32,
}

/// One object of the saved list; every field is optional so a list from another build still loads.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
#[cfg(windows)]
struct Entry {
    key: String,
    name: String,
    percent: Option<i64>,
    charging: bool,
    asleep: bool,
    connected: bool,
    grace_sec: u32,
}

/// The devices of a saved list; garbage gives an empty list.
#[cfg(windows)]
fn parse_cache(json: &str) -> Vec<WirelessDevice> {
    let Ok(entries) = serde_json::from_str::<Vec<Entry>>(json) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|entry| entry.connected)
        .map(|entry| WirelessDevice {
            key: entry.key,
            name: entry.name,
            percent: entry
                .percent
                .and_then(|p| u8::try_from(p).ok())
                .filter(|p| *p <= 100),
            charging: entry.charging,
            asleep: entry.asleep,
            grace_sec: entry.grace_sec,
        })
        .collect()
}

/// Where the last device list is kept: a poll takes seconds, so the page shows this list until the first one ends.
#[cfg(windows)]
fn cache_path() -> Option<PathBuf> {
    crate::settings::local_dir().map(|dir| dir.join("wireless-cache.json"))
}

/// The list saved at `path`, empty when it is missing, unreadable or older than [`CACHE_MAX_AGE`].
#[cfg(windows)]
fn load_cache(path: &Path) -> Vec<WirelessDevice> {
    let fresh = fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age <= CACHE_MAX_AGE);
    if !fresh {
        return Vec::new();
    }
    fs::read_to_string(path).map_or_else(|_| Vec::new(), |text| parse_cache(&text))
}

/// Saves `list`, in the shape [`parse_cache`] reads back.
#[cfg(windows)]
fn save_cache(path: &Path, list: &[WirelessDevice]) {
    let entries: Vec<serde_json::Value> = list
        .iter()
        .map(|d| {
            serde_json::json!({
                "key": d.key,
                "graceSec": d.grace_sec,
                "name": d.name,
                "percent": d.percent,
                "charging": d.charging,
                "asleep": d.asleep,
                "connected": true,
            })
        })
        .collect();
    if let Ok(text) = serde_json::to_string(&entries) {
        let _ = fs::write(path, text);
    }
}

/// How long the worker still waits before polling again: what is left of [`REFRESH_INTERVAL`] since `last`, zero when
/// a poll is due. Opening the page again soon after it was closed must not poll the receivers again.
#[cfg(windows)]
fn refresh_wait(last: Option<Instant>, now: Instant) -> Duration {
    last.map_or(Duration::ZERO, |at| {
        REFRESH_INTERVAL.saturating_sub(now.saturating_duration_since(at))
    })
}

/// What a device was last seen as, for the grace time after its receiver stops reporting it.
#[cfg(windows)]
#[derive(Clone)]
struct Seen {
    status: DeviceStatus,
    last_percent: Option<u8>,
    at: Instant,
}

/// The devices of the saved list as already seen at start: a sleeping device that no fresh poll reports keeps its last
/// level for its grace time, as it does in a long-running `BatteryHub`, instead of vanishing at every restart.
#[cfg(windows)]
fn seed_seen(saved: &[WirelessDevice], now: Instant) -> HashMap<String, Seen> {
    saved
        .iter()
        .filter(|d| !d.key.is_empty() && d.grace_sec > 0)
        .map(|d| {
            let status = DeviceStatus {
                key: d.key.clone(),
                name: d.name.clone(),
                percent: d.percent,
                asleep: true,
                grace_sec: d.grace_sec,
                ..DeviceStatus::default()
            };
            (
                d.key.clone(),
                Seen {
                    status,
                    last_percent: d.percent,
                    at: now,
                },
            )
        })
        .collect()
}

/// The devices of one poll as the page shows them, with the grace semantics of `BatteryHub`'s `OnResults`.
///
/// * A reported device with no level right now shows its last level (`asleep` set when the driver says so).
/// * A device a receiver dropped from the link stays for its `grace_sec` (at least two poll intervals) with its last
///   level, marked asleep and not charging: a missed poll is "no fresh reading", not proof of anything else.
/// * Disconnected entries (receiver present, device off) are hidden.
#[cfg(windows)]
fn merge_poll(
    seen: &mut HashMap<String, Seen>,
    polled: Vec<DeviceStatus>,
    now: Instant,
) -> Vec<WirelessDevice> {
    let mut present: Vec<String> = Vec::with_capacity(polled.len());
    let mut shown = record_polled(seen, polled, now, &mut present);
    seen.retain(|key, entry| {
        if present.contains(key) {
            return true;
        }
        let grace =
            Duration::from_secs(u64::from(entry.status.grace_sec)).max(REFRESH_INTERVAL * 2);
        let in_grace = entry.status.grace_sec > 0
            && entry.status.connected
            && now.duration_since(entry.at) < grace;
        if in_grace {
            shown.push((
                key.clone(),
                WirelessDevice {
                    key: key.clone(),
                    name: entry.status.name.clone(),
                    percent: entry.last_percent,
                    charging: false,
                    asleep: true,
                    grace_sec: entry.status.grace_sec,
                },
            ));
        }
        in_grace
    });
    shown.sort_by(|a, b| a.0.cmp(&b.0));
    shown.into_iter().map(|(_, device)| device).collect()
}

/// Stores every reported device in `seen`, collects its key in `present` and returns the connected ones to show.
#[cfg(windows)]
fn record_polled(
    seen: &mut HashMap<String, Seen>,
    polled: Vec<DeviceStatus>,
    now: Instant,
    present: &mut Vec<String>,
) -> Vec<(String, WirelessDevice)> {
    let mut shown = Vec::new();
    for status in polled {
        present.push(status.key.clone());
        let last_percent = status
            .percent
            .or_else(|| seen.get(&status.key).and_then(|s| s.last_percent));
        if status.connected {
            shown.push((
                status.key.clone(),
                WirelessDevice {
                    key: status.key.clone(),
                    name: status.name.clone(),
                    percent: last_percent,
                    charging: status.charging && !status.asleep,
                    asleep: status.asleep,
                    grace_sec: status.grace_sec,
                },
            ));
        }
        seen.insert(
            status.key.clone(),
            Seen {
                status,
                last_percent,
                at: now,
            },
        );
    }
    shown
}

/// State shared between the page-facing [`WirelessFeed`] and its worker thread.
#[cfg(windows)]
struct Shared {
    devices: Mutex<Vec<WirelessDevice>>,
    wanted: Mutex<bool>,
    ready: AtomicBool,
    /// A poll is going or about to start: the page says it is searching even after an earlier empty answer.
    reading: AtomicBool,
    /// When the last poll that found devices ended; an empty one leaves it unset so the next open polls again.
    last_read: Mutex<Option<Instant>>,
}

/// Wireless devices read by the app, refreshed on a worker thread while the Battery page is shown.
#[cfg(windows)]
pub struct WirelessFeed {
    shared: Arc<Shared>,
    worker: Thread,
}

#[cfg(windows)]
impl WirelessFeed {
    /// Starts the worker. It polls once right away, so the first page open already has devices, then only while
    /// `wanted`. It starts from the list of the last run.
    #[must_use]
    pub fn start(wanted: bool) -> Self {
        let cache = cache_path();
        let saved = cache.as_deref().map_or_else(Vec::new, load_cache);
        let shared = Arc::new(Shared {
            devices: Mutex::new(saved),
            wanted: Mutex::new(wanted),
            ready: AtomicBool::new(false),
            reading: AtomicBool::new(true),
            last_read: Mutex::new(None),
        });
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("vnotch-wireless".to_owned())
            .spawn(move || run_feed(&worker_shared, cache.as_deref()))
            .map_or_else(|_| thread::current(), |handle| handle.thread().clone());
        Self { shared, worker }
    }

    /// Starts or pauses the poll loop when the Battery page is shown or hidden.
    pub fn set_wanted(&self, wanted: bool) {
        let changed = self
            .shared
            .wanted
            .lock()
            .is_ok_and(|mut current| std::mem::replace(&mut *current, wanted) != wanted);
        if changed {
            // Say a poll is coming before the worker wakes, so the page never shows "no devices" in the gap.
            let due = self
                .shared
                .last_read
                .lock()
                .is_ok_and(|last| refresh_wait(*last, Instant::now()).is_zero());
            if wanted && due {
                self.shared.reading.store(true, Ordering::Release);
            }
            self.worker.unpark();
        }
    }

    /// Whether a poll is going or about to start. Read it before [`Self::devices`]: the worker publishes the list and
    /// only then clears it.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.shared.reading.load(Ordering::Acquire)
    }

    /// The newest device list; empty until the first poll.
    #[must_use]
    pub fn devices(&self) -> Vec<WirelessDevice> {
        self.shared
            .devices
            .lock()
            .map_or_else(|_| Vec::new(), |d| d.clone())
    }

    /// Whether the first poll has finished (with devices or none), so an empty list means none.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.shared.ready.load(Ordering::Acquire)
    }
}

#[cfg(windows)]
fn run_feed(shared: &Shared, cache: Option<&Path>) {
    let mut seen = seed_seen(
        &shared
            .devices
            .lock()
            .map_or_else(|_| Vec::new(), |d| d.clone()),
        Instant::now(),
    );
    let mut first = true;
    loop {
        if !first && !shared.wanted.lock().is_ok_and(|w| *w) {
            shared.reading.store(false, Ordering::Release);
            thread::park();
            continue;
        }
        first = false;
        let before = shared.last_read.lock().map_or(None, |last| *last);
        let wait = refresh_wait(before, Instant::now());
        if !wait.is_zero() {
            shared.reading.store(false, Ordering::Release);
            thread::park_timeout(wait);
            continue;
        }
        shared.reading.store(true, Ordering::Release);
        poll_once(shared, &mut seen, cache, before.is_none());
        thread::park_timeout(REFRESH_INTERVAL);
    }
}

/// One poll: merges it into `seen`, publishes and saves the list, and marks the feed ready and idle.
#[cfg(windows)]
fn poll_once(
    shared: &Shared,
    seen: &mut HashMap<String, Seen>,
    cache: Option<&Path>,
    first_read: bool,
) {
    let baseline = shared
        .devices
        .lock()
        .map_or_else(|_| Vec::new(), |d| d.clone());
    let polled = wireless::poll_all(|batch| publish_partial(shared, seen, batch));
    let list = merge_poll(seen, polled, Instant::now());
    // An empty poll may be a transient miss (a receiver busy with another app): the next page open polls again
    // instead of waiting out the interval.
    if let Ok(mut last) = shared.last_read.lock() {
        *last = (!list.is_empty()).then(Instant::now);
    }
    let changed = list != baseline;
    publish_if_changed(&shared.devices, list.clone());
    // The first poll also renews the file's age, so a list that never changes does not expire.
    if let Some(path) = cache.filter(|_| changed || first_read) {
        save_cache(path, &list);
    }
    shared.ready.store(true, Ordering::Release);
    shared.reading.store(false, Ordering::Release);
}

/// Shows a finished driver's devices right away: they replace or join the published list by key and nothing else
/// changes, so devices still being polled keep their current row. `seen` is not touched: the final merge owns it.
#[cfg(windows)]
fn publish_partial(shared: &Shared, seen: &HashMap<String, Seen>, batch: &[DeviceStatus]) {
    if batch.is_empty() {
        return;
    }
    let mut scratch = seen.clone();
    let shown = record_polled(
        &mut scratch,
        batch.to_vec(),
        Instant::now(),
        &mut Vec::new(),
    );
    let Ok(mut current) = shared.devices.lock() else {
        return;
    };
    let mut list = current.clone();
    for (key, device) in shown {
        match list.iter_mut().find(|d| d.key == key) {
            Some(slot) => *slot = device,
            None => list.push(device),
        }
    }
    list.sort_by(|a, b| a.key.cmp(&b.key));
    if *current != list {
        *current = list;
    }
}

#[cfg(windows)]
fn publish_if_changed(devices: &Mutex<Vec<WirelessDevice>>, list: Vec<WirelessDevice>) -> bool {
    let Ok(mut current) = devices.lock() else {
        return false;
    };
    if *current == list {
        return false;
    }
    log::info("WIRELESS", &format!("devices={}", list.len()));
    *current = list;
    true
}

#[cfg(all(test, windows))]
mod tests {
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use super::{
        REFRESH_INTERVAL, WirelessDevice, load_cache, merge_poll, refresh_wait, save_cache,
        seed_seen,
    };
    use super::{Shared, publish_partial};
    use crate::wireless::DeviceStatus;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    fn status(key: &str, percent: Option<u8>, grace_sec: u32) -> DeviceStatus {
        DeviceStatus {
            key: key.to_owned(),
            name: key.to_owned(),
            percent,
            grace_sec,
            ..DeviceStatus::default()
        }
    }

    #[test]
    fn the_saved_list_reads_back_and_a_missing_file_gives_none() {
        let path = std::env::temp_dir().join(format!("vn-wlcache-{}.json", std::process::id()));
        let list = vec![
            WirelessDevice {
                key: "logi:1".to_owned(),
                name: "Mouse".to_owned(),
                percent: Some(42),
                charging: true,
                asleep: false,
                grace_sec: 1800,
            },
            WirelessDevice {
                key: String::new(),
                name: "Pad".to_owned(),
                percent: None,
                charging: false,
                asleep: true,
                grace_sec: 0,
            },
        ];
        save_cache(&path, &list);
        assert_eq!(load_cache(&path), list);
        let _ = std::fs::remove_file(&path);
        assert_eq!(load_cache(&path), Vec::new());
    }

    #[test]
    fn a_poll_is_due_at_once_when_none_ran_and_only_after_the_interval_otherwise() {
        let now = Instant::now();
        assert_eq!(refresh_wait(None, now), Duration::ZERO);
        assert_eq!(refresh_wait(Some(now), now), REFRESH_INTERVAL);
        let later = now + Duration::from_secs(10);
        assert_eq!(refresh_wait(Some(now), later), Duration::from_secs(20));
        assert_eq!(
            refresh_wait(Some(now), now + REFRESH_INTERVAL),
            Duration::ZERO
        );
    }

    #[test]
    fn disconnected_entries_are_hidden_and_a_missing_level_keeps_the_last_one() {
        let mut seen = HashMap::new();
        let now = Instant::now();
        let off = DeviceStatus {
            connected: false,
            ..status("off", Some(10), 0)
        };
        let shown = merge_poll(&mut seen, vec![status("kb", Some(80), 1800), off], now);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].percent, Some(80));
        // The next poll reports the keyboard asleep with no level: the last level stays, shown asleep.
        let asleep = DeviceStatus {
            asleep: true,
            charging: true,
            ..status("kb", None, 1800)
        };
        let shown = merge_poll(&mut seen, vec![asleep], now + Duration::from_secs(30));
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].percent, Some(80));
        assert!(shown[0].asleep && !shown[0].charging);
    }

    #[test]
    fn a_saved_sleeping_device_survives_a_restart_for_its_grace_time() {
        let now = Instant::now();
        let saved = vec![WirelessDevice {
            key: "logi:1".to_owned(),
            name: "Mouse".to_owned(),
            percent: Some(95),
            charging: false,
            asleep: false,
            grace_sec: 1800,
        }];
        let mut seen = seed_seen(&saved, now);
        // The first poll after the restart does not hear the sleeping mouse: it stays, as the last known level.
        let shown = merge_poll(&mut seen, Vec::new(), now + Duration::from_secs(2));
        assert_eq!(shown.len(), 1);
        assert_eq!((shown[0].percent, shown[0].asleep), (Some(95), true));
        // When it wakes up the fresh reading replaces the seeded one.
        let fresh = merge_poll(
            &mut seen,
            vec![status("logi:1", Some(90), 1800)],
            now + Duration::from_secs(40),
        );
        assert_eq!((fresh.len(), fresh[0].percent), (1, Some(90)));
        // A saved device without a key or grace time is not kept.
        assert!(
            seed_seen(
                &[WirelessDevice {
                    key: String::new(),
                    grace_sec: 0,
                    ..saved[0].clone()
                }],
                now
            )
            .is_empty()
        );
    }

    #[test]
    fn a_device_the_receiver_dropped_stays_for_its_grace_time_then_goes() {
        let mut seen = HashMap::new();
        let now = Instant::now();
        let _ = merge_poll(&mut seen, vec![status("mouse", Some(95), 1800)], now);
        // Missing from the next poll: still shown, as the last known level.
        let kept = merge_poll(&mut seen, Vec::new(), now + Duration::from_secs(30));
        assert_eq!(kept.len(), 1);
        assert_eq!((kept[0].percent, kept[0].asleep), (Some(95), true));
        // Past the grace time it is dropped for good.
        let gone = merge_poll(&mut seen, Vec::new(), now + Duration::from_secs(1801));
        assert_eq!(gone, Vec::new());
        // A device without grace time disappears at once, but never before two poll intervals.
        let mut seen = HashMap::new();
        let _ = merge_poll(&mut seen, vec![status("pad", Some(50), 0)], now);
        let after = merge_poll(&mut seen, Vec::new(), now + Duration::from_secs(30));
        assert_eq!(after, Vec::new());
    }

    #[test]
    fn a_quick_driver_batch_shows_before_a_slow_one_and_leaves_other_rows_alone() {
        let keyboard = WirelessDevice {
            key: "aula:1".to_owned(),
            name: "Keyboard".to_owned(),
            percent: Some(99),
            charging: false,
            asleep: false,
            grace_sec: 1800,
        };
        let shared = Shared {
            devices: Mutex::new(vec![keyboard.clone()]),
            wanted: Mutex::new(true),
            ready: AtomicBool::new(false),
            reading: AtomicBool::new(true),
            last_read: Mutex::new(None),
        };
        let seen = seed_seen(std::slice::from_ref(&keyboard), Instant::now());
        publish_partial(&shared, &seen, &[status("logi:1", Some(95), 1800)]);
        let shown = shared.devices.lock().unwrap().clone();
        assert_eq!(shown.len(), 2);
        assert_eq!(
            shown[0], keyboard,
            "the keyboard row is not turned asleep while it is still polled"
        );
        assert_eq!(shown[1].percent, Some(95));
        assert!(
            !seen.contains_key("logi:1"),
            "a partial leaves `seen` to the final merge"
        );
    }
}

/// Wireless devices read by the app, which only runs on Windows: the list stays empty here.
#[cfg(not(windows))]
pub struct WirelessFeed;

#[cfg(not(windows))]
impl WirelessFeed {
    /// Nothing to poll on this platform, so `_wanted` has no effect.
    #[must_use]
    pub fn start(_wanted: bool) -> Self {
        Self
    }

    /// No poll loop to start or pause here.
    pub fn set_wanted(&self, _wanted: bool) {}

    /// Always empty: nothing is polled on this platform.
    #[must_use]
    pub fn devices(&self) -> Vec<WirelessDevice> {
        Vec::new()
    }

    /// Never polling: there is nothing to run here.
    #[must_use]
    pub fn busy(&self) -> bool {
        false
    }

    /// Always ready: there is nothing to wait for here.
    #[must_use]
    pub fn ready(&self) -> bool {
        true
    }
}
