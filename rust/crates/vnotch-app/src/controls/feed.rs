//! The worker thread behind the Controls page. It runs every blocking call (WinRT radios, `netsh`, DDC/CI, the registry,
//! PDH, power actions) and publishes a [`Snapshot`] the page reads without waiting.
//!
//! While the page is on screen the worker refreshes the radios, theme, displays and VPN every few seconds, samples the
//! metrics every second, and refreshes the open list. Commands run in the order they were sent. A brightness command
//! for a monitor replaces the one still queued for it, so a fast slider drag writes once per pending value.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows::Devices::Radios::RadioKind;
#[cfg(not(windows))]
use super::radio::RadioKind;

use super::{
    bluetooth, brightness, keep_awake, netsh, pin, power, radio, stats, theme, vpn, wlan,
};

/// How often the worker wakes while the page is on screen, for the metrics.
const POLL: Duration = Duration::from_secs(1);
/// How often the radios, theme, displays, SSID and VPN are re-read while the page is on screen.
const STATE_EVERY: Duration = Duration::from_secs(4);
/// How often the open list is re-read.
const LIST_EVERY: Duration = Duration::from_secs(15);
/// How long the worker sleeps while the page is off screen; a command wakes it at once.
const IDLE: Duration = Duration::from_secs(3600);

/// Which list the page has open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    /// The visible Wi-Fi networks.
    Wifi,
    /// The paired Bluetooth devices.
    Bluetooth,
}

/// A Wi-Fi password. Debug prints `***`; drop wipes it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps a password, taking ownership of the copy to wipe.
    #[must_use]
    pub fn new(password: String) -> Self {
        Self(password)
    }

    /// The password for a WLAN call that does not keep it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        super::wipe_string(&mut self.0);
    }
}

/// A request from the page, run by the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Switch the Wi-Fi radio.
    WifiRadio(bool),
    /// Switch the Bluetooth radio.
    BluetoothRadio(bool),
    /// Switch the app and system theme to dark (`true`) or light.
    DarkTheme(bool),
    /// Turn keep awake on or off.
    KeepAwake(bool),
    /// Toggle always on top for the window with this raw `HWND`.
    TogglePin(isize),
    /// Join the network named `ssid`.
    ConnectWifi(String),
    /// Join `ssid` with `password` using a temporary profile.
    ConnectNew(String, Secret),
    /// Leave the current Wi-Fi network.
    DisconnectWifi,
    /// Set the monitor `key` to `percent` of its brightness range.
    Brightness {
        /// The monitor key from [`brightness::Display::key`].
        key: String,
        /// The target brightness in percent.
        percent: u8,
    },
    /// Lock the workstation.
    Lock,
    /// Suspend to sleep.
    Sleep,
    /// Restart the system.
    Restart,
    /// Shut the system down.
    Shutdown,
}

/// The state the page draws. Each list and reading is empty or `None` until the worker has read it.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// Whether the Wi-Fi radio is on, or `None` when it cannot be read.
    pub wifi_on: Option<bool>,
    /// Whether the machine has no Wi-Fi adapter at all (Windows lists no Wi-Fi radio).
    pub wifi_missing: bool,
    /// Whether the machine has a battery.
    pub battery_presence: crate::power::Presence,
    /// The network the adapter is joined to.
    pub ssid: Option<String>,
    /// The visible networks, when the Wi-Fi list is open.
    pub networks: Vec<wlan::Network>,
    /// Whether the Bluetooth radio is on, or `None` when it cannot be read.
    pub bluetooth_on: Option<bool>,
    /// Whether the machine has no Bluetooth adapter at all (Windows lists no Bluetooth radio).
    pub bluetooth_missing: bool,
    /// The paired Bluetooth devices, when their list is open.
    pub devices: Vec<bluetooth::Device>,
    /// Whether the theme is dark, or `None` when it cannot be read.
    pub dark: Option<bool>,
    /// The external monitors that answer DDC/CI.
    pub displays: Vec<brightness::Display>,
    /// The name of the active VPN or remote-access connection.
    pub vpn: Option<String>,
    /// Whether keep awake is on.
    pub keep_awake: bool,
    /// Title of the window pinned always on top, `None` when none is pinned.
    pub pinned_title: Option<String>,
    /// The latest CPU, memory, GPU and network readings.
    pub metrics: stats::Metrics,
    /// The i18n key of the last action that failed; cleared when that action next succeeds.
    pub error: Option<&'static str>,
}

/// State shared between the page and the worker.
struct Shared {
    inbox: Mutex<Inbox>,
    wake: Condvar,
    snapshot: Mutex<Arc<Snapshot>>,
    version: AtomicU64,
}

/// What the page asked for and what it is showing.
#[derive(Default)]
struct Inbox {
    active: bool,
    list: Option<List>,
    commands: VecDeque<Command>,
}

/// The page's handle on the worker. Cheap to clone; every clone reads the same snapshot.
#[derive(Clone)]
pub struct Feed {
    shared: Arc<Shared>,
}

