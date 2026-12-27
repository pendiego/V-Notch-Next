//! Bluetooth for the notch: battery levels of paired devices, and connect / disconnect banners.
//!
//! * [`BluetoothFeed`]: devices that report a battery level, for the status row's battery source.
//! * [`BluetoothNotifier`]: the C# `BluetoothMonitorService` + `BluetoothNotificationController` pair.
//!   A WinRT watcher reports association endpoints that connect or disconnect after its initial
//!   enumeration. Every notch tick the compact pill drains them with
//!   [`BluetoothNotifier::take_changes`] and offers each to [`BluetoothNotifier::try_show`] with the
//!   notch state; the shared banner state machine (`PowerBtMonitorHost::notification_command`) decides
//!   whether a banner may show now and auto-dismisses it after 3 s. [`BluetoothNotifier::poll`] then
//!   yields [`BluetoothBannerEvent::Show`] / [`BluetoothBannerEvent::Dismiss`], and the pill calls
//!   [`BluetoothNotifier::mark_dismissed`] once its exit animation ends. [`icon_path`] gives the
//!   banner's device icon.

#[cfg(windows)]
use std::collections::{HashMap, VecDeque};
#[cfg(windows)]
use std::sync::mpsc::{self, Receiver, Sender};
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use std::thread::{self, Thread};
#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
use serde::{Deserialize, Serialize};
use vnotch_core::power::battery::{BluetoothBatteryDevice, BluetoothDeviceType};
#[cfg(windows)]
use vnotch_core::power::battery::{
    BT_NOTIFY_FLAG_ANIMATING, BT_NOTIFY_FLAG_CONNECTED, BT_NOTIFY_FLAG_EXPANDED,
    BT_NOTIFY_FLAG_MUSIC_EXPANDED, BT_NOTIFY_FLAG_NOTCH_VISIBLE,
    DEFAULT_BT_NOTIFY_DISMISS_MS, compute_bt_restart_delay_ms,
    detect_bluetooth_device_type, extract_bluetooth_name_start_utf8,
};
#[cfg(windows)]
use vnotch_rust::sys::m05::M05Event;
#[cfg(windows)]
use vnotch_rust::sys::m05::power::{BtNotifyCommandInput, PowerBtMonitorHost};
#[cfg(windows)]
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
    DeviceWatcherStatus,
};
#[cfg(windows)]
use windows::Foundation::{IPropertyValue, TypedEventHandler};
#[cfg(windows)]
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
#[cfg(windows)]
use windows::core::{HSTRING, IInspectable, Interface, Ref};

#[cfg(windows)]
use crate::log;

/// Device list refresh; the host caches `PnP` results for 10 s, so this matches it.
#[cfg(windows)]
const REFRESH_INTERVAL: Duration = Duration::from_secs(10);
/// Connected Bluetooth association endpoints (`BluetoothMonitorService.Start`).
#[cfg(windows)]
const WATCHER_AQS: &str = "System.Devices.Aep.ProtocolId:=\"{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}\" AND System.Devices.Aep.IsConnected:=System.StructuredQueryType.Boolean#True";
#[cfg(windows)]
const PROP_NAME: &str = "System.ItemNameDisplay";
#[cfg(windows)]
const PROP_CONNECTED: &str = "System.Devices.Aep.IsConnected";
#[cfg(windows)]
const REQUESTED_PROPERTIES: [&str; 4] = [
    PROP_NAME,
    "System.Devices.Aep.DeviceAddress",
    PROP_CONNECTED,
    "System.Devices.Aep.Category",
];
/// `MaxConsecutiveRestarts`.
#[cfg(windows)]
const MAX_RESTARTS: i32 = 5;
/// Changes kept while nobody polls; older ones are dropped.
#[cfg(windows)]
const PENDING_CAP: usize = 32;
/// Host events drained per poll.
#[cfg(windows)]
const EVENT_BATCH: usize = 64;
/// Banner-state operations of `PowerBtMonitorHost::notification_command`.
#[cfg(windows)]
const OP_TRY_SHOW: u32 = 0;
#[cfg(windows)]
const OP_MARK_DISMISSED: u32 = 1;

