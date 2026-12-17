//! The Devices page: active monitor, camera, visualizer speaker and battery source.
//!
//! Enumeration runs on worker threads and publishes into one slot per device kind. The choice
//! functions only read those slots, so opening a dropdown never waits on the operating system.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use vnotch_core::audio::mixer::AudioDeviceInfo;
use vnotch_core::power::battery::BluetoothBatteryDevice;
use vnotch_core::settings::model::{
    AUTO_BLUETOOTH_BATTERY_DEVICE_ID, NotchSettings, SYSTEM_BATTERY_DEVICE_ID,
};
#[cfg(windows)]
use vnotch_rust::sys::m04::desktop_probe::monitor_get_device_id_utf8;
#[cfg(windows)]
use vnotch_rust::sys::m05::power::PowerBtMonitorHost;
#[cfg(windows)]
use vnotch_rust::sys::m07::mixer::enumerate_devices;
#[cfg(windows)]
use vnotch_rust::sys::webcam::devices::{WebcamDeviceInfo, enumerate_color_devices};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{LPARAM, RECT, TRUE};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
#[cfg(windows)]
use windows_sys::core::BOOL;

/// A camera as the choice list reads it; the Linux build enumerates no webcams yet.
#[cfg(not(windows))]
#[allow(dead_code, reason = "no webcam enumeration on this platform yet")]
struct WebcamDeviceInfo {
    id: String,
    name: String,
}

use self::mapping::MonitorInfo;
use super::schema::{Choice, Options, Row, Store};
use super::tr_fmt;
use super::window::request_repaint;
use crate::i18n::tr;
use crate::log;

/// The Devices page rows, in C# order: monitor, camera, visualizer speaker, battery source.
///
/// Labels and hints are the C# `Loc` keys (`label` and `label + ".hint"`).
pub const ROWS: &[Row] = &[
    Row::section("settings.section.devices"),
    Row::choice(
        "settings.activeMonitor",
        Store::Custom(monitor_get, monitor_set),
        Options::Dynamic(monitor_choices),
    ),
    Row::choice(
        "settings.camera",
        Store::Custom(camera_get, camera_set),
        Options::Dynamic(camera_choices),
    ),
    Row::choice(
        "settings.visualizerAudio",
        Store::Custom(audio_get, audio_set),
        Options::Dynamic(audio_choices),
    ),
    Row::choice(
        "settings.batteryDevice",
        Store::Custom(battery_get, battery_set),
        Options::Dynamic(battery_choices),
    ),
];

/// Starts a background enumeration of every source the page lists, then repaints the window.
///
/// Calls made while a pass runs are coalesced into one more pass after it, so a device change that
/// lands mid-enumeration is never missed.
pub fn refresh() {
    PENDING.store(true, Ordering::SeqCst);
    if RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let spawned = thread::Builder::new()
        .name("settings-devices".to_owned())
        .spawn(worker);
    if let Err(e) = spawned {
        RUNNING.store(false, Ordering::SeqCst);
        log::error("SETTINGS-DEVICES", &format!("worker spawn failed: {e}"));
    }
}

static PENDING: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

static MONITORS: Slot<MonitorInfo> = Slot::new();
static CAMERAS: Slot<WebcamDeviceInfo> = Slot::new();
static AUDIO: Slot<AudioDeviceInfo> = Slot::new();
static MICS: Slot<AudioDeviceInfo> = Slot::new();
static BATTERY: Slot<BluetoothBatteryDevice> = Slot::new();

/// The newest enumeration of one device kind; `None` until the first one completes.
struct Slot<T>(Mutex<Option<Arc<[T]>>>);

impl<T> Slot<T> {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn publish(&self, items: Vec<T>) {
        *self.cell() = Some(items.into());
    }

    fn read(&self) -> Option<Arc<[T]>> {
        self.cell().clone()
    }

    fn cell(&self) -> MutexGuard<'_, Option<Arc<[T]>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Runs passes until no refresh is pending. Only one worker runs at a time (`RUNNING`).
fn worker() {
    loop {
        while PENDING.swap(false, Ordering::SeqCst) {
            enumerate_all();
        }
        RUNNING.store(false, Ordering::SeqCst);
        if !PENDING.load(Ordering::SeqCst)
            || RUNNING
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return;
        }
    }
}

