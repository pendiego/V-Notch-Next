//! Auto-hide of the notch. It hides while a fullscreen window covers its monitor (C#
//! `FullscreenAutoHideController`) and while it sits empty and idle (C# `IdleAutoHideController`), and it
//! shows again when that ends or the pointer reaches the reveal zone. Screen-capture tools freeze both
//! (C# `ScreenCaptureActivity`); an open Clipboard page keeps fullscreen hiding off (C# `isAutoHideSuppressed`).

use std::cell::{Cell, RefCell};
#[cfg(windows)]
use std::path::Path;

use vnotch_core::platform::{FullscreenAutoHideState, FullscreenType, IdleAutoHideState};
#[cfg(windows)]
use vnotch_core::platform::{
    FullscreenEvalParams, FullscreenHidePolicy, IdleHideStepFlags, NotchView,
};
use vnotch_core::privacy::indicator::ScreenCaptureActivityGate;
#[cfg(windows)]
use vnotch_core::privacy::indicator::{is_capture_overlay, is_capture_process_name};
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use vnotch_rust::sys::m04::desktop_probe::{
    fullscreen_classify_for_hwnd, fullscreen_detect_type, fullscreen_get_window_monitor,
};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, HWND, POINT};
#[cfg(windows)]
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, KillTimer, SW_HIDE,
    SW_SHOWNOACTIVATE, SetTimer, ShowWindow, WindowFromPoint,
};
#[cfg(not(windows))]
use super::HWND;

#[cfg(windows)]
use super::{State, TIMER_FULLSCREEN, TIMER_IDLE, request_frame, set_expanded, state_ref};
#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::settings_ui::live;

/// Fullscreen poll period, in ms (C# `FullscreenAutoHideController.PollIntervalMs`).
#[cfg(windows)]
const FULLSCREEN_POLL_MS: u32 = 300;
/// Idle poll period, in ms (C# `IdleAutoHideController.IdleHidePollIntervalMs`).
#[cfg(windows)]
const IDLE_POLL_MS: u32 = 100;
/// Longest class name read from a window.
#[cfg(windows)]
const CLASS_CAP: usize = 128;
/// Longest executable path read from a process.
#[cfg(windows)]
const PATH_CAP: usize = 512;

/// The auto-hide state that the timers keep between ticks.
#[derive(Default)]
pub struct AutoHide {
    /// Fullscreen hide state, with its check throttle and cooldown.
    fullscreen: RefCell<FullscreenAutoHideState>,
    /// Idle hide countdown.
    idle: Cell<IdleAutoHideState>,
    /// Capture-tool handoff: input stays frozen for a moment after the tool lets go.
    capture: Cell<ScreenCaptureActivityGate>,
}

/// Whether the notch should be on screen: shown by the user and not hidden by fullscreen or idle.
#[cfg(windows)]
fn wanted_shown(st: &State) -> bool {
    st.visible.get() && !st.auto.fullscreen.borrow().hidden && !st.auto.idle.get().hidden
}