/// Bluetooth battery devices, refreshed on a worker thread while a Bluetooth battery source is selected.
#[cfg(windows)]
pub struct BluetoothFeed {
    devices: Arc<Mutex<Vec<BluetoothBatteryDevice>>>,
    wanted: Arc<Mutex<bool>>,
    ready: Arc<AtomicBool>,
    worker: Thread,
}

#[cfg(windows)]
impl BluetoothFeed {
    /// Starts the worker; it queries `PnP` only while `wanted` (a Bluetooth battery source is selected).
    #[must_use]
    pub fn start(wanted: bool) -> Self {
        Self::spawn(wanted, false)
    }

    /// Like [`Self::start`], but the worker also reads once right away, so the first page open already has devices.
    /// Only the feed a page owns should prewarm.
    #[must_use]
    pub fn start_prewarmed(wanted: bool) -> Self {
        Self::spawn(wanted, true)
    }

    #[allow(
        clippy::fn_params_excessive_bools,
        reason = "private; the two public constructors name the second flag"
    )]
    fn spawn(wanted: bool, prewarm: bool) -> Self {
        let devices = Arc::new(Mutex::new(Vec::new()));
        let wanted = Arc::new(Mutex::new(wanted));
        let ready = Arc::new(AtomicBool::new(false));
        let (worker_devices, worker_wanted, worker_ready) =
            (Arc::clone(&devices), Arc::clone(&wanted), Arc::clone(&ready));
        let worker =
            thread::spawn(move || run_battery(&worker_devices, &worker_wanted, &worker_ready, prewarm))
            .thread()
            .clone();
        Self {
            devices,
            wanted,
            ready,
            worker,
        }
    }

    /// Starts or pauses the refresh loop when the battery source setting changes.
    pub fn set_wanted(&self, wanted: bool) {
        let changed = self
            .wanted
            .lock()
            .is_ok_and(|mut current| std::mem::replace(&mut *current, wanted) != wanted);
        if changed {
            self.worker.unpark();
        }
    }

    /// The newest device list; empty until the first refresh.
    #[must_use]
    pub fn devices(&self) -> Vec<BluetoothBatteryDevice> {
        self.devices
            .lock()
            .map_or_else(|_| Vec::new(), |d| d.clone())
    }

    /// Whether the first refresh has finished (with devices, none, or an error), so an empty list means none.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
}

#[cfg(windows)]
fn run_battery(
    devices: &Mutex<Vec<BluetoothBatteryDevice>>,
    wanted: &Mutex<bool>,
    ready: &AtomicBool,
    prewarm: bool,
) {
    let host = PowerBtMonitorHost::for_session(0);
    let mut first = prewarm;
    loop {
        if !first && !wanted.lock().is_ok_and(|w| *w) {
            thread::park();
            continue;
        }
        first = false;
        match host.refresh_devices_blocking(false) {
            Ok(list) => publish_if_changed(devices, list),
            Err(e) => log::error("BLUETOOTH", &format!("device refresh failed: {e}")),
        }
        ready.store(true, Ordering::Release);
        thread::park_timeout(REFRESH_INTERVAL);
    }
}

#[cfg(windows)]
fn publish_if_changed(
    devices: &Mutex<Vec<BluetoothBatteryDevice>>,
    list: Vec<BluetoothBatteryDevice>,
) {
    let Ok(mut current) = devices.lock() else {
        return;
    };
    if *current == list {
        return;
    }
    let with_battery = list.iter().filter(|d| d.has_reading()).count();
    log::info(
        "BLUETOOTH",
        &format!("devices={} with_battery={with_battery}", list.len()),
    );
    *current = list;
    drop(current);
    crate::notch::wake();
}

/// A Bluetooth device as the watcher reports it (C# `BluetoothDeviceInfo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluetoothDeviceInfo {
    /// Association endpoint ID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Category guessed from the name; picks the banner icon.
    pub device_type: BluetoothDeviceType,
}