#[cfg(windows)]
fn enumerate_all() {
    thread::scope(|scope| {
        scope.spawn(publish_monitors);
        scope.spawn(publish_cameras);
        scope.spawn(publish_audio);
        scope.spawn(publish_mics);
        scope.spawn(publish_battery);
    });
}

/// The Linux build enumerates no devices yet, so every list is published empty.
#[cfg(not(windows))]
fn enumerate_all() {
    MONITORS.publish(Vec::new());
    CAMERAS.publish(Vec::new());
    AUDIO.publish(Vec::new());
    MICS.publish(Vec::new());
    BATTERY.publish(Vec::new());
    request_repaint();
}

#[cfg(windows)]
fn publish_monitors() {
    MONITORS.publish(enumerate_monitors());
    request_repaint();
}

#[cfg(windows)]
fn publish_cameras() {
    match enumerate_color_devices() {
        Ok(cameras) => CAMERAS.publish(cameras),
        Err(e) => {
            log::error("SETTINGS-CAMERA", &format!("enumeration failed: {e}"));
            CAMERAS.publish(Vec::new());
        }
    }
    request_repaint();
}

#[cfg(windows)]
fn publish_audio() {
    match enumerate_devices(0) {
        Ok(devices) => AUDIO.publish(devices),
        Err(hr) => {
            log::error(
                "SETTINGS-VIS-AUDIO",
                &format!("enumeration failed: 0x{hr:08X}"),
            );
            AUDIO.publish(Vec::new());
        }
    }
    request_repaint();
}

#[cfg(windows)]
fn publish_mics() {
    match enumerate_devices(1) {
        Ok(devices) => MICS.publish(devices),
        Err(hr) => {
            log::error("SETTINGS-MIC", &format!("enumeration failed: 0x{hr:08X}"));
            MICS.publish(Vec::new());
        }
    }
    request_repaint();
}

#[cfg(windows)]
fn publish_battery() {
    match PowerBtMonitorHost::for_session(0).refresh_devices_blocking(true) {
        Ok(devices) => {
            BATTERY.publish(devices);
            request_repaint();
        }
        // The previous list stays on screen, as C# keeps `_batteryDevices` on failure.
        Err(e) => log::error("SETTINGS-BATTERY", &format!("refresh failed: {e}")),
    }
}

/// A display as the enumeration found it, before its position is known.
#[cfg(windows)]
struct RawMonitor {
    device: String,
    primary: bool,
    width: i32,
    height: i32,
}

#[cfg(windows)]
fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut found: Vec<RawMonitor> = Vec::new();
    // SAFETY: `found` outlives the call, and `on_monitor` receives it as `data` only while
    // `EnumDisplayMonitors` runs on this thread.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(on_monitor),
            (&raw mut found) as LPARAM,
        );
    }
    found
        .into_iter()
        .enumerate()
        .map(|(position, raw)| MonitorInfo {
            index: i32::try_from(position).unwrap_or(i32::MAX),
            id: monitor_device_id(&raw.device),
            primary: raw.primary,
            width: raw.width,
            height: raw.height,
        })
        .collect()
}

/// The stable id of a display, falling back to its device name as C# `GetId` does.
#[cfg(windows)]
fn monitor_device_id(device: &str) -> String {
    let id = monitor_get_device_id_utf8(device);
    if id.is_empty() { device.to_owned() } else { id }
}

/// `EnumDisplayMonitors` callback that appends each display to the `Vec<RawMonitor>` behind `data`.
///
/// # Safety
/// `data` must be the `*mut Vec<RawMonitor>` passed to `EnumDisplayMonitors` by `enumerate_monitors`.
#[cfg(windows)]
unsafe extern "system" fn on_monitor(
    monitor: HMONITOR,
    _dc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the `&mut Vec` that `enumerate_monitors` passed, and it outlives this call.
    let found = unsafe { &mut *(data as *mut Vec<RawMonitor>) };
    // SAFETY: `MONITORINFOEXW` is plain data; all zeros is valid until `cbSize` is set below.
    let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    info.monitorInfo.cbSize = u32::try_from(std::mem::size_of::<MONITORINFOEXW>()).unwrap_or(0);
    // SAFETY: `info` is a live `MONITORINFOEXW` whose `cbSize` is set; its first field is the
    // `MONITORINFO` that `GetMonitorInfoW` fills.
    if unsafe { GetMonitorInfoW(monitor, &raw mut info.monitorInfo) } != 0 {
        let len = info
            .szDevice
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(info.szDevice.len());
        let rect = info.monitorInfo.rcMonitor;
        found.push(RawMonitor {
            device: String::from_utf16_lossy(&info.szDevice[..len]),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        });
    }
    TRUE
}

