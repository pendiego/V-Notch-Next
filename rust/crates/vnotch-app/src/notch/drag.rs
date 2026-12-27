//! Moving the notch window with the mouse, and the spot it is saved at.
//!
//! Follows C# `MainWindow.Gestures.cs` (`BeginNotchDrag`, `UpdateNotchDrag`, `NotchWrapper_MouseLeftButtonUp`) and
//! `OverlayWindowController.PositionOnScreen` / `SetCustomOrigin`: a press on the notch that moves more than 3 DIPs
//! drags the window while `AllowNotchDragging` is on. The release stores `CustomNotchPosition` (a fraction of the
//! display under the notch, with that display's `MonitorIndex` and `MonitorDeviceId`), and placement puts the notch
//! back there.

#[cfg(windows)]
use std::mem::{size_of, zeroed};
#[cfg(windows)]
use std::ptr::null_mut;

#[cfg(not(windows))]
use super::{POINT, RECT};
#[cfg(windows)]
use vnotch_core::platform::geometry::PointI32;
use vnotch_core::platform::geometry::{NotchPosition as Fraction, RectI32};
#[cfg(windows)]
use vnotch_core::settings::model::NotchPosition;
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use vnotch_rust::sys::m04::desktop_probe::monitor_get_device_id_utf8;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, TRUE};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFOEXW,
    MonitorFromWindow,
};
#[cfg(windows)]
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY};
#[cfg(windows)]
use windows_sys::core::BOOL;

#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::settings_ui::live;

/// A display: its enumeration index and stable id (`MonitorIndex` and `MonitorDeviceId`), whether it is the primary
/// one, and its bounds and DPI.
#[derive(Clone)]
#[cfg(windows)]
struct Display {
    index: i32,
    id: String,
    primary: bool,
    rect: RECT,
    dpi: u32,
}

/// Every display, in enumeration order.
#[cfg(windows)]
fn displays() -> Vec<Display> {
    let mut found: Vec<Display> = Vec::new();
    // SAFETY: `found` outlives the call, and `on_monitor` reads it through `data` only while `EnumDisplayMonitors` runs.
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(on_monitor),
            (&raw mut found) as LPARAM,
        );
    }
    found
}

/// `EnumDisplayMonitors` callback that appends each display to the `Vec<Display>` behind `data`.
///
/// # Safety
/// `data` must be the `*mut Vec<Display>` that [`displays`] passed to `EnumDisplayMonitors`.
#[cfg(windows)]
unsafe extern "system" fn on_monitor(
    monitor: HMONITOR,
    _dc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the `&mut Vec<Display>` from `displays`, which outlives this call.
    let found = unsafe { &mut *(data as *mut Vec<Display>) };
    if let Some(info) = monitor_info(monitor) {
        let position = found.len();
        found.push(display_from(monitor, &info, position));
    }
    TRUE
}

/// The monitor's info with its device name, or `None` when Windows refuses it.
#[cfg(windows)]
fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFOEXW> {
    // SAFETY: all zeros is valid until `cbSize` is set below.
    let mut info: MONITORINFOEXW = unsafe { zeroed() };
    info.monitorInfo.cbSize = u32::try_from(size_of::<MONITORINFOEXW>()).ok()?;
    // SAFETY: `info` is a live MONITORINFOEXW with `cbSize` set; its first field is the MONITORINFO that is filled.
    (unsafe { GetMonitorInfoW(monitor, &raw mut info.monitorInfo) } != 0).then_some(info)
}

/// The [`Display`] of `monitor` at enumeration position `position`.
#[cfg(windows)]
fn display_from(monitor: HMONITOR, info: &MONITORINFOEXW, position: usize) -> Display {
    let mut dpi_x: u32 = 96;
    let mut dpi_y: u32 = 96;
    // SAFETY: both out-pointers are live locals.
    unsafe {
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y);
    }
    let len = info
        .szDevice
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(info.szDevice.len());
    let device = String::from_utf16_lossy(&info.szDevice[..len]);
    Display {
        index: i32::try_from(position).unwrap_or(i32::MAX),
        id: monitor_id(&device),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        rect: info.monitorInfo.rcMonitor,
        dpi: dpi_x.max(96),
    }
}

/// The stable id of a display; its device name when Windows reports none (as the Devices page saves it).
#[cfg(windows)]
fn monitor_id(device: &str) -> String {
    let id = monitor_get_device_id_utf8(device);
    if id.is_empty() { device.to_owned() } else { id }
}

#[cfg(windows)]
fn contains(rect: &RECT, point: PointI32) -> bool {
    (rect.left..rect.right).contains(&point.x) && (rect.top..rect.bottom).contains(&point.y)
}

fn screen_rect(rect: &RECT) -> RectI32 {
    RectI32 {
        left: rect.left,
        top: rect.top,
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
    }
}

/// The cursor in screen pixels.
#[cfg(windows)]
pub(crate) fn cursor() -> Option<POINT> {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: `point` is a live out-parameter.
    (unsafe { GetCursorPos(&raw mut point) } != 0).then_some(point)
}

/// The display of the saved monitor choice (`MonitorDeviceId`, else `MonitorIndex`), or `None` for the primary
/// display: when nothing is chosen, or the chosen display is not connected.
#[cfg(windows)]
pub(crate) fn placement_display(cfg: &NotchSettings) -> Option<(RECT, u32)> {
    let all = displays();
    chosen_display(&all, cfg.monitor_index, &cfg.monitor_device_id).map(|d| (d.rect, d.dpi))
}