/// What the compact pill does with the Bluetooth banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BluetoothBannerEvent {
    /// Show the connected (`connected`) or disconnected banner for `device`.
    Show {
        /// The device.
        device: BluetoothDeviceInfo,
        /// Connected rather than disconnected.
        connected: bool,
        /// Banner generation; a later `Dismiss` carries the same one.
        generation: u64,
    },
    /// Animate the banner out (auto-dismiss after 3 s).
    Dismiss {
        /// Generation being dismissed.
        generation: u64,
    },
}

/// The notch state the banner state machine checks before showing (`TryShow`'s arguments).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the four C# TryShow flags"
)]
pub struct NotchFlags {
    /// The notch is on screen (not hidden for full screen).
    pub visible: bool,
    /// An expand / collapse animation runs.
    pub animating: bool,
    /// The notch is expanded.
    pub expanded: bool,
    /// The music card is expanded.
    pub music_expanded: bool,
}

/// `BtNotifyPayload`, serialized by `System.Text.Json` with its `PascalCase` property names.
#[cfg(windows)]
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BtNotifyPayload {
    id: String,
    name: String,
    device_type: i32,
    connected: bool,
}

/// The JSON payload handed to the banner state machine for `device` (`TryShow`'s `device_json`).
#[cfg(windows)]
#[must_use]
pub fn device_json(device: &BluetoothDeviceInfo, connected: bool) -> String {
    let payload = BtNotifyPayload {
        id: device.id.clone(),
        name: device.name.clone(),
        device_type: device.device_type as i32,
        connected,
    };
    serde_json::to_string(&payload).unwrap_or_default()
}

/// Parses a `btNotificationShow` `device_json` back into the device and its connected flag.
#[cfg(windows)]
#[must_use]
pub fn parse_device_json(json: &str) -> Option<(BluetoothDeviceInfo, bool)> {
    let payload: BtNotifyPayload = serde_json::from_str(json).ok()?;
    let device = BluetoothDeviceInfo {
        id: payload.id,
        name: payload.name,
        device_type: device_type_from(payload.device_type),
    };
    Some((device, payload.connected))
}

#[cfg(windows)]
const fn device_type_from(raw: i32) -> BluetoothDeviceType {
    match raw {
        1 => BluetoothDeviceType::Headphones,
        2 => BluetoothDeviceType::Speaker,
        3 => BluetoothDeviceType::Keyboard,
        4 => BluetoothDeviceType::Mouse,
        5 => BluetoothDeviceType::GameController,
        6 => BluetoothDeviceType::Phone,
        _ => BluetoothDeviceType::Unknown,
    }
}

