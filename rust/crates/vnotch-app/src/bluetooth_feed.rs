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
            "M4.76 12.54L5.07 12.46Q5.71 12.3 6.23 12.7Q6.75 13.11 6.75 13.77L6.75 19.23Q6.75 19.89 6.23 20.3Q5.71 20.7 5.07 20.54L3.33 20.11Q1.25 19.58 1.25 17.44L1.25 15.56Q1.25 13.46 3.25 12.91Q3.28 8.96 5.78 6.14Q8.35 3.25 12 3.25Q15.65 3.25 18.22 6.14Q20.72 8.96 20.75 12.91Q22.75 13.46 22.75 15.56L22.75 17.44Q22.75 19.58 20.67 20.11L18.93 20.54Q18.29 20.7 17.77 20.3Q17.25 19.89 17.25 19.23L17.25 13.77Q17.25 13.11 17.77 12.7Q18.29 12.3 18.93 12.46L19.24 12.54Q19.1 9.39 17.1 7.13Q14.98 4.75 12 4.75Q9.02 4.75 6.9 7.13Q4.9 9.39 4.76 12.54ZM19.76 14.21L18.75 13.96L18.75 19.04L20.3 18.65Q21.25 18.41 21.25 17.44L21.25 15.56Q21.25 14.59 20.3 14.35L19.86 14.24Q19.81 14.23 19.76 14.21ZM4.14 14.24L3.7 14.35Q2.75 14.59 2.75 15.56L2.75 17.44Q2.75 18.41 3.7 18.65L5.25 19.04L5.25 13.96L4.24 14.21Q4.19 14.23 4.14 14.24Z"
        }
        BluetoothDeviceType::Speaker => {
            "M0.25 13.86L0.25 10.14Q0.25 7.39 3 7.39L5.9 7.39Q5.97 7.39 6.04 7.35L12.04 3.4Q12.91 2.82 13.83 3.32Q14.75 3.81 14.75 4.86L14.75 19.14Q14.75 20.19 13.83 20.68Q12.91 21.18 12.04 20.6L6.04 16.65Q5.97 16.61 5.9 16.61L3 16.61Q0.25 16.61 0.25 13.86ZM1.75 13.86Q1.75 15.11 3 15.11L5.9 15.11Q6.43 15.11 6.86 15.4L12.86 19.35Q12.99 19.43 13.12 19.36Q13.25 19.29 13.25 19.14L13.25 4.86Q13.25 4.71 13.12 4.64Q12.99 4.57 12.86 4.65L6.86 8.6Q6.43 8.89 5.9 8.89L3 8.89Q1.75 8.89 1.75 10.14ZM21.03 3.97Q23.75 6.69 23.75 11.5Q23.75 16.31 21.03 19.03Q20.81 19.25 20.5 19.25Q20.19 19.25 19.97 19.03Q19.75 18.81 19.75 18.5Q19.75 18.19 19.97 17.97Q22.25 15.69 22.25 11.5Q22.25 7.31 19.97 5.03Q19.75 4.81 19.75 4.5Q19.75 4.19 19.97 3.97Q20.19 3.75 20.5 3.75Q20.81 3.75 21.03 3.97ZM18.03 6.97Q19.75 8.69 19.75 11.5Q19.75 14.31 18.03 16.03Q17.81 16.25 17.5 16.25Q17.19 16.25 16.97 16.03Q16.75 15.81 16.75 15.5Q16.75 15.19 16.97 14.97Q18.25 13.69 18.25 11.5Q18.25 9.31 16.97 8.03Q16.75 7.81 16.75 7.5Q16.75 7.19 16.97 6.97Q17.19 6.75 17.5 6.75Q17.81 6.75 18.03 6.97Z"
        }
        BluetoothDeviceType::Keyboard => {
            "M9.75 6L9.75 8.25L14.25 8.25L14.25 6Q14.25 2.25 18 2.25Q21.75 2.25 21.75 6Q21.75 9.75 18 9.75L15.75 9.75L15.75 14.25L18 14.25Q21.75 14.25 21.75 18Q21.75 21.75 18 21.75Q14.25 21.75 14.25 18L14.25 15.75L9.75 15.75L9.75 18Q9.75 21.75 6 21.75Q2.25 21.75 2.25 18Q2.25 14.25 6 14.25L8.25 14.25L8.25 9.75L6 9.75Q2.25 9.75 2.25 6Q2.25 2.25 6 2.25Q9.75 2.25 9.75 6ZM14.25 14.25L14.25 9.75L9.75 9.75L9.75 14.25ZM8.25 6Q8.25 3.75 6 3.75Q3.75 3.75 3.75 6Q3.75 8.25 6 8.25L8.25 8.25ZM15.75 6L15.75 8.25L18 8.25Q20.25 8.25 20.25 6Q20.25 3.75 18 3.75Q15.75 3.75 15.75 6ZM8.25 15.75L6 15.75Q3.75 15.75 3.75 18Q3.75 20.25 6 20.25Q8.25 20.25 8.25 18ZM15.75 15.75L15.75 18Q15.75 20.25 18 20.25Q20.25 20.25 20.25 18Q20.25 15.75 18 15.75Z"
        }
        BluetoothDeviceType::Mouse => {
            "M12 1.25Q15.62 1.25 18.19 3.81Q20.75 6.38 20.75 10L20.75 14Q20.75 17.62 18.19 20.19Q15.62 22.75 12 22.75Q8.38 22.75 5.81 20.19Q3.25 17.62 3.25 14L3.25 10Q3.25 6.38 5.81 3.81Q8.38 1.25 12 1.25ZM11.25 2.78Q8.73 3.02 6.87 4.87Q4.75 7 4.75 10L4.75 14Q4.75 17 6.87 19.13Q9 21.25 12 21.25Q15 21.25 17.13 19.13Q19.25 17 19.25 14L19.25 10Q19.25 7 17.13 4.87Q15.27 3.02 12.75 2.78L12.75 9Q12.75 9.31 12.53 9.53Q12.31 9.75 12 9.75Q11.69 9.75 11.47 9.53Q11.25 9.31 11.25 9Z"
        }
        BluetoothDeviceType::GameController => {
            "M18.11 17.06Q19.54 19.07 21.19 18.18Q22.86 17.28 22.28 15.2L19.67 5.71Q19.42 4.75 18.44 4.75L5.56 4.75Q4.59 4.75 4.35 5.7Q2.88 11.53 1.87 15.2Q1.29 17.28 2.96 18.18Q4.6 19.07 6.03 17.06Q6.21 16.81 6.52 16.76Q6.83 16.71 7.08 16.89Q7.33 17.07 7.38 17.38Q7.43 17.68 7.25 17.94Q5.05 21.01 2.24 19.5Q-0.48 18.04 0.42 14.8Q1.43 11.15 2.89 5.33Q3.41 3.25 5.56 3.25L18.44 3.25Q20.57 3.25 21.12 5.31L23.72 14.8Q24.62 18.04 21.9 19.5Q19.09 21.01 16.89 17.94Q16.71 17.68 16.76 17.38Q16.81 17.07 17.06 16.89Q17.32 16.71 17.62 16.76Q17.93 16.81 18.11 17.06ZM16 16.75Q13.25 16.75 13.25 14Q13.25 11.25 16 11.25Q18.75 11.25 18.75 14Q18.75 16.75 16 16.75ZM8 16.75Q6.62 16.75 5.94 16.06Q5.25 15.38 5.25 14Q5.25 12.86 6.05 12.06Q6.86 11.25 8 11.25Q10.75 11.25 10.75 14Q10.75 16.75 8 16.75ZM7.75 7L7.75 7.75L8.5 7.75Q8.81 7.75 9.03 7.97Q9.25 8.19 9.25 8.5Q9.25 8.81 9.03 9.03Q8.81 9.25 8.5 9.25L7.75 9.25L7.75 10Q7.75 10.31 7.53 10.53Q7.31 10.75 7 10.75Q6.69 10.75 6.47 10.53Q6.25 10.31 6.25 10L6.25 9.25L5.5 9.25Q5.19 9.25 4.97 9.03Q4.75 8.81 4.75 8.5Q4.75 8.19 4.97 7.97Q5.19 7.75 5.5 7.75L6.25 7.75L6.25 7Q6.25 6.69 6.47 6.47Q6.69 6.25 7 6.25Q7.31 6.25 7.53 6.47Q7.75 6.69 7.75 7ZM16 15.25Q17.25 15.25 17.25 14Q17.25 12.75 16 12.75Q14.75 12.75 14.75 14Q14.75 15.25 16 15.25ZM8 15.25Q9.25 15.25 9.25 14Q9.25 12.75 8 12.75Q7.48 12.75 7.12 13.12Q6.75 13.48 6.75 14Q6.75 14.62 7.06 14.94Q7.38 15.25 8 15.25ZM16.99 9.44L17 9.45Q17.23 9.66 17.25 9.97Q17.27 10.28 17.06 10.51Q16.85 10.74 16.54 10.76Q16.23 10.77 16 10.57L15.99 10.56Q15.76 10.35 15.74 10.04Q15.73 9.73 15.93 9.5Q16.14 9.27 16.45 9.25Q16.76 9.23 16.99 9.44ZM16.99 6.44L17 6.45Q17.23 6.66 17.25 6.97Q17.27 7.28 17.06 7.51Q16.85 7.74 16.54 7.76Q16.23 7.78 16 7.57L15.99 7.56Q15.76 7.35 15.74 7.04Q15.73 6.73 15.93 6.5Q16.14 6.27 16.45 6.25Q16.76 6.24 16.99 6.44ZM18.5 7.94L18.51 7.95Q18.74 8.16 18.76 8.47Q18.78 8.78 18.57 9.01Q18.36 9.24 18.05 9.26Q17.74 9.27 17.51 9.07L17.5 9.06Q17.27 8.85 17.25 8.54Q17.24 8.23 17.44 8Q17.65 7.77 17.96 7.75Q18.27 7.74 18.5 7.94ZM15.5 7.94L15.51 7.95Q15.74 8.16 15.76 8.47Q15.78 8.78 15.57 9.01Q15.36 9.24 15.05 9.26Q14.74 9.27 14.51 9.07L14.5 9.06Q14.27 8.85 14.25 8.54Q14.23 8.23 14.44 8Q14.65 7.77 14.96 7.75Q15.27 7.74 15.5 7.94Z"
        }
        BluetoothDeviceType::Phone => {
            "M6.25 19.4L6.25 4.6Q6.25 3.25 7.6 3.25L16.4 3.25Q17.75 3.25 17.75 4.6L17.75 19.4Q17.75 20.75 16.4 20.75L7.6 20.75Q6.25 20.75 6.25 19.4ZM7.75 19.25L16.25 19.25L16.25 4.75L7.75 4.75ZM11.44 15.51L11.45 15.5Q11.66 15.27 11.97 15.25Q12.28 15.23 12.51 15.44Q12.74 15.65 12.76 15.96Q12.77 16.27 12.57 16.5L12.56 16.51Q12.35 16.74 12.04 16.76Q11.73 16.77 11.5 16.57Q11.27 16.36 11.25 16.05Q11.23 15.74 11.44 15.51Z"
        }
        BluetoothDeviceType::Unknown => {
            "M7.22 7.42L11 10.48L11 2Q11 1.69 11.22 1.47Q11.44 1.25 11.75 1.25Q12.06 1.25 12.28 1.47L17.78 6.97Q18 7.19 18 7.5Q18 7.81 17.78 8.03Q17.75 8.06 17.72 8.08L12.88 12L17.72 15.92Q17.96 16.11 18 16.42Q18.03 16.73 17.83 16.97Q17.81 17 17.78 17.03L12.28 22.53Q12.06 22.75 11.75 22.75Q11.44 22.75 11.22 22.53Q11 22.31 11 22L11 13.52L7.22 16.58Q6.98 16.78 6.67 16.75Q6.36 16.71 6.17 16.47Q5.97 16.23 6 15.92Q6.04 15.61 6.28 15.42L10.5 12L6.28 8.58Q6.04 8.39 6 8.08Q5.97 7.77 6.17 7.53Q6.36 7.29 6.67 7.25Q6.98 7.22 7.22 7.42ZM12.5 10.38L16.13 7.44L12.5 3.81ZM12.5 13.62L12.5 20.19L16.13 16.56Z"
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