/// Display label as C# `MonitorSelection.GetChoices`: "Display 1 (Primary) (1920 × 1080)".
fn monitor_label(monitor: &MonitorInfo) -> String {
    let number = (monitor.index + 1).to_string();
    let name = tr_fmt("settings.display.name", &[number.as_str()]);
    let primary = if monitor.primary {
        tr("settings.display.primary")
    } else {
        String::new()
    };
    format!("{name}{primary} ({} × {})", monitor.width, monitor.height)
}

/// The only option while a device list is still being enumerated, so the dropdown does not show a raw value.
fn detecting() -> Vec<Choice> {
    vec![Choice::new("", tr("settings.device.detecting"))]
}

fn monitor_choices(settings: &NotchSettings) -> Vec<Choice> {
    let Some(monitors) = MONITORS.read() else {
        return detecting();
    };
    let saved = &settings.monitor_device_id;
    let mut out: Vec<Choice> = monitors
        .iter()
        .map(|m| Choice::new(mapping::monitor_value(m.index, &m.id), monitor_label(m)))
        .collect();
    if !saved.is_empty()
        && mapping::select_monitor(&monitors, settings.monitor_index, saved).is_none()
    {
        out.push(Choice::new(
            mapping::monitor_value(settings.monitor_index, saved),
            tr("settings.display.disconnected"),
        ));
    }
    out
}

/// The option the saved monitor selection shows: the connected display it names, or the saved pair.
fn monitor_get(settings: &NotchSettings) -> String {
    let saved = &settings.monitor_device_id;
    let shown = MONITORS.read().and_then(|monitors| {
        let position = mapping::select_monitor(&monitors, settings.monitor_index, saved)?;
        let m = &monitors[position];
        Some(mapping::monitor_value(m.index, &m.id))
    });
    shown.unwrap_or_else(|| mapping::monitor_value(settings.monitor_index, saved))
}

/// Writes both `MonitorIndex` and `MonitorDeviceId`, as C# `SettingsWindow.Actions` snapshots them.
fn monitor_set(settings: &mut NotchSettings, value: &str) {
    let Some((index, id)) = mapping::parse_monitor_value(value) else {
        return;
    };
    settings.monitor_index = index;
    id.clone_into(&mut settings.monitor_device_id);
}

/// Appends an "unavailable" entry when the saved id is not among `out`, so the saved value is kept.
fn keep_saved(out: &mut Vec<Choice>, saved: &str, ignore_case: bool, unavailable_key: &str) {
    if mapping::is_missing(saved, out.iter().map(|c| c.value.as_str()), ignore_case) {
        out.push(Choice::new(saved, tr_fmt(unavailable_key, &[saved])));
    }
}

fn camera_choices(settings: &NotchSettings) -> Vec<Choice> {
    let Some(cameras) = CAMERAS.read() else {
        return detecting();
    };
    let mut out: Vec<Choice> = if cameras.is_empty() {
        vec![Choice::new("", tr("settings.camera.none"))]
    } else {
        cameras
            .iter()
            .map(|c| Choice::new(c.id.clone(), c.name.clone()))
            .collect()
    };
    keep_saved(
        &mut out,
        &settings.camera_device_id,
        false,
        "settings.visualizerAudio.unavailable",
    );
    out
}

/// An empty saved id is the first camera, which is what the camera feed opens; it is shown as such
/// without being written back.
fn camera_get(settings: &NotchSettings) -> String {
    if !settings.camera_device_id.is_empty() {
        return settings.camera_device_id.clone();
    }
    CAMERAS
        .read()
        .and_then(|cameras| cameras.first().map(|c| c.id.clone()))
        .unwrap_or_default()
}

fn camera_set(settings: &mut NotchSettings, value: &str) {
    value.clone_into(&mut settings.camera_device_id);
}