/// The banner icon for `device_type` in a 24 x 24 canvas (`BluetoothNotificationController.GetIconGeometry`).
#[must_use]
pub const fn icon_path(device_type: BluetoothDeviceType) -> &'static str {
    match device_type {
        BluetoothDeviceType::Headphones => {
            "F1 M201.89 54.66A103.43 103.43 0 0 0 128.79 24H128A104 104 0 0 0 24 128v56a24 24 0 0 0 24 24h16a24 24 0 0 0 24-24v-40a24 24 0 0 0-24-24H40.36A88 88 0 0 1 128 40h.67a87.71 87.71 0 0 1 87 80H192a24 24 0 0 0-24 24v40a24 24 0 0 0 24 24h16a24 24 0 0 0 24-24v-56a103.4 103.4 0 0 0-30.11-73.34M64 136a8 8 0 0 1 8 8v40a8 8 0 0 1-8 8H48a8 8 0 0 1-8-8v-48Zm152 48a8 8 0 0 1-8 8h-16a8 8 0 0 1-8-8v-40a8 8 0 0 1 8-8h24Z"
        }
        BluetoothDeviceType::Speaker => {
            "F1 M155.51 24.81a8 8 0 0 0-8.42.88L77.25 80H32a16 16 0 0 0-16 16v64a16 16 0 0 0 16 16h45.25l69.84 54.31A8 8 0 0 0 160 224V32a8 8 0 0 0-4.49-7.19M32 96h40v64H32Zm112 111.64l-56-43.55V91.91l56-43.55Zm54-106.08a40 40 0 0 1 0 52.88a8 8 0 0 1-12-10.58a24 24 0 0 0 0-31.72a8 8 0 0 1 12-10.58M248 128a79.9 79.9 0 0 1-20.37 53.34a8 8 0 0 1-11.92-10.67a64 64 0 0 0 0-85.33a8 8 0 1 1 11.92-10.67A79.83 79.83 0 0 1 248 128"
        }
        BluetoothDeviceType::Keyboard => {
            "F1 M224 48H32a16 16 0 0 0-16 16v128a16 16 0 0 0 16 16h192a16 16 0 0 0 16-16V64a16 16 0 0 0-16-16m0 144H32V64h192zm-16-64a8 8 0 0 1-8 8H56a8 8 0 0 1 0-16h144a8 8 0 0 1 8 8m0-32a8 8 0 0 1-8 8H56a8 8 0 0 1 0-16h144a8 8 0 0 1 8 8M72 160a8 8 0 0 1-8 8h-8a8 8 0 0 1 0-16h8a8 8 0 0 1 8 8m96 0a8 8 0 0 1-8 8H96a8 8 0 0 1 0-16h64a8 8 0 0 1 8 8m40 0a8 8 0 0 1-8 8h-8a8 8 0 0 1 0-16h8a8 8 0 0 1 8 8"
        }
        BluetoothDeviceType::Mouse => {
            "F1 M144 16h-32a64.07 64.07 0 0 0-64 64v96a64.07 64.07 0 0 0 64 64h32a64.07 64.07 0 0 0 64-64V80a64.07 64.07 0 0 0-64-64m48 64v24h-56V32h8a48.05 48.05 0 0 1 48 48m-80-48h8v72H64V80a48.05 48.05 0 0 1 48-48m32 192h-32a48.05 48.05 0 0 1-48-48v-56h128v56a48.05 48.05 0 0 1-48 48"
        }
        BluetoothDeviceType::GameController => {
            "F1 M176 112h-24a8 8 0 0 1 0-16h24a8 8 0 0 1 0 16m-72-16h-8v-8a8 8 0 0 0-16 0v8h-8a8 8 0 0 0 0 16h8v8a8 8 0 0 0 16 0v-8h8a8 8 0 0 0 0-16m137.48 104.65a36 36 0 0 1-54.94 4.81c-.12-.12-.24-.24-.35-.37L146.48 160h-37l-39.67 45.09l-.35.37A36.08 36.08 0 0 1 44 216a36 36 0 0 1-35.44-42.25a.7.7 0 0 1 0-.14l16.37-84.09A59.88 59.88 0 0 1 83.89 40H172a60.08 60.08 0 0 1 59 49.25v.18l16.37 84.17a.7.7 0 0 1 0 .14a35.74 35.74 0 0 1-5.89 26.91M172 144a44 44 0 0 0 0-88H83.89a43.9 43.9 0 0 0-43.21 36.37v.13L24.3 176.59A20 20 0 0 0 58 194.3l41.92-47.59a8 8 0 0 1 6-2.71Zm59.7 32.59l-8.74-45A60 60 0 0 1 172 160h-4.2l30.2 34.31a20.09 20.09 0 0 0 17.46 5.39a20 20 0 0 0 16.23-23.11Z"
        }
        BluetoothDeviceType::Phone => {
            "F1 M176 16H80a24 24 0 0 0-24 24v176a24 24 0 0 0 24 24h96a24 24 0 0 0 24-24V40a24 24 0 0 0-24-24M72 64h112v128H72Zm8-32h96a8 8 0 0 1 8 8v8H72v-8a8 8 0 0 1 8-8m96 192H80a8 8 0 0 1-8-8v-8h112v8a8 8 0 0 1-8 8"
        }
        BluetoothDeviceType::Unknown => {
            "F1 M196.8 169.6L141.33 128l55.47-41.6a8 8 0 0 0 0-12.8l-64-48A8 8 0 0 0 120 32v80L68.8 73.6a8 8 0 0 0-9.6 12.8l55.47 41.6l-55.47 41.6a8 8 0 1 0 9.6 12.8L120 144v80a8 8 0 0 0 12.8 6.4l64-48a8 8 0 0 0 0-12.8M136 48l42.67 32L136 112Zm0 160v-64l42.67 32Z"
        }
    }
}

