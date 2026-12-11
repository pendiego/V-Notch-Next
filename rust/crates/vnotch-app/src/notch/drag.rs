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

use vnotch_core::platform::geometry::{NotchPosition as Fraction, RectI32};
#[cfg(windows)]
use vnotch_core::platform::geometry::PointI32;
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use vnotch_core::settings::model::NotchPosition;
#[cfg(windows)]
use vnotch_rust::sys::m04::desktop_probe::monitor_get_device_id_utf8;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, TRUE};
#[cfg(not(windows))]
use super::{POINT, RECT};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, MONITORINFOF_PRIMARY, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
};
#[cfg(windows)]
use windows_sys::core::BOOL;

#[cfg(windows)]
use super::State;
#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::settings_ui::live;

/// A press on the notch that may still become a window drag.
#[derive(Clone, Copy)]
#[cfg(windows)]
pub(super) struct WindowDrag {
    /// Cursor position when the press began, in screen pixels.
    start: POINT,
    /// Window position when the press began, in screen pixels.
    origin: (i32, i32),
    /// Whether the window has moved past the drag threshold.
    moved: bool,
}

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
        id: monitor_get_device_id_utf8(&device),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        rect: info.monitorInfo.rcMonitor,
        dpi: dpi_x.max(96),
    }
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

/// The bounds and DPI of the display a custom spot lives on, when the spot is set and its display is connected.
/// `None` keeps placement on the primary display, as it is without a custom spot.
#[cfg(windows)]
pub(crate) fn placement_display(cfg: &NotchSettings) -> Option<(RECT, u32)> {
    cfg.custom_notch_position.as_ref()?;
    displays()
        .into_iter()
        .find(|display| display.id == cfg.monitor_device_id)
        .map(|display| (display.rect, display.dpi))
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

/// Starts a window drag at the cursor when `AllowNotchDragging` is on (C# `BeginNotchDrag`).
#[cfg(windows)]
pub(super) fn begin(st: &State) -> bool {
    if !live::current().allow_notch_dragging {
        return false;
    }
    let Some(start) = cursor() else {
        return false;
    };
    let rt = st.rt.borrow();
    st.window_drag.set(Some(WindowDrag {
        start,
        origin: (rt.window_left, rt.window_top),
        moved: false,
    }));
    true
}

/// Moves the window with the cursor once the press has passed 3 DIPs (C# `UpdateNotchDrag`). Returns whether a
/// window drag is in progress.
#[cfg(windows)]
pub(super) fn step(hwnd: HWND, st: &State) -> bool {
    let Some(mut drag) = st.window_drag.get() else {
        return false;
    };
    let Some(now) = cursor() else {
        return true;
    };
    let scale = st.rt.borrow().scale;
    let dx = now.x - drag.start.x;
    let dy = now.y - drag.start.y;
    let slop = 3.0 * scale;
    if !drag.moved && f64::from(dx).abs() <= slop && f64::from(dy).abs() <= slop {
        return true;
    }
    drag.moved = true;
    st.window_drag.set(Some(drag));
    let (left, top) = (drag.origin.0 + dx, drag.origin.1 + dy);
    // SAFETY: moves this window on its UI thread, leaving its size and z-order alone.
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            left,
            top,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    let mut rt = st.rt.borrow_mut();
    rt.window_left = left;
    rt.window_top = top;
    true
}

/// Ends the window drag at release or when capture is lost, and stores the spot the window was left at. Returns
/// whether the window moved, which makes the press a drag rather than a click (C# `NotchWrapper_MouseLeftButtonUp`).
#[cfg(windows)]
pub(super) fn finish(st: &State) -> bool {
    let Some(drag) = st.window_drag.take() else {
        return false;
    };
    // SAFETY: releases this window's own capture, taken when the press began.
    unsafe { ReleaseCapture() };
    if !drag.moved {
        return false;
    }
    let (left, top, width) = {
        let rt = st.rt.borrow();
        (rt.window_left, rt.window_top, rt.window_width)
    };
    store_spot(left, top, width);
    true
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
    let mut next = (*live::current()).clone();
    next.custom_notch_position = Some(spot);
    next.monitor_index = display.index;
    next.monitor_device_id.clone_from(&display.id);
    live::preview(&next);
    if let Err(e) = live::apply() {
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
