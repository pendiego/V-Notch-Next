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
            "M12,1C7,1,3,5,3,10v6c0,1.66,1.34,3,3,3h1c1.1,0,2-0.9,2-2v-4c0-1.1-0.9-2-2-2H5.17C5.6,6.17,8.48,3.5,12,3.5 s6.4,2.67,6.83,6.5H17c-1.1,0-2,0.9-2,2v4c0,1.1,0.9,2,2,2h1c1.66,0,3-1.34,3-3v-6C21,5,17,1,12,1z"
        }
        BluetoothDeviceType::Speaker => {
            "M3,9v6h4l5,5V4L7,9H3z M16.5,12c0-1.77-1.02-3.29-2.5-4.03v8.05C15.48,15.29,16.5,13.77,16.5,12z M14,3.23v2.06 c2.89,0.86,5,3.54,5,6.71s-2.11,5.85-5,6.71v2.06c4.01-0.91,7-4.49,7-8.77S18.01,4.14,14,3.23z"
        }
        BluetoothDeviceType::Keyboard => {
            "M20,5H4C2.9,5,2,5.9,2,7v10c0,1.1,0.9,2,2,2h16c1.1,0,2-0.9,2-2V7C22,5.9,21.1,5,20,5z M11,8h2v2h-2V8z M11,11h2v2h-2 V11z M8,8h2v2H8V8z M8,11h2v2H8V11z M7,13H5v-2h2V13z M7,10H5V8h2V10z M16,17H8v-2h8V17z M16,13h-2v-2h2V13z M16,10h-2V8h2V10z M19,13h-2v-2h2V13z M19,10h-2V8h2V10z"
        }
        BluetoothDeviceType::Mouse => {
            "M13,1.07V9h7c0-4.08-3.05-7.44-7-7.93z M4,15c0,4.42,3.58,8,8,8s8-3.58,8-8v-4H4V15z M11,1.07C7.05,1.56,4,4.92,4,9h7V1.07z"
        }
        BluetoothDeviceType::GameController => {
            "M21.58,16.09l-1.09-7.66C20.21,6.46,18.52,5,16.53,5H7.47C5.48,5,3.79,6.46,3.51,8.43l-1.09,7.66 C2.2,17.63,3.39,19,4.94,19c0.68,0,1.32-0.27,1.8-0.75L9,16h6l2.25,2.25c0.48,0.48,1.13,0.75,1.8,0.75 C20.61,19,21.8,17.63,21.58,16.09z M11,11H9v2H8v-2H6v-1h2V8h1v2h2V11z M15,10c-0.55,0-1-0.45-1-1s0.45-1,1-1s1,0.45,1,1 S15.55,10,15,10z M17,13c-0.55,0-1-0.45-1-1s0.45-1,1-1s1,0.45,1,1S17.55,13,17,13z"
        }
        BluetoothDeviceType::Phone => {
            "M17,1.01L7,1C5.9,1,5,1.9,5,3v18c0,1.1,0.9,2,2,2h10c1.1,0,2-0.9,2-2V3C19,1.9,18.1,1.01,17,1.01z M17,19H7V5h10V19z"
        }
        BluetoothDeviceType::Unknown => {
            "M17.71,7.71L12,2h-1v7.59L6.41,5L5,6.41L10.59,12L5,17.59L6.41,19L11,14.41V22h1l5.71-5.71L13.41,12L17.71,7.71z M13,5.83l1.88,1.88L13,9.59V5.83z M14.88,16.29L13,18.17v-3.76L14.88,16.29z"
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