/// A device that connected or disconnected after the watcher's initial enumeration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluetoothConnectionChange {
    /// The device.
    pub device: BluetoothDeviceInfo,
    /// Connected rather than disconnected.
    pub connected: bool,
}

/// The banner's generation bookkeeping (`_activeGeneration` / `_isVisible` in C#).
#[cfg(windows)]
#[derive(Debug, Default)]
struct BannerState {
    active_generation: u64,
    visible: bool,
}

/// Connect / disconnect banners: the watcher plus the shared banner state machine.
#[cfg(windows)]
pub struct BluetoothNotifier {
    watch: Arc<WatchState>,
    host: PowerBtMonitorHost,
    banner: Mutex<BannerState>,
    events: Mutex<Vec<M05Event>>,
}

#[cfg(windows)]
impl BluetoothNotifier {
    /// Starts the device watcher on its own thread.
    #[must_use]
    pub fn start() -> Self {
        let watch = Arc::new(WatchState::default());
        let worker_watch = Arc::clone(&watch);
        thread::spawn(move || run_watcher(&worker_watch));
        Self {
            watch,
            host: PowerBtMonitorHost::for_session(0),
            banner: Mutex::new(BannerState::default()),
            events: Mutex::new(Vec::new()),
        }
    }

    /// Connection changes since the last call, oldest first (`DeviceConnected` / `DeviceDisconnected`).
    #[must_use]
    pub fn take_changes(&self) -> Vec<BluetoothConnectionChange> {
        self.watch.take_changes()
    }

    /// Asks the banner state machine to show `change` given the notch state `flags` (`TryShow`); it
    /// refuses while the notch is hidden, expanded or animating. On success the matching
    /// [`BluetoothBannerEvent::Show`] comes from the next [`Self::poll`], and a
    /// [`BluetoothBannerEvent::Dismiss`] follows after 3 s.
    pub fn try_show(&self, change: &BluetoothConnectionChange, flags: NotchFlags) -> bool {
        let bits = flag_bit(change.connected, BT_NOTIFY_FLAG_CONNECTED)
            | flag_bit(flags.visible, BT_NOTIFY_FLAG_NOTCH_VISIBLE)
            | flag_bit(flags.animating, BT_NOTIFY_FLAG_ANIMATING)
            | flag_bit(flags.expanded, BT_NOTIFY_FLAG_EXPANDED)
            | flag_bit(flags.music_expanded, BT_NOTIFY_FLAG_MUSIC_EXPANDED);
        let json = device_json(&change.device, change.connected);
        let (shown, _) = self.host.notification_command(&BtNotifyCommandInput {
            op: OP_TRY_SHOW,
            flags: bits,
            auto_dismiss_ms: DEFAULT_BT_NOTIFY_DISMISS_MS,
            device_json: &json,
        });
        log::info(
            "BLUETOOTH",
            &format!(
                "banner connected={} name='{}' shown={shown}",
                change.connected, change.device.name
            ),
        );
        shown
    }

    /// The banner requests queued by the state machine since the last call, oldest first; stale
    /// generations are dropped.
    pub fn poll(&self) -> Vec<BluetoothBannerEvent> {
        let Ok(mut events) = self.events.lock() else {
            return Vec::new();
        };
        events.clear();
        self.host.events().drain_into(&mut events, EVENT_BATCH);
        let Ok(mut banner) = self.banner.lock() else {
            return Vec::new();
        };
        events
            .iter()
            .filter_map(|event| banner_event(&mut banner, event))
            .collect()
    }

    /// The banner finished animating out (`MarkDismissed`).
    pub fn mark_dismissed(&self) {
        if let Ok(mut banner) = self.banner.lock() {
            banner.visible = false;
        }
        self.host.notification_command(&BtNotifyCommandInput {
            op: OP_MARK_DISMISSED,
            flags: 0,
            auto_dismiss_ms: 0,
            device_json: "",
        });
    }
}

#[cfg(windows)]
const fn flag_bit(on: bool, bit: u32) -> u32 {
    if on { bit } else { 0 }
}