/// The bounds and DPI of the display `hwnd` is on, or `None` when it is on none.
#[cfg(windows)]
pub(crate) fn display_under(hwnd: HWND) -> Option<(RECT, u32)> {
    // SAFETY: a plain query; a stale handle yields a null monitor.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) };
    if monitor.is_null() {
        return None;
    }
    let display = display_from(monitor, &monitor_info(monitor)?, 0);
    Some((display.rect, display.dpi))
}

/// The display a saved choice names: by id when one is saved, else by index. Index 0 without an id is the default
/// choice, which is the primary display, so it names none.
#[cfg(windows)]
fn chosen_display<'a>(all: &'a [Display], index: i32, saved_id: &str) -> Option<&'a Display> {
    if saved_id.is_empty() {
        return all.iter().find(|d| index != 0 && d.index == index);
    }
    all.iter().find(|d| d.id.eq_ignore_ascii_case(saved_id))
}

/// The display a saved spot resolves on: its bounds, DPI scale and the notch size in DIPs.
#[derive(Clone, Copy)]
pub(crate) struct SpotFrame {
    pub(crate) bounds: RECT,
    pub(crate) scale: f64,
    pub(crate) notch: (f64, f64),
}

/// Top-left of the window for the saved spot on `frame`: the notch's anchor point, with the window centred on it
/// (C# `SetCustomOrigin`). `None` without a saved spot.
pub(crate) fn custom_origin(
    cfg: &NotchSettings,
    frame: SpotFrame,
    window_width: i32,
) -> Option<(i32, i32)> {
    let saved = cfg.custom_notch_position.as_ref()?;
    let to_px = |dip: f64| (dip * frame.scale).ceil() as i32;
    let spot = Fraction {
        x_fraction: saved.x_fraction,
        y_fraction: saved.y_fraction,
    };
    let anchor = spot
        .resolve(
            screen_rect(&frame.bounds),
            to_px(frame.notch.0),
            to_px(frame.notch.1),
        )
        .ok()?;
    Some((anchor.x - window_width / 2, anchor.y))
}

/// Stores the spot of a window `width` pixels wide left at (`left`, `top`) as the custom position, on the display
/// under the notch's anchor (the primary one when none is).
#[cfg(windows)]
pub(crate) fn store_spot(left: i32, top: i32, width: i32) {
    let anchor = PointI32 {
        x: left + width / 2,
        y: top,
    };
    let all = displays();
    let under = all
        .iter()
        .find(|display| contains(&display.rect, anchor))
        .or_else(|| all.iter().find(|display| display.primary));
    if let Some(display) = under {
        let fraction = Fraction::from_anchor(screen_rect(&display.rect), anchor);
        let spot = NotchPosition {
            x_fraction: fraction.x_fraction,
            y_fraction: fraction.y_fraction,
        };
        save(spot, display);
    }
}

/// Stores `spot` on `display` as the custom position, with that display as the monitor, and writes the settings
/// (C# `StoreNotchPosition`).
#[cfg(windows)]
fn save(spot: NotchPosition, display: &Display) {
    let result = live::apply_change(|s| {
        s.custom_notch_position = Some(spot.clone());
        s.monitor_index = display.index;
        s.monitor_device_id.clone_from(&display.id);
    });
    if let Err(e) = result {
        log::error("NOTCH", &e);
    }
}

/// Pointer position in screen coordinates; this platform has no pointer probe yet.
#[cfg(not(windows))]
pub(crate) fn cursor() -> Option<POINT> {
    None
}

/// Display rect and DPI under the notch; this platform has no monitor probe yet.
#[cfg(not(windows))]
pub(crate) fn placement_display(_cfg: &NotchSettings) -> Option<(RECT, u32)> {
    None
}

/// Custom-position store is Windows-only until the Linux placement backend exists.
#[cfg(not(windows))]
pub(crate) fn store_spot(_left: i32, _top: i32, _width: i32) {}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn display(index: i32, id: &str) -> Display {
        Display {
            index,
            id: id.to_owned(),
            primary: index == 0,
            rect: RECT {
                left: index * 1920,
                top: 0,
                right: (index + 1) * 1920,
                bottom: 1080,
            },
            dpi: 96,
        }
    }

    #[test]
    fn saved_id_picks_its_display_ignoring_case() {
        let all = [display(0, "A"), display(1, r"\\?\DISPLAY#GSM")];
        let found = chosen_display(&all, 0, r"\\?\display#gsm").expect("connected display");
        assert_eq!(found.index, 1);
    }

    #[test]
    fn unplugged_saved_display_falls_back_to_primary() {
        let all = [display(0, "A")];
        assert!(chosen_display(&all, 1, "gone").is_none());
    }

    #[test]
    fn default_choice_stays_on_primary_and_legacy_index_is_honoured() {
        let all = [display(0, "A"), display(1, "B")];
        assert!(chosen_display(&all, 0, "").is_none());
        assert_eq!(chosen_display(&all, 1, "").map(|d| d.index), Some(1));
        assert!(chosen_display(&all, 5, "").is_none());
    }
}
