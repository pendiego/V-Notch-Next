//! Brightness of the DDC/CI external monitors through `dxva2` (`GetPhysicalMonitorsFromHMONITOR` and
//! `Get`/`SetMonitorBrightness`). Laptop panels without DDC/CI do not appear here.
//!
//! A display is addressed by its position in the enumeration, which `list` and `set` share, so a key taken from the
//! last snapshot names the same monitor when the set runs.

#[cfg(windows)]
use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, DestroyPhysicalMonitors, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, QDC_ONLY_ACTIVE_PATHS,
    QueryDisplayConfig, SetMonitorBrightness,
};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LPARAM, RECT, TRUE};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
#[cfg(windows)]
use windows_sys::core::BOOL;

/// One external monitor as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    /// Stable key for [`set`]: the monitor's position in the enumeration.
    pub key: String,
    /// The monitor's friendly name from Windows (the EDID model name when it has one), or the driver's description
    /// when Windows names no single monitor for it.
    pub name: String,
    /// Brightness in percent of its own range, or `None` when the monitor does not report one.
    pub percent: Option<u8>,
}

/// Brightness in percent (`0..=100`, rounded) of a raw reading in the monitor's `min..=max` range.
#[must_use]
pub fn percent_of(min: u32, current: u32, max: u32) -> Option<u8> {
    if max <= min {
        return None;
    }
    let span = u64::from(max - min);
    let pos = u64::from(current.clamp(min, max) - min);
    u8::try_from((pos * 100 + span / 2) / span).ok()
}

/// The raw value of `percent` (clamped to `0..=100`) in the monitor's `min..=max` range.
#[must_use]
pub fn raw_of(min: u32, max: u32, percent: u8) -> u32 {
    if max <= min {
        return min;
    }
    let span = u64::from(max - min);
    let offset = (span * u64::from(percent.min(100)) + 50) / 100;
    min + u32::try_from(offset).unwrap_or(max - min)
}

/// The physical monitors of one display adapter and its GDI device name, released with
/// `DestroyPhysicalMonitors` on drop.
#[cfg(windows)]
struct Group {
    device: String,
    monitors: Vec<PHYSICAL_MONITOR>,
}

#[cfg(windows)]
impl Drop for Group {
    fn drop(&mut self) {
        if let Ok(count) = u32::try_from(self.monitors.len()) {
            // SAFETY: `self.monitors` holds the handles `GetPhysicalMonitorsFromHMONITOR` filled in for this group.
            unsafe { DestroyPhysicalMonitors(count, self.monitors.as_ptr()) };
        }
    }
}

/// Collects the monitor handles `EnumDisplayMonitors` reports into the `Vec` behind `data`.
#[cfg(windows)]
unsafe extern "system" fn collect(hmon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `&mut Vec<HMONITOR>` passed to `EnumDisplayMonitors` in `enumerate`, live for that call.
    let handles = unsafe { &mut *(data as *mut Vec<HMONITOR>) };
    handles.push(hmon);
    TRUE
}

/// The physical monitors behind every display, in enumeration order.
#[cfg(windows)]
fn enumerate() -> Vec<Group> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback only reads its `data` argument, which points at `handles` for the duration of the call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            std::ptr::from_mut(&mut handles) as LPARAM,
        );
    }
    handles.into_iter().filter_map(physical_group).collect()
}

/// The physical monitors behind `hmon`, or `None` when there are none or the query fails.
#[cfg(windows)]
fn physical_group(hmon: HMONITOR) -> Option<Group> {
    let mut count = 0u32;
    // SAFETY: `count` is a live local the call writes once.
    let ok = unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &raw mut count) };
    if ok == 0 || count == 0 {
        return None;
    }
    // SAFETY: an all-zero `PHYSICAL_MONITOR` is a null handle with an empty description, which the call overwrites.
    let mut monitors: Vec<PHYSICAL_MONITOR> =
        (0..count).map(|_| unsafe { std::mem::zeroed() }).collect();
    // SAFETY: `monitors` has room for `count` entries, as the call requires.
    let ok = unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, count, monitors.as_mut_ptr()) };
    (ok != 0).then_some(Group {
        device: gdi_device(hmon).unwrap_or_default(),
        monitors,
    })
}