fn audio_choices(settings: &NotchSettings) -> Vec<Choice> {
    let mut out = vec![Choice::new("", tr("settings.visualizerAudio.default"))];
    if let Some(devices) = AUDIO.read() {
        out.extend(
            devices
                .iter()
                .map(|d| Choice::new(d.id.clone(), d.friendly_name.clone())),
        );
        keep_saved(
            &mut out,
            &settings.visualizer_audio_device_id,
            false,
            "settings.visualizerAudio.unavailable",
        );
    }
    out
}

/// The empty id is the default microphone, which is the first option, so the saved value shows as is.
pub(super) fn mic_choices(settings: &NotchSettings) -> Vec<Choice> {
    let mut out = vec![Choice::new("", tr("settings.speech.mic.default"))];
    if let Some(devices) = MICS.read() {
        out.extend(
            devices
                .iter()
                .map(|d| Choice::new(d.id.clone(), d.friendly_name.clone())),
        );
        keep_saved(
            &mut out,
            &settings.speech_to_text_microphone,
            false,
            "settings.visualizerAudio.unavailable",
        );
    }
    out
}

/// The empty id is the default speaker, which is the first option, so the saved value shows as is.
fn audio_get(settings: &NotchSettings) -> String {
    settings.visualizer_audio_device_id.clone()
}

fn audio_set(settings: &mut NotchSettings, value: &str) {
    value.clone_into(&mut settings.visualizer_audio_device_id);
}

fn battery_choices(settings: &NotchSettings) -> Vec<Choice> {
    let mut out = vec![
        Choice::new(
            SYSTEM_BATTERY_DEVICE_ID,
            tr("settings.batteryDevice.system"),
        ),
        Choice::new(
            AUTO_BLUETOOTH_BATTERY_DEVICE_ID,
            tr("settings.batteryDevice.auto"),
        ),
    ];
    if let Some(devices) = BATTERY.read() {
        out.extend(devices.iter().map(battery_choice));
    }
    keep_saved(
        &mut out,
        &settings.battery_device_id,
        true,
        "settings.batteryDevice.unavailable",
    );
    out
}

/// "Name · 80%" when connected with a reading, "Name · —" when connected without one, and the
/// "not connected" text otherwise, as C# `PopulateBatterySources`.
fn battery_choice(device: &BluetoothBatteryDevice) -> Choice {
    let label = if device.is_connected {
        let reading = if device.has_reading() {
            format!("{}%", device.percentage)
        } else {
            "—".to_owned()
        };
        format!("{} · {reading}", device.name)
    } else {
        tr_fmt(
            "settings.batteryDevice.unavailable",
            &[device.name.as_str()],
        )
    };
    Choice::new(device.id.clone(), label)
}

/// The battery id the saved one names, compared ignoring case as C# does; the saved value otherwise.
fn battery_get(settings: &NotchSettings) -> String {
    let devices = BATTERY.read();
    let known = [SYSTEM_BATTERY_DEVICE_ID, AUTO_BLUETOOTH_BATTERY_DEVICE_ID]
        .into_iter()
        .chain(
            devices
                .iter()
                .flat_map(|list| list.iter())
                .map(|d| d.id.as_str()),
        );
    mapping::matched(&settings.battery_device_id, known, true)
        .map_or_else(|| settings.battery_device_id.clone(), str::to_owned)
}

fn battery_set(settings: &mut NotchSettings, value: &str) {
    value.clone_into(&mut settings.battery_device_id);
}