/// Shows or hides the window to match [`wanted_shown`]; hiding collapses an open notch first (C#
/// `CollapseAll` on the fullscreen hide).
///
/// # Safety
/// `hwnd` must be the live notch window and `st` its state, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn apply_visibility(hwnd: HWND, st: &State) {
    let want = wanted_shown(st);
    if st.shown.replace(want) == want {
        return;
    }
    if !want && st.rt.borrow().is_expanded() {
        // SAFETY: forwarded caller contract.
        unsafe { set_expanded(hwnd, false) };
    }
    // SAFETY: the window is live.
    unsafe { ShowWindow(hwnd, if want { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
    log::info("NOTCH", &format!("visible={want}"));
    if want {
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    }
}

/// Monotonic milliseconds, as the auto-hide state machines take them.
#[cfg(windows)]
fn now_ms() -> i64 {
    // SAFETY: a plain monotonic clock read.
    let ms = unsafe { GetTickCount64() };
    i64::try_from(ms).unwrap_or(i64::MAX)
}

/// The fullscreen class of the foreground window on the notch's monitor (C# `FullscreenDetector`).
#[cfg(windows)]
pub(crate) fn foreground_kind(notch: HWND) -> FullscreenType {
    // SAFETY: a plain query for the foreground window handle.
    let fg = unsafe { GetForegroundWindow() };
    let monitor = fullscreen_get_window_monitor(notch as isize);
    fullscreen_classify_for_hwnd(fg as isize, notch as isize, monitor)
}

/// Evaluates the fullscreen hide (C# `FullscreenAutoHideController.Evaluate`); `force` skips the throttle.
///
/// # Safety
/// `hwnd` must be the live notch window and `st` its state, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn fullscreen_tick(hwnd: HWND, st: &State, force: bool) {
    let cfg = live::current();
    let policy = FullscreenHidePolicy {
        hide_on_exclusive: cfg.hide_on_exclusive_fullscreen,
        hide_on_windowed: cfg.hide_on_windowed_fullscreen,
    };
    let now = now_ms();
    let kind = if policy.hide_on_exclusive || policy.hide_on_windowed {
        foreground_kind(hwnd)
    } else {
        FullscreenType::None
    };
    let out = st
        .auto
        .fullscreen
        .borrow_mut()
        .evaluate(FullscreenEvalParams {
            fullscreen_type: kind,
            policy,
            suppressed: st.shell.view() == NotchView::Secondary,
            frozen: capture_protected(st, now),
            force,
            caller_hidden_override: None,
            now_ms: now,
        });
    if out.changed {
        // SAFETY: forwarded caller contract.
        unsafe { apply_visibility(hwnd, st) };
    }
}

/// Whether the notch is empty and idle: collapsed, with nothing playing, timing or on a banner (C#
/// `IsNotchEmptyAndIdle`, without the pointer, which the caller checks).
#[cfg(windows)]
fn is_empty(st: &State) -> bool {
    let rt = st.rt.borrow();
    let now = rt.now_ms();
    !rt.is_expanded()
        && !rt.animating()
        && !st.shell.greeting_active(now)
        && !st.shell.banner_open()
        && !st.shell.completion_visual_active()
        && !st.shell.media_playing()
        && !st.shell.timer_running()
}

/// Whether the pointer is over the collapsed notch or in the strip between the screen top and it (C#
/// `IsPointInIdleRevealZone`).
#[cfg(windows)]
fn pointer_in_reveal_zone(st: &State) -> bool {
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: `cursor` is a valid out-pointer.
    unsafe { GetCursorPos(&raw mut cursor) };
    let rt = st.rt.borrow();
    let metrics = st.metrics.get();
    let (width, height) = rt.shape_px(&metrics);
    let (ox, oy) = rt.offset_px(&metrics);
    let left = f64::from(rt.window_left) + (f64::from(rt.window_width) - width) / 2.0 + ox;
    let top = f64::from(rt.window_top);
    let bottom = top + metrics.top_offset_dip() * rt.scale + oy + height;
    let (x, y) = (f64::from(cursor.x), f64::from(cursor.y));
    (left..=left + width).contains(&x) && (top..=bottom).contains(&y)
}

/// Advances the idle hide (C# `IdleAutoHideController.EvaluateIdleState`): the notch hides once it has been
/// empty and idle for `idle_auto_hide_delay`, and shows as soon as the pointer reaches the reveal zone.
///
/// # Safety
/// `hwnd` must be the live notch window and `st` its state, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn idle_tick(hwnd: HWND, st: &State) {
    let cfg = live::current();
    let now = now_ms();
    let frozen = capture_protected(st, now);
    let empty = !frozen && !pointer_in_reveal_zone(st) && is_empty(st);
    let mut idle = st.auto.idle.get();
    let out = idle.step(
        i64::from(cfg.idle_auto_hide_delay),
        now,
        IdleHideStepFlags {
            enabled: cfg.enable_idle_auto_hide,
            frozen,
            empty_and_idle: empty,
            caller_hidden_override: None,
        },
    );
    st.auto.idle.set(idle);
    if out.changed {
        // SAFETY: forwarded caller contract.
        unsafe { apply_visibility(hwnd, st) };
    }
}

/// Starts or stops the auto-hide timers for the live settings and re-evaluates both (C# `ApplySettings`).
///
/// # Safety
/// `hwnd` must be the live notch window and `st` its state, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn sync(hwnd: HWND, st: &State) {
    let cfg = live::current();
    let fullscreen = fullscreen_wanted(&cfg);
    // SAFETY: arms or kills our own timers on the live window.
    unsafe {
        set_timer(hwnd, TIMER_FULLSCREEN, FULLSCREEN_POLL_MS, fullscreen);
        set_timer(hwnd, TIMER_IDLE, IDLE_POLL_MS, cfg.enable_idle_auto_hide);
    }
    // SAFETY: forwarded caller contract.
    unsafe {
        fullscreen_tick(hwnd, st, true);
        idle_tick(hwnd, st);
    }
}

/// Arms the timer `id` every `period` ms, or kills it.
///
/// # Safety
/// `hwnd` must be a live window on the calling UI thread.
#[cfg(windows)]
unsafe fn set_timer(hwnd: HWND, id: usize, period: u32, on: bool) {
    // SAFETY: forwarded caller contract.
    unsafe {
        if on {
            SetTimer(hwnd, id, period, None);
        } else {
            KillTimer(hwnd, id);
        }
    }
}

