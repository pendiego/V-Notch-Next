//! Brightness of the DDC/CI external monitors through `dxva2` (`GetPhysicalMonitorsFromHMONITOR` and
//! `Get`/`SetMonitorBrightness`). Laptop panels without DDC/CI do not appear here.
//!
//! A display is addressed by its position in the enumeration, which `list` and `set` share, so a key taken from the
//! last snapshot names the same monitor when the set runs.

#[cfg(windows)]
use windows_sys::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{LPARAM, RECT, TRUE};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
#[cfg(windows)]
use windows_sys::core::BOOL;

/// One external monitor as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    /// Stable key for [`set`]: the monitor's position in the enumeration.
    pub key: String,
    /// The monitor's description from the driver.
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

/// The physical monitors of one display adapter, released with `DestroyPhysicalMonitors` on drop.
#[cfg(windows)]
struct Group(Vec<PHYSICAL_MONITOR>);

#[cfg(windows)]
impl Drop for Group {
    fn drop(&mut self) {
        if let Ok(count) = u32::try_from(self.0.len()) {
            // SAFETY: `self.0` holds the handles `GetPhysicalMonitorsFromHMONITOR` filled in for this group.
            unsafe { DestroyPhysicalMonitors(count, self.0.as_ptr()) };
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
    (ok != 0).then_some(Group(monitors))
}

/// The driver's description of a monitor, up to its first NUL.
#[cfg(windows)]
fn description(monitor: &PHYSICAL_MONITOR) -> String {
    // Copied out first: the struct is packed, so its array cannot be borrowed.
    let units = monitor.szPhysicalMonitorDescription;
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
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
    groups
        .iter()
        .flat_map(|group| group.0.iter())
        .enumerate()
        .map(|(index, monitor)| Display {
            key: index.to_string(),
            name: description(monitor),
            percent: read(monitor).and_then(|(min, current, max)| percent_of(min, current, max)),
        })
        .collect()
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
        .flat_map(|group| group.0.iter())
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
}