/// Applies one host event to the banner bookkeeping (`HandleNativeShow` / `HandleNativeDismiss`).
#[cfg(windows)]
fn banner_event(banner: &mut BannerState, event: &M05Event) -> Option<BluetoothBannerEvent> {
    match event {
        M05Event::BtNotificationShow {
            generation,
            device_json,
        } => {
            let (device, connected) = parse_device_json(device_json)?;
            if *generation < banner.active_generation {
                return None;
            }
            banner.active_generation = *generation;
            banner.visible = true;
            Some(BluetoothBannerEvent::Show {
                device,
                connected,
                generation: *generation,
            })
        }
        M05Event::BtNotificationDismiss { generation } => {
            if *generation != banner.active_generation || !banner.visible {
                return None;
            }
            banner.visible = false;
            Some(BluetoothBannerEvent::Dismiss {
                generation: *generation,
            })
        }
        _ => None,
    }
}

/// Watcher bookkeeping shared with the WinRT callbacks.
#[cfg(windows)]
#[derive(Default)]
struct WatchState {
    inner: Mutex<WatchInner>,
}

#[cfg(windows)]
#[derive(Default)]
struct WatchInner {
    /// Generation of the live watcher; callbacks of older watchers are ignored.
    generation: u64,
    known: HashMap<String, BluetoothDeviceInfo>,
    enumerated: bool,
    restarts: i32,
    pending: VecDeque<BluetoothConnectionChange>,
}

#[cfg(windows)]
impl WatchState {
    fn take_changes(&self) -> Vec<BluetoothConnectionChange> {
        self.inner.lock().map_or_else(
            |_| Vec::new(),
            |mut inner| inner.pending.drain(..).collect(),
        )
    }

    /// Runs `f` on the bookkeeping if `generation` is still the live watcher.
    fn with_live(&self, generation: u64, f: impl FnOnce(&mut WatchInner)) {
        if let Ok(mut inner) = self.inner.lock()
            && inner.generation == generation
        {
            f(&mut inner);
        }
    }
}

#[cfg(windows)]
impl WatchInner {
    /// `AddDevice`: a newly known device is a connection once the initial enumeration completed.
    fn add(&mut self, device: BluetoothDeviceInfo) {
        if self.known.contains_key(&device.id) {
            return;
        }
        log::info(
            "BLUETOOTH",
            &format!(
                "device connected: {} ({:?})",
                device.name, device.device_type
            ),
        );
        self.known.insert(device.id.clone(), device.clone());
        if self.enumerated {
            self.push(BluetoothConnectionChange {
                device,
                connected: true,
            });
        }
    }

    /// `RemoveDevice`.
    fn remove(&mut self, id: &str) {
        let Some(device) = self.known.remove(id) else {
            return;
        };
        log::info("BLUETOOTH", &format!("device removed: {}", device.name));
        if self.enumerated {
            self.push(BluetoothConnectionChange {
                device,
                connected: false,
            });
        }
    }

    fn push(&mut self, change: BluetoothConnectionChange) {
        if self.pending.len() >= PENDING_CAP {
            self.pending.pop_front();
        }
        self.pending.push_back(change);
        crate::notch::wake();
    }
}

#[cfg(windows)]
fn device_info(id: String, name: String) -> BluetoothDeviceInfo {
    let device_type = detect_bluetooth_device_type(&name);
    BluetoothDeviceInfo {
        id,
        name,
        device_type,
    }
}

/// The worker: starts the watcher, and restarts it with backoff when Windows stops it.
#[cfg(windows)]
fn run_watcher(watch: &Arc<WatchState>) {
    // SAFETY: joins this worker thread to the multithreaded apartment for the WinRT watcher; the thread
    // keeps it for its whole life.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let (stopped_tx, stopped_rx) = mpsc::channel();
    loop {
        let generation = next_generation(watch);
        let watcher = match start_watcher(watch, generation, &stopped_tx) {
            Ok(watcher) => watcher,
            Err(e) => {
                log::error("BLUETOOTH", &format!("DeviceWatcher start failed: {e}"));
                return;
            }
        };
        log::info("BLUETOOTH", "DeviceWatcher started");
        if !wait_stopped(&stopped_rx, generation) {
            return;
        }
        stop_watcher(&watcher);
        let Some(delay) = next_restart_delay(watch) else {
            log::error(
                "BLUETOOTH",
                &format!(
                    "DeviceWatcher stopped {MAX_RESTARTS} consecutive times; pausing auto-restart"
                ),
            );
            return;
        };
        thread::sleep(delay);
    }
}

