//! System notifications for the notch: the toast listener of `vnotch-ffi`, decoded for the banner card (C#
//! `AppNotificationService` and its `Icons` partial).
//!
//! The listener starts once and polls only while the Show system notifications setting is on. [`take`] hands the
//! banner the toasts accepted since the last tick, with their logos decoded and cropped.

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::{Arc, OnceLock};
#[cfg(windows)]
use std::thread;

#[cfg(windows)]
use vnotch_core::notify::{Pixels, crop_bounds};
#[cfg(windows)]
use vnotch_rust::sys::m05::notify::{MonitoredToast, NotificationMonitor, activate_app};

#[cfg(windows)]
use crate::app_icon::{self, RgbaIcon};
use crate::banner::AppNotice;
#[cfg(windows)]
use crate::log;

#[cfg(windows)]
static MONITOR: OnceLock<NotificationMonitor> = OnceLock::new();
#[cfg(windows)]
static STATUS_LOGGED: AtomicBool = AtomicBool::new(false);

/// Starts the toast listener once; it polls while `enabled`.
#[cfg(windows)]
pub fn start(enabled: bool) {
    MONITOR.get_or_init(|| NotificationMonitor::start(enabled));
}

#[cfg(windows)]
/// Starts or pauses polling when the Show system notifications setting changes.
pub fn set_enabled(enabled: bool) {
    if let Some(monitor) = MONITOR.get() {
        monitor.set_enabled(enabled);
    }
}

#[cfg(windows)]
/// The system notifications accepted since the last call, oldest first, followed by the recorder's notices. The
/// listener's first failure is logged once.
#[must_use]
pub fn take() -> Vec<AppNotice> {
    let mut notices = crate::recorder::take_notices();
    notices.extend(crate::speech::take_notices());
    let Some(monitor) = MONITOR.get() else {
        return notices;
    };
    if !STATUS_LOGGED.load(Ordering::Relaxed)
        && let Some(status) = monitor.status()
    {
        STATUS_LOGGED.store(true, Ordering::Relaxed);
        log::error(
            "NOTIFY",
            &format!("system notifications unavailable: {status}"),
        );
    }
    notices.extend(monitor.take_pending().into_iter().map(to_notice));
    notices
}

#[cfg(windows)]
/// Brings the app that sent a notification to the front, off the UI thread (C# `TryActivateApp`).
pub fn activate(app_id: String) {
    if app_id.is_empty() {
        return;
    }
    thread::spawn(move || {
        let _ = activate_app(&app_id);
    });
}

#[cfg(windows)]
fn to_notice(toast: MonitoredToast) -> AppNotice {
    let logo = toast
        .logo
        .as_deref()
        .and_then(decode_logo)
        .or_else(|| exe_icon(&toast.app_id))
        .map(Arc::new);
    AppNotice {
        app_id: toast.app_id,
        app_name: toast.accepted.app_name,
        title: toast.accepted.title,
        body: toast.accepted.body,
        logo,
        action: None,
    }
}

#[cfg(windows)]
/// The shell icon of the executable behind `app_id` (C# `TryResolveAppIcon` fallback), when it is a path.
fn exe_icon(app_id: &str) -> Option<RgbaIcon> {
    if !app_id.contains(['\\', '/']) {
        return None;
    }
    app_icon::extract(app_id).map(crop)
}

#[cfg(windows)]
/// Decodes an encoded logo into premultiplied BGRA, cropped to its opaque pixels (C# `NormalizeAppIcon`).
fn decode_logo(bytes: &[u8]) -> Option<RgbaIcon> {
    let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = rgba.dimensions();
    let mut bgra = Vec::with_capacity(rgba.as_raw().len());
    for pixel in rgba.pixels() {
        let [r, g, b, a] = pixel.0;
        let premultiply =
            |c: u8| u8::try_from((u16::from(c) * u16::from(a) + 127) / 255).unwrap_or(u8::MAX);
        bgra.extend_from_slice(&[premultiply(b), premultiply(g), premultiply(r), a]);
    }
    Some(crop(RgbaIcon {
        width,
        height,
        bgra,
    }))
}

#[cfg(windows)]
/// Trims `icon` to the bounds of its opaque pixels when those are smaller than the image.
fn crop(icon: RgbaIcon) -> RgbaIcon {
    let (width, height) = (icon.width as usize, icon.height as usize);
    let bounds = crop_bounds(&Pixels {
        bgra: &icon.bgra,
        width,
        height,
        stride: width * 4,
    });
    let Some(bounds) = bounds.filter(|b| b.should_crop) else {
        return icon;
    };
    let row = bounds.width * 4;
    let mut bgra = Vec::with_capacity(row * bounds.height);
    for y in bounds.y..bounds.y + bounds.height {
        let start = y * width * 4 + bounds.x * 4;
        bgra.extend_from_slice(&icon.bgra[start..start + row]);
    }
    RgbaIcon {
        width: bounds.width as u32,
        height: bounds.height as u32,
        bgra,
    }
}

/// System notifications need the Windows toast listener; on this platform only the recorder's notices arrive.
#[cfg(not(windows))]
pub fn start(_enabled: bool) {}

/// No toast listener on this platform; nothing to pause.
#[cfg(not(windows))]
pub fn set_enabled(_enabled: bool) {}

/// The recorder's notices, since no toast listener runs on this platform.
#[cfg(not(windows))]
#[must_use]
pub fn take() -> Vec<AppNotice> {
    let mut notices = crate::recorder::take_notices();
    notices.extend(crate::speech::take_notices());
    notices
}

/// No app activation on this platform.
#[cfg(not(windows))]
pub fn activate(_app_id: String) {}