/// The `\\.\DISPLAYn` GDI device name of `hmon`, or `None` when Windows refuses it.
#[cfg(windows)]
fn gdi_device(hmon: HMONITOR) -> Option<String> {
    // SAFETY: all zeros is valid until `cbSize` is set below.
    let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    info.monitorInfo.cbSize = u32::try_from(std::mem::size_of::<MONITORINFOEXW>()).ok()?;
    // SAFETY: `info` is a live MONITORINFOEXW with `cbSize` set; its first field is the MONITORINFO that is filled.
    (unsafe { GetMonitorInfoW(hmon, &raw mut info.monitorInfo) } != 0).then(|| wide(&info.szDevice))
}

/// Decodes UTF-16 up to its first NUL.
#[cfg(windows)]
fn wide(units: &[u16]) -> String {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// `(gdi device, monitor friendly name)` for every active display path; empty when Windows refuses the query.
#[cfg(windows)]
fn model_names() -> Vec<(String, String)> {
    let (mut paths, mut modes) = (0u32, 0u32);
    // SAFETY: both out-pointers are live locals.
    if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &raw mut paths, &raw mut modes) }
        != ERROR_SUCCESS
    {
        return Vec::new();
    }
    let mut path_buf =
        vec![DISPLAYCONFIG_PATH_INFO::default(); usize::try_from(paths).unwrap_or(0)];
    let mut mode_buf = vec![DISPLAYCONFIG_MODE_INFO::default(); usize::try_from(modes).unwrap_or(0)];
    // SAFETY: both buffers hold `paths` and `modes` elements, as the query above reported, and stay alive for the
    // call; the topology pointer must be null with QDC_ONLY_ACTIVE_PATHS.
    let ok = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut paths,
            path_buf.as_mut_ptr(),
            &raw mut modes,
            mode_buf.as_mut_ptr(),
            std::ptr::null_mut(),
        )
    };
    if ok != ERROR_SUCCESS {
        return Vec::new();
    }
    path_buf.truncate(usize::try_from(paths).unwrap_or(0));
    path_buf
        .iter()
        .filter_map(|path| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = u32::try_from(std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>()).ok()?;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = u32::try_from(std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>()).ok()?;
            target.header.adapterId = path.targetInfo.adapterId;
            target.header.id = path.targetInfo.id;
            // SAFETY: both headers describe live structs of the sizes the calls expect.
            let (source_ok, target_ok) = unsafe {
                (
                    DisplayConfigGetDeviceInfo(&raw mut source.header),
                    DisplayConfigGetDeviceInfo(&raw mut target.header),
                )
            };
            let name = wide(&target.monitorFriendlyDeviceName).trim().to_owned();
            (source_ok == 0 && target_ok == 0 && !name.is_empty())
                .then(|| (wide(&source.viewGdiDeviceName), name))
        })
        .collect()
}

/// The friendly name of the display on GDI device `device`, or `None` when zero or several active paths name it.
#[cfg_attr(not(windows), allow(dead_code))]
fn unique_model<'a>(models: &'a [(String, String)], device: &str) -> Option<&'a str> {
    let mut found = models.iter().filter(|(gdi, _)| gdi == device);
    let first = found.next()?;
    found.next().is_none().then_some(first.1.as_str())
}

/// The driver's description of a monitor, up to its first NUL.
#[cfg(windows)]
fn description(monitor: &PHYSICAL_MONITOR) -> String {
    // Copied out first: the struct is packed, so its array cannot be borrowed.
    let units = monitor.szPhysicalMonitorDescription;
    wide(&units)
}

/// The raw `(min, current, max)` brightness of one monitor, or `None` when it does not answer.
#[cfg(windows)]
fn read(monitor: &PHYSICAL_MONITOR) -> Option<(u32, u32, u32)> {
    let (mut min, mut current, mut max) = (0u32, 0u32, 0u32);
    // SAFETY: the handle comes from a live `Group`, and the three out-pointers are live locals.
    let ok = unsafe {
        GetMonitorBrightness(
            monitor.hPhysicalMonitor,
            &raw mut min,
            &raw mut current,
            &raw mut max,
        )
    };
    (ok != 0).then_some((min, current, max))
}

/// Linux has no DDC/CI path, so no external monitor is listed.
#[cfg(not(windows))]
#[must_use]
pub fn list() -> Vec<Display> {
    Vec::new()
}