/// Pure selection and encoding rules, free of Win32 and i18n so they can be tested on their own.
mod mapping {
    /// One display as `Screen.AllScreens` orders them.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct MonitorInfo {
        /// Position in the enumeration; the saved `MonitorIndex`.
        pub index: i32,
        /// Stable device id; the saved `MonitorDeviceId`.
        pub id: String,
        /// Whether this is the primary display.
        pub primary: bool,
        /// Width in pixels.
        pub width: i32,
        /// Height in pixels.
        pub height: i32,
    }

    /// The option value of a monitor: its index and device id, `index|id`.
    #[must_use]
    pub fn monitor_value(index: i32, id: &str) -> String {
        format!("{index}|{id}")
    }

    /// Splits an option value made by [`monitor_value`] back into index and id.
    #[must_use]
    pub fn parse_monitor_value(value: &str) -> Option<(i32, &str)> {
        let (index, id) = value.split_once('|')?;
        Some((index.parse().ok()?, id))
    }

    /// Position of the display the saved selection names, as the notch places itself
    /// (`notch::drag::chosen_display`): by id when one is saved; otherwise by a non-zero index, and
    /// index 0 or an unknown index is the primary display. `None` when a saved id names no
    /// connected display.
    #[must_use]
    pub fn select_monitor(monitors: &[MonitorInfo], index: i32, id: &str) -> Option<usize> {
        if id.is_empty() {
            return monitors
                .iter()
                .position(|m| index != 0 && m.index == index)
                .or_else(|| monitors.iter().position(|m| m.primary))
                .or((!monitors.is_empty()).then_some(0));
        }
        monitors.iter().position(|m| m.id.eq_ignore_ascii_case(id))
    }

    /// The candidate equal to `saved`, compared ignoring ASCII case when `ignore_case`.
    #[must_use]
    pub fn matched<'a>(
        saved: &str,
        candidates: impl IntoIterator<Item = &'a str>,
        ignore_case: bool,
    ) -> Option<&'a str> {
        candidates.into_iter().find(|candidate| {
            if ignore_case {
                candidate.eq_ignore_ascii_case(saved)
            } else {
                *candidate == saved
            }
        })
    }

    /// Whether a non-empty saved id is absent from `candidates`. An empty saved id is the default
    /// option, so it is never missing.
    #[must_use]
    pub fn is_missing<'a>(
        saved: &str,
        candidates: impl IntoIterator<Item = &'a str>,
        ignore_case: bool,
    ) -> bool {
        !saved.is_empty() && matched(saved, candidates, ignore_case).is_none()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn monitor(index: i32, id: &str) -> MonitorInfo {
            MonitorInfo {
                index,
                id: id.to_owned(),
                primary: index == 0,
                width: 1920,
                height: 1080,
            }
        }

        #[test]
        fn monitor_value_round_trips_an_id_containing_the_separator() {
            let value = monitor_value(2, r"\\?\DISPLAY#GSM|5B09");
            assert_eq!(
                parse_monitor_value(&value),
                Some((2, r"\\?\DISPLAY#GSM|5B09"))
            );
        }

        #[test]
        fn monitor_value_rejects_a_malformed_index() {
            assert_eq!(parse_monitor_value("x|id"), None);
            assert_eq!(parse_monitor_value("no separator"), None);
        }

        #[test]
        fn saved_id_selects_its_display_ignoring_case() {
            let monitors = [monitor(0, r"\\.\DISPLAY1"), monitor(1, r"\\.\DISPLAY2")];
            assert_eq!(select_monitor(&monitors, 0, r"\\.\display2"), Some(1));
        }

        #[test]
        fn disconnected_saved_id_selects_nothing() {
            let monitors = [monitor(0, "a")];
            assert_eq!(select_monitor(&monitors, 0, "gone"), None);
        }

        #[test]
        fn empty_id_selects_by_index_then_falls_back_to_the_primary_display() {
            let monitors = [monitor(0, "a"), monitor(1, "b")];
            assert_eq!(select_monitor(&monitors, 1, ""), Some(1));
            assert_eq!(select_monitor(&monitors, 7, ""), Some(0));
            assert_eq!(select_monitor(&[], 0, ""), None);
            // The notch puts index 0 without an id (and an unplugged index) on the primary display,
            // which is not always the first one enumerated.
            let mut monitors = [monitor(0, "a"), monitor(1, "b")];
            monitors[0].primary = false;
            monitors[1].primary = true;
            assert_eq!(select_monitor(&monitors, 0, ""), Some(1));
            assert_eq!(select_monitor(&monitors, 7, ""), Some(1));
        }

        #[test]
        fn only_a_nonempty_unmatched_saved_id_is_missing() {
            assert!(!is_missing("", ["a"], false));
            assert!(is_missing("b", ["a"], false));
            assert!(!is_missing(
                "__auto_bluetooth__",
                ["__auto_bluetooth__"],
                false
            ));
        }

        #[test]
        fn battery_ids_match_ignoring_case_and_keep_the_canonical_spelling() {
            assert!(!is_missing(
                "__AUTO_BLUETOOTH__",
                ["__auto_bluetooth__"],
                true
            ));
            assert!(is_missing(
                "__AUTO_BLUETOOTH__",
                ["__auto_bluetooth__"],
                false
            ));
            assert_eq!(
                matched("__AUTO_BLUETOOTH__", ["", "__auto_bluetooth__"], true),
                Some("__auto_bluetooth__")
            );
        }
    }
}