/// The fullscreen poll timer (`WM_TIMER`).
///
/// # Safety
/// `hwnd` must be the live notch window, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn on_fullscreen_timer(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    // SAFETY: forwarded caller contract.
    unsafe { fullscreen_tick(hwnd, st, false) };
}

/// The idle poll timer (`WM_TIMER`).
///
/// # Safety
/// `hwnd` must be the live notch window, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn on_idle_timer(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    // SAFETY: forwarded caller contract.
    unsafe { idle_tick(hwnd, st) };
}

/// Whether a screen-capture tool holds the foreground, the pointer or the capture keys, with the one-second
/// handoff after it lets go (C# `ScreenCaptureActivity.IsActive`).
#[cfg(windows)]
fn capture_protected(st: &State, now: i64) -> bool {
    let observed = capture_observed();
    let mut gate = st.auto.capture.get();
    let protected = gate.update(observed, now);
    st.auto.capture.set(gate);
    protected
}

/// Whether a screen-capture tool holds the foreground, the pointer or the capture keys right now, before the
/// handoff gate.
#[cfg(windows)]
pub(crate) fn capture_observed() -> bool {
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: plain queries; `cursor` is a valid out-pointer.
    let (fg, under) = unsafe {
        GetCursorPos(&raw mut cursor);
        (GetForegroundWindow(), WindowFromPoint(cursor))
    };
    capture_key_down() || capture_window(fg) || capture_window(under)
}

/// `PrintScreen`, or Win+Shift+S (C# `IsCaptureKeyDown`).
#[cfg(windows)]
fn capture_key_down() -> bool {
    let down = |vk: i32| -> bool {
        // SAFETY: a plain key-state query; the high bit is set while the key is down.
        unsafe { GetAsyncKeyState(vk) < 0 }
    };
    down(0x2C) || (down(0x10) && down(0x53) && (down(0x5B) || down(0x5C)))
}

/// Whether `hwnd` belongs to a screen-capture tool (C# `ScreenCaptureActivity.IsCaptureWindow`).
#[cfg(windows)]
fn capture_window(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let class = class_name(hwnd);
    if is_capture_overlay(&class, "", false) {
        return true;
    }
    let name = process_stem(hwnd);
    if !is_capture_process_name(&name) {
        return false;
    }
    let borderless = fullscreen_detect_type(hwnd as isize, 0, 0) == FullscreenType::Exclusive;
    is_capture_overlay(&class, &name, borderless)
}

/// The Win32 class name of `hwnd`, empty when it has none.
#[cfg(windows)]
fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; CLASS_CAP];
    let cap = i32::try_from(CLASS_CAP).unwrap_or(0);
    // SAFETY: `buf` holds `CLASS_CAP` UTF-16 units and the count passed is that capacity.
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), cap) };
    let count = usize::try_from(len).unwrap_or(0).min(CLASS_CAP);
    String::from_utf16_lossy(&buf[..count])
}

/// The executable file stem of the process that owns `hwnd` (`snippingtool` for `SnippingTool.exe`), or
/// empty when the process cannot be read.
#[cfg(windows)]
fn process_stem(hwnd: HWND) -> String {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out-pointer for the owning process id.
    unsafe { GetWindowThreadProcessId(hwnd, &raw mut pid) };
    // SAFETY: opens a process handle for a limited query; closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return String::new();
    }
    let mut buf = [0u16; PATH_CAP];
    let mut len = u32::try_from(PATH_CAP).unwrap_or(0);
    // SAFETY: `buf` holds `PATH_CAP` units and `len` carries that capacity in and the length out.
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &raw mut len) };
    // SAFETY: `process` is the handle opened above and is closed exactly once.
    unsafe { CloseHandle(process) };
    if ok == 0 {
        return String::new();
    }
    let count = usize::try_from(len).unwrap_or(0).min(PATH_CAP);
    let path = String::from_utf16_lossy(&buf[..count]);
    Path::new(&path)
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

/// Whether the auto-hide settings want the fullscreen timer.
#[must_use]
pub fn fullscreen_wanted(cfg: &NotchSettings) -> bool {
    cfg.hide_on_exclusive_fullscreen || cfg.hide_on_windowed_fullscreen
}

/// The foreground window's fullscreen class relative to `notch`; this platform has no probe yet.
#[cfg(not(windows))]
pub(crate) fn foreground_kind(_notch: HWND) -> FullscreenType {
    FullscreenType::None
}

/// Whether the screen-capture guard sees a capture tool; this platform has no capture probe yet.
#[cfg(not(windows))]
pub(crate) fn capture_observed() -> bool {
    false
}