/// Retires the previous watcher's callbacks and clears the device set; returns the new generation.
#[cfg(windows)]
fn next_generation(watch: &WatchState) -> u64 {
    watch.inner.lock().map_or(0, |mut inner| {
        inner.generation += 1;
        inner.known.clear();
        inner.enumerated = false;
        inner.generation
    })
}

/// Blocks until watcher `generation` reports `Stopped`; `false` if the channel closed.
#[cfg(windows)]
fn wait_stopped(stopped: &Receiver<u64>, generation: u64) -> bool {
    loop {
        match stopped.recv() {
            Ok(stopped_generation) if stopped_generation == generation => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

#[cfg(windows)]
fn next_restart_delay(watch: &WatchState) -> Option<Duration> {
    let mut inner = watch.inner.lock().ok()?;
    if inner.restarts >= MAX_RESTARTS {
        return None;
    }
    let delay = compute_bt_restart_delay_ms(inner.restarts);
    inner.restarts += 1;
    Some(Duration::from_millis(delay))
}

#[cfg(windows)]
fn stop_watcher(watcher: &DeviceWatcher) {
    let running = watcher.Status().is_ok_and(|status| {
        status == DeviceWatcherStatus::Started
            || status == DeviceWatcherStatus::EnumerationCompleted
    });
    if running && let Err(e) = watcher.Stop() {
        log::error("BLUETOOTH", &format!("DeviceWatcher stop failed: {e}"));
    }
}

#[cfg(windows)]
fn start_watcher(
    watch: &Arc<WatchState>,
    generation: u64,
    stopped: &Sender<u64>,
) -> windows::core::Result<DeviceWatcher> {
    let properties: windows_collections::IIterable<HSTRING> = REQUESTED_PROPERTIES
        .iter()
        .map(|name| HSTRING::from(*name))
        .collect::<Vec<_>>()
        .into();
    let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        &HSTRING::from(WATCHER_AQS),
        &properties,
        DeviceInformationKind::AssociationEndpoint,
    )?;
    wire_watcher_events(&watcher, watch, generation, stopped)?;
    watcher.Start()?;
    Ok(watcher)
}

#[cfg(windows)]
fn wire_watcher_events(
    watcher: &DeviceWatcher,
    watch: &Arc<WatchState>,
    generation: u64,
    stopped: &Sender<u64>,
) -> windows::core::Result<()> {
    let (added, updated, removed) = (Arc::clone(watch), Arc::clone(watch), Arc::clone(watch));
    watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
        move |_, info: Ref<'_, DeviceInformation>| {
            on_added(&added, generation, info.ok()?);
            Ok(())
        },
    ))?;
    watcher.Updated(
        &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(
            move |_, update: Ref<'_, DeviceInformationUpdate>| {
                on_updated(&updated, generation, update.ok()?);
                Ok(())
            },
        ),
    )?;
    watcher.Removed(
        &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(
            move |_, update: Ref<'_, DeviceInformationUpdate>| {
                let id = update.ok()?.Id()?.to_string_lossy();
                removed.with_live(generation, |inner| inner.remove(&id));
                Ok(())
            },
        ),
    )?;
    wire_lifecycle_events(watcher, watch, generation, stopped)
}

#[cfg(windows)]
fn wire_lifecycle_events(
    watcher: &DeviceWatcher,
    watch: &Arc<WatchState>,
    generation: u64,
    stopped: &Sender<u64>,
) -> windows::core::Result<()> {
    let completed = Arc::clone(watch);
    watcher.EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(
        move |_, _| {
            completed.with_live(generation, |inner| {
                inner.enumerated = true;
                inner.restarts = 0;
                log::info(
                    "BLUETOOTH",
                    &format!(
                        "initial enumeration complete, {} device(s) connected",
                        inner.known.len()
                    ),
                );
            });
            Ok(())
        },
    ))?;
    let stopped = stopped.clone();
    watcher.Stopped(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(
        move |_, _| {
            let _ = stopped.send(generation);
            Ok(())
        },
    ))?;
    Ok(())
}

