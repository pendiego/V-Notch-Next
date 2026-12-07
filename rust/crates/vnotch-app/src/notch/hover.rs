//! Hover expansion and collapse of the notch. The pointer edges come from the shared hover state; the
//! delays come from the settings. C# `QueueHoverExpand` expands after `HoverExpandDelay`, and
//! `NotchWrapper_MouseLeave` collapses after `HoverCollapseDelay`, unless `DisableMouseLeaveAutoClose`
//! is on, the notch is busy, or the Clipboard page is open.

use std::cell::Cell;

#[cfg(windows)]
use vnotch_core::platform::{HoverStepOutput, NotchView};
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, POINT};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, KillTimer, SetTimer};

#[cfg(windows)]
use super::pin;
#[cfg(windows)]
use super::{State, TIMER_HOVER, set_expanded, state_ref};
#[cfg(windows)]
use crate::settings_ui::live;

/// Hover poll period while the hover timer runs, in ms (C# `HoverService` responsive polling).
#[cfg(windows)]
const HOVER_POLL_MS: u32 = 50;

/// The pending expansion and collapse of the hover timers, and whether the timer runs.
#[derive(Default)]
pub struct HoverTiming {
    /// Monotonic time (ms) at which a hover past the edge expands the notch.
    expand_at: Cell<Option<f64>>,
    /// Monotonic time (ms) at which the notch collapses after the pointer left it.
    collapse_at: Cell<Option<f64>>,
    /// Whether the hover timer is armed.
    timer_on: Cell<bool>,
}

/// Whether the hover timer is needed: hover expansion, or collapse when the pointer leaves.
#[must_use]
pub fn wanted(cfg: &NotchSettings) -> bool {
    cfg.enable_hover_expand || !cfg.disable_mouse_leave_auto_close
}

/// Arms the hover timer when [`wanted`] says so, and disarms it otherwise.
///
/// # Safety
/// `hwnd` must be the live notch window and `st` its state, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn sync_timer(hwnd: HWND, st: &State) {
    let on = wanted(&live::current());
    if st.hover.timer_on.replace(on) == on {
        return;
    }
    // SAFETY: arms or kills our own timer on the live window.
    unsafe {
        if on {
            SetTimer(hwnd, TIMER_HOVER, HOVER_POLL_MS, None);
        } else {
            KillTimer(hwnd, TIMER_HOVER);
        }
    }
}

/// Feeds the pointer position to the hover state and returns its edges.
#[cfg(windows)]
fn step_pointer(st: &State) -> HoverStepOutput {
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: `cursor` is a valid out-pointer.
    unsafe {
        GetCursorPos(&raw mut cursor);
    }
    let metrics = st.metrics.get();
    let mut rt = st.rt.borrow_mut();
    let (width, height) = rt.shape_px(&metrics);
    let left = f64::from(rt.window_left) + (f64::from(rt.window_width) - width) / 2.0;
    let top = f64::from(rt.window_top) + metrics.top_offset_dip() * rt.scale;
    rt.hover.update_bounds((left, top, width, height));
    let now = rt.now_ms() as i64;
    rt.hover.step(f64::from(cursor.x), f64::from(cursor.y), now)
}

/// Whether the notch must not expand or collapse on the pointer now: hidden, or a banner or the greeting
/// or a timer completion is on screen (C# `QueueHoverExpand` and `IsCountdownCompletionVisualActive`).
#[cfg(windows)]
fn blocked(st: &State, now: f64) -> bool {
    !st.shown.get()
        || st.shell.banner_open()
        || st.shell.greeting_active(now)
        || st.shell.completion_visual_active()
}

/// Schedules the collapse the pointer leaving the notch asks for (C# `NotchWrapper_MouseLeave`).
#[cfg(windows)]
fn schedule_collapse(st: &State, cfg: &NotchSettings, now: f64) {
    if cfg.disable_mouse_leave_auto_close || pin::pinned() {
        return;
    }
    let rt = st.rt.borrow();
    if rt.is_expanded() && !rt.animating() && st.shell.view() != NotchView::Secondary {
        st.hover
            .collapse_at
            .set(Some(now + f64::from(cfg.hover_collapse_delay)));
    }
}

/// Fires the expansion and collapse whose time has come.
///
/// # Safety
/// `hwnd` must be the live notch window and `st` its state, called on its UI thread.
#[cfg(windows)]
unsafe fn fire_due(hwnd: HWND, st: &State, now: f64) {
    let blocked = blocked(st, now);
    if let Some(at) = st.hover.expand_at.get()
        && now >= at
    {
        st.hover.expand_at.set(None);
        let expanded = st.rt.borrow().is_expanded();
        if !blocked && !expanded {
            // SAFETY: forwarded caller contract.
            unsafe { set_expanded(hwnd, true) };
        }
    }
    if let Some(at) = st.hover.collapse_at.get()
        && now >= at
    {
        st.hover.collapse_at.set(None);
        let collapse = {
            let rt = st.rt.borrow();
            rt.is_expanded() && !rt.animating() && st.shell.view() != NotchView::Secondary
        };
        if collapse && !pin::pinned() {
            // SAFETY: forwarded caller contract.
            unsafe { set_expanded(hwnd, false) };
        }
    }
}

/// The hover timer: steps the pointer, schedules the delays the settings ask for, fires those that are
/// due, and re-arms itself.
///
/// # Safety
/// `hwnd` must be the live notch window, called on its UI thread.
#[cfg(windows)]
pub(super) unsafe fn tick(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    let cfg = live::current();
    let out = step_pointer(st);
    let now = st.rt.borrow().now_ms();
    if out.enter_edge {
        st.hover.collapse_at.set(None);
        if cfg.enable_hover_expand {
            st.hover
                .expand_at
                .set(Some(now + f64::from(cfg.hover_expand_delay)));
        }
    }
    if out.leave_edge {
        st.hover.expand_at.set(None);
        schedule_collapse(st, &cfg, now);
    }
    // SAFETY: forwarded caller contract.
    unsafe { fire_due(hwnd, st, now) };
    // SAFETY: re-arming our own timer on a live window.
    unsafe {
        SetTimer(hwnd, TIMER_HOVER, out.next_delay_ms.max(16) as u32, None);
    }
}