/// Every external monitor that answers DDC/CI, in enumeration order.
#[cfg(windows)]
#[must_use]
pub fn list() -> Vec<Display> {
    let groups = enumerate();
    let models = model_names();
    let mut displays = Vec::new();
    for group in &groups {
        let single = group.monitors.len() == 1;
        for monitor in &group.monitors {
            let model = single.then(|| unique_model(&models, &group.device)).flatten();
            displays.push(Display {
                key: displays.len().to_string(),
                name: model.map_or_else(|| description(monitor), str::to_owned),
                percent: read(monitor)
                    .and_then(|(min, current, max)| percent_of(min, current, max)),
            });
        }
    }
    displays
}

/// Linux has no DDC/CI path, so no monitor can be set.
///
/// # Errors
/// Always fails on this platform.
#[cfg(not(windows))]
pub fn set(_key: &str, _percent: u8) -> Result<(), String> {
    Err("unsupported on this platform".to_owned())
}

/// Sets the monitor `key` (from [`list`]) to `percent` of its range.
///
/// # Errors
/// Returns a message when the key names no monitor now, or the monitor refuses the write.
#[cfg(windows)]
pub fn set(key: &str, percent: u8) -> Result<(), String> {
    let index: usize = key
        .parse()
        .map_err(|_| format!("bad brightness key {key}"))?;
    let groups = enumerate();
    let monitor = groups
        .iter()
        .flat_map(|group| group.monitors.iter())
        .nth(index)
        .ok_or_else(|| format!("no monitor {key}"))?;
    let (min, _, max) =
        read(monitor).ok_or_else(|| "monitor does not report brightness".to_owned())?;
    // SAFETY: the handle belongs to `groups`, which lives until this call returns.
    let ok = unsafe { SetMonitorBrightness(monitor.hPhysicalMonitor, raw_of(min, max, percent)) };
    if ok == 0 {
        return Err("monitor refused the brightness write".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{percent_of, raw_of};

    #[test]
    fn percent_maps_range_ends_and_middle() {
        assert_eq!(percent_of(0, 0, 100), Some(0));
        assert_eq!(percent_of(0, 50, 100), Some(50));
        assert_eq!(percent_of(0, 100, 100), Some(100));
        assert_eq!(percent_of(10, 10, 110), Some(0));
        assert_eq!(percent_of(10, 60, 110), Some(50));
    }

    #[test]
    fn percent_clamps_out_of_range_readings_and_rejects_empty_range() {
        assert_eq!(percent_of(0, 250, 100), Some(100));
        assert_eq!(percent_of(20, 5, 100), Some(0));
        assert_eq!(percent_of(50, 50, 50), None);
        assert_eq!(percent_of(60, 50, 50), None);
    }

    #[test]
    fn percent_rounds_to_nearest() {
        assert_eq!(percent_of(0, 1, 3), Some(33));
        assert_eq!(percent_of(0, 2, 3), Some(67));
    }

    #[test]
    fn raw_maps_percent_into_range() {
        assert_eq!(raw_of(0, 100, 0), 0);
        assert_eq!(raw_of(0, 100, 50), 50);
        assert_eq!(raw_of(10, 110, 50), 60);
        assert_eq!(raw_of(10, 110, 100), 110);
        assert_eq!(raw_of(10, 110, 250), 110);
    }

    #[test]
    fn raw_round_trips_through_percent() {
        for percent in 0..=100u8 {
            let raw = raw_of(5, 205, percent);
            assert_eq!(percent_of(5, raw, 205), Some(percent));
        }
    }

    #[test]
    fn raw_of_degenerate_range_returns_min() {
        assert_eq!(raw_of(7, 7, 80), 7);
    }

    #[cfg(windows)]
    #[test]
    fn unique_model_needs_exactly_one_path() {
        let models = [
            (r"\\.\DISPLAY1".to_owned(), "LG".to_owned()),
            (r"\\.\DISPLAY2".to_owned(), "DELL".to_owned()),
        ];
        assert_eq!(super::unique_model(&models, r"\\.\DISPLAY2"), Some("DELL"));
        let cloned = [
            (r"\\.\DISPLAY1".to_owned(), "LG".to_owned()),
            (r"\\.\DISPLAY1".to_owned(), "DELL".to_owned()),
        ];
        assert_eq!(super::unique_model(&cloned, r"\\.\DISPLAY1"), None);
        assert_eq!(super::unique_model(&models, r"\\.\DISPLAY9"), None);
    }
}