impl Feed {
    /// Starts the worker thread. It idles until the page reports itself on screen.
    #[must_use]
    pub fn start() -> Self {
        let shared = Arc::new(Shared {
            inbox: Mutex::new(Inbox::default()),
            wake: Condvar::new(),
            snapshot: Mutex::new(Arc::new(Snapshot::default())),
            version: AtomicU64::new(0),
        });
        let worker = Arc::clone(&shared);
        let spawned = std::thread::Builder::new()
            .name("controls-feed".to_owned())
            .spawn(move || run(&worker));
        if let Err(e) = spawned {
            crate::log::error("CONTROLS", &format!("worker thread: {e}"));
        }
        Self { shared }
    }

    /// Tells the worker whether the page is on screen and which list it shows.
    pub fn set_active(&self, active: bool, list: Option<List>) {
        let mut inbox = lock(&self.shared.inbox);
        if inbox.active == active && inbox.list == list {
            return;
        }
        inbox.active = active;
        inbox.list = list;
        drop(inbox);
        self.shared.wake.notify_all();
    }

    /// Queues `command`. A brightness command replaces the queued one for the same monitor.
    pub fn send(&self, command: Command) {
        let mut inbox = lock(&self.shared.inbox);
        let queued = inbox
            .commands
            .iter_mut()
            .find(|queued| same_slot(queued, &command));
        match queued {
            Some(slot) => *slot = command,
            None => inbox.commands.push_back(command),
        }
        drop(inbox);
        self.shared.wake.notify_all();
    }

    /// The last published snapshot.
    #[must_use]
    pub fn snapshot(&self) -> Arc<Snapshot> {
        Arc::clone(&lock(&self.shared.snapshot))
    }

    /// Increases each time the worker publishes, so the page can tell that the snapshot changed.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Acquire)
    }
}

/// Whether `queued` and `incoming` are commands for the same slot, so the newer one replaces the older.
fn same_slot(queued: &Command, incoming: &Command) -> bool {
    match (queued, incoming) {
        (Command::Brightness { key: a, .. }, Command::Brightness { key: b, .. }) => a == b,
        _ => false,
    }
}

/// Locks `mutex`, recovering the data from a poisoned lock: the state is plain values, so a panic cannot leave it
/// half-written in a way that matters.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits for work and takes the queued commands with the page's current flags.
fn wait_for_work(shared: &Shared) -> (VecDeque<Command>, bool, Option<List>) {
    let mut inbox = lock(&shared.inbox);
    if inbox.commands.is_empty() {
        let timeout = if inbox.active { POLL } else { IDLE };
        inbox = match shared.wake.wait_timeout(inbox, timeout) {
            Ok((guard, _)) => guard,
            Err(poisoned) => poisoned.into_inner().0,
        };
    }
    let commands = std::mem::take(&mut inbox.commands);
    (commands, inbox.active, inbox.list)
}

impl Shared {
    /// Publishes `snapshot` to the page.
    fn publish(&self, snapshot: &Snapshot) {
        *lock(&self.snapshot) = Arc::new(snapshot.clone());
        self.version.fetch_add(1, Ordering::Release);
    }
}

/// The worker loop: run queued commands, refresh what the page shows, publish.
fn run(shared: &Shared) {
    radio::init_thread();
    let mut worker = Worker::default();
    loop {
        let (commands, active, list) = wait_for_work(shared);
        for command in commands {
            worker.execute(command);
        }
        worker.refresh(active, list);
        shared.publish(&worker.snap);
    }
}

/// The worker's own bookkeeping: the snapshot being built and when each part was last read.
#[derive(Default)]
struct Worker {
    snap: Snapshot,
    sampler: Option<stats::Sampler>,
    state_at: Option<Instant>,
    list_at: Option<Instant>,
    list_shown: Option<List>,
    /// The radio readings last logged, so a change is logged once.
    radios_seen: Option<(radio::Reading, radio::Reading)>,
    /// The window this worker pinned, if any.
    pinned: Option<pin::Pinned>,
}

/// Whether a read last done at `at` is due again after `every`.
fn due(at: Option<Instant>, every: Duration) -> bool {
    at.is_none_or(|t| t.elapsed() >= every)
}