/// `Watcher_Added`: devices without a name are skipped (`CreateDeviceInfo`).
#[cfg(windows)]
fn on_added(watch: &WatchState, generation: u64, info: &DeviceInformation) {
    let (Ok(id), Ok(name)) = (info.Id(), info.Name()) else {
        return;
    };
    let name = name.to_string_lossy();
    if name.trim().is_empty() {
        return;
    }
    let device = device_info(id.to_string_lossy(), name);
    watch.with_live(generation, |inner| inner.add(device));
}

/// `Watcher_Updated`: a disconnect removes the device; a connect of an unknown device adds it, named
/// from its properties or, failing that, from its ID.
#[cfg(windows)]
fn on_updated(watch: &WatchState, generation: u64, update: &DeviceInformationUpdate) {
    let Ok(id) = update.Id().map(|id| id.to_string_lossy()) else {
        return;
    };
    let Ok(properties) = update.Properties() else {
        return;
    };
    let property = |name: &str| -> Option<IPropertyValue> {
        let key = HSTRING::from(name);
        properties
            .HasKey(&key)
            .ok()
            .filter(|has| *has)
            .and_then(|_| properties.Lookup(&key).ok())
            .and_then(|value| value.cast::<IPropertyValue>().ok())
    };
    let Some(connected) = property(PROP_CONNECTED).and_then(|v| v.GetBoolean().ok()) else {
        return;
    };
    let display_name = property(PROP_NAME)
        .and_then(|v| v.GetString().ok())
        .map(|name| name.to_string_lossy())
        .filter(|name| !name.trim().is_empty());
    watch.with_live(generation, |inner| {
        if !connected {
            inner.remove(&id);
        } else if !inner.known.contains_key(&id) {
            let name = display_name
                .unwrap_or_else(|| id[extract_bluetooth_name_start_utf8(&id)..].to_owned());
            inner.add(device_info(id.clone(), name));
        }
    });
}

/// Bluetooth battery devices; this platform has no Bluetooth battery source, so the list stays empty.
#[cfg(not(windows))]
pub struct BluetoothFeed;

#[cfg(not(windows))]
impl BluetoothFeed {
    /// No battery source runs here, so `_wanted` has no effect.
    #[must_use]
    pub fn start(_wanted: bool) -> Self {
        Self
    }

    /// Same as [`Self::start`] here.
    #[must_use]
    pub fn start_prewarmed(_wanted: bool) -> Self {
        Self
    }

    /// No refresh loop to start or pause here.
    pub fn set_wanted(&self, _wanted: bool) {}

    /// Always empty: no Bluetooth battery source runs on this platform.
    #[must_use]
    pub fn devices(&self) -> Vec<BluetoothBatteryDevice> {
        Vec::new()
    }

    /// Always ready: there is nothing to wait for here.
    #[must_use]
    pub fn ready(&self) -> bool {
        true
    }
}

/// Connect / disconnect banners; this platform has no Bluetooth watcher, so no banner is shown.
#[cfg(not(windows))]
pub struct BluetoothNotifier;

#[cfg(not(windows))]
impl BluetoothNotifier {
    /// No device watcher to start here.
    #[must_use]
    pub fn start() -> Self {
        Self
    }

    /// Always empty: no watcher reports connection changes on this platform.
    #[must_use]
    pub fn take_changes(&self) -> Vec<BluetoothConnectionChange> {
        Vec::new()
    }

    /// Never shows a banner: no watcher reports changes on this platform.
    pub fn try_show(&self, _change: &BluetoothConnectionChange, _flags: NotchFlags) -> bool {
        false
    }

    /// Always empty: no banner events on this platform.
    #[must_use]
    pub fn poll(&self) -> Vec<BluetoothBannerEvent> {
        Vec::new()
    }

    /// No banner to dismiss here.
    pub fn mark_dismissed(&self) {}
}