impl Worker {
    /// Runs one command. A failure sets the page's error key; a success clears it when it was the same key. Forces a
    /// state re-read so the page shows the result at once.
    fn execute(&mut self, command: Command) {
        match command {
            Command::WifiRadio(on) => {
                self.report("controls.error.wifi", radio::set_radio(RadioKind::WiFi, on));
            }
            Command::BluetoothRadio(on) => self.report(
                "controls.error.bluetooth",
                radio::set_radio(RadioKind::Bluetooth, on),
            ),
            Command::DarkTheme(dark) => {
                self.report("controls.error.theme", theme::write_dark(dark));
            }
            Command::KeepAwake(on) => {
                let result = keep_awake::set(on);
                if result.is_ok() {
                    self.snap.keep_awake = on;
                }
                self.report("controls.error.keepAwake", result);
            }
            Command::TogglePin(target) => match pin::toggle(&self.pinned, target) {
                Ok(next) => {
                    self.snap.pinned_title = next.as_ref().map(|pinned| pinned.title.clone());
                    self.pinned = next;
                    if self.snap.error == Some("controls.error.pin") {
                        self.snap.error = None;
                    }
                }
                Err(message) => self.report("controls.error.pin", Err(message)),
            },
            Command::ConnectWifi(ssid) => self.report("controls.error.wifi", netsh::connect(&ssid)),
            Command::ConnectNew(ssid, secret) => {
                let auth = self
                    .snap
                    .networks
                    .iter()
                    .find(|network| network.name == ssid)
                    .map_or(wlan::Auth::Unsupported, |network| network.auth);
                match wlan::connect_new(&ssid, secret.expose(), auth) {
                    Err(message) if message == "controls.error.wifiEnterprise" => {
                        self.report("controls.error.wifiEnterprise", Err(message));
                    }
                    result => self.report("controls.error.wifi", result),
                }
            }
            Command::DisconnectWifi => self.report("controls.error.wifi", netsh::disconnect()),
            Command::Brightness { key, percent } => self.brightness(&key, percent),
            Command::Lock => self.report("controls.error.power", power::lock()),
            Command::Sleep => self.report("controls.error.power", power::sleep()),
            Command::Restart => self.report("controls.error.power", power::restart()),
            Command::Shutdown => self.report("controls.error.power", power::shutdown()),
        }
        self.state_at = None;
    }

    /// Writes one brightness value and shows it at once; a failure sets the page's error key.
    fn brightness(&mut self, key: &str, percent: u8) {
        let result = brightness::set(key, percent);
        if result.is_ok() {
            for display in self.snap.displays.iter_mut().filter(|d| d.key == key) {
                display.percent = Some(percent);
            }
        }
        self.report("controls.error.brightness", result);
    }

    /// Records `result` against the error `key`. Returns whether it succeeded.
    fn report(&mut self, key: &'static str, result: Result<(), String>) {
        match result {
            Ok(()) => {
                if self.snap.error == Some(key) {
                    self.snap.error = None;
                }
            }
            Err(message) => {
                crate::log::error("CONTROLS", &message);
                self.snap.error = Some(key);
            }
        }
    }

    /// Re-reads what the page shows, when it is on screen and each part is due.
    fn refresh(&mut self, active: bool, list: Option<List>) {
        if !active {
            self.sampler = None;
            return;
        }
        let sampler = self.sampler.get_or_insert_with(stats::Sampler::start);
        self.snap.metrics = sampler.sample();
        if due(self.state_at, STATE_EVERY) {
            self.refresh_state();
            self.state_at = Some(Instant::now());
        }
        self.refresh_list(list);
    }

    /// Re-reads the radios, theme, displays, joined network and VPN.
    fn refresh_state(&mut self) {
        let wifi = radio::radio_reading(RadioKind::WiFi);
        self.snap.wifi_on = wifi.on();
        self.snap.wifi_missing = wifi == radio::Reading::Missing;
        self.snap.ssid = if self.snap.wifi_on == Some(true) {
            netsh::connected_ssid()
        } else {
            None
        };
        let bluetooth = radio::radio_reading(RadioKind::Bluetooth);
        self.snap.bluetooth_on = bluetooth.on();
        self.snap.bluetooth_missing = bluetooth == radio::Reading::Missing;
        if Some((wifi, bluetooth)) != self.radios_seen {
            self.radios_seen = Some((wifi, bluetooth));
            crate::log::info(
                "CONTROLS",
                &format!("radios wifi={wifi:?} bluetooth={bluetooth:?}"),
            );
        }
        if self.pinned.as_ref().is_some_and(|pinned| !pinned.still_exists()) {
            self.pinned = None;
            self.snap.pinned_title = None;
        }
        self.snap.battery_presence = crate::power::battery_presence();
        self.snap.dark = theme::read_dark();
        self.snap.displays = brightness::list();
        self.snap.vpn = vpn::active_connection();
    }

    /// Re-reads the open list, when it changed or is due.
    fn refresh_list(&mut self, list: Option<List>) {
        if list != self.list_shown {
            self.list_shown = list;
            self.list_at = None;
        }
        let Some(list) = list else {
            return;
        };
        if !due(self.list_at, LIST_EVERY) {
            return;
        }
        match list {
            List::Wifi => self.snap.networks = wlan::networks(),
            List::Bluetooth => self.snap.devices = bluetooth::paired_devices(),
        }
        self.list_at = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, same_slot};

    #[test]
    fn brightness_for_the_same_monitor_shares_a_slot() {
        let first = Command::Brightness {
            key: "0".to_owned(),
            percent: 10,
        };
        let second = Command::Brightness {
            key: "0".to_owned(),
            percent: 80,
        };
        let other = Command::Brightness {
            key: "1".to_owned(),
            percent: 80,
        };
        assert!(same_slot(&first, &second));
        assert!(!same_slot(&first, &other));
        assert!(!same_slot(&Command::Lock, &Command::Lock));
    }
}
