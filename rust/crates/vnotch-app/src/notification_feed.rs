//! System notifications for the notch: the toast listener of `vnotch-ffi`, decoded for the banner card (C#
//! `AppNotificationService` and its `Icons` partial).
//!
//! The listener starts once and polls only while the Show system notifications setting is on. [`take`] hands the
//! banner the toasts accepted since the last tick, with their logos decoded and cropped.

#[cfg(windows)]
use std::collections::HashMap;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::{Arc, Mutex, OnceLock};
#[cfg(windows)]
use std::thread;
#[cfg(windows)]
use std::time::{Duration, Instant};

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
#[cfg(windows)]
static FAVICONS: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static FAVICON_CACHE: OnceLock<Mutex<HashMap<String, Favicon>>> = OnceLock::new();
#[cfg(windows)]
static HELD: OnceLock<Mutex<Vec<HeldToast>>> = OnceLock::new();
/// Longest a toast waits for its site's favicon before showing the browser logo.
#[cfg(windows)]
const HOLD_LIMIT: Duration = Duration::from_millis(2500);

#[cfg(windows)]
#[derive(Clone)]
enum Favicon {
    Pending,
    Ready(Option<Vec<u8>>),
}

#[cfg(windows)]
struct HeldToast {
    toast: MonitoredToast,
    origin: String,
    started: Instant,
}

/// Starts the toast listener once; it polls while `enabled`.
#[cfg(windows)]
pub fn start(enabled: bool) {
    MONITOR.get_or_init(|| NotificationMonitor::start(enabled, crate::notch::wake));
}

/// Turns the browser-notification favicon lookup on or off.
#[cfg(windows)]
pub fn set_favicons(enabled: bool) {
    FAVICONS.store(enabled, Ordering::Relaxed);
}

#[cfg(windows)]
/// Starts or pauses polling when the Show system notifications setting changes.
pub fn set_enabled(enabled: bool) {
    if let Some(monitor) = MONITOR.get() {
        monitor.set_enabled(enabled);
    }
}

#[cfg(windows)]
/// The voice-typing notices, then the system notifications accepted since the last call. The listener's first
/// failure is logged once.
#[must_use]
pub fn take() -> Vec<AppNotice> {
    let mut notices = crate::speech::take_notices();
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
    notices.extend(take_toasts(monitor.take_pending()));
    notices
}

#[cfg(windows)]
fn take_toasts(toasts: Vec<MonitoredToast>) -> Vec<AppNotice> {
    let mut notices = Vec::new();
    let held = HELD.get_or_init(|| Mutex::new(Vec::new()));
    for mut toast in toasts {
        if !FAVICONS.load(Ordering::Relaxed) {
            notices.push(to_notice(toast));
            continue;
        }
        let Some(origin) = toast.accepted.site.take() else {
            notices.push(to_notice(toast));
            continue;
        };
        let state = cache()
            .lock()
            .ok()
            .and_then(|map| map.get(&origin).cloned());
        if let Some(Favicon::Ready(bytes)) = state {
            notices.push(to_notice_with(toast, cached_logo(bytes)));
            continue;
        }
        if state.is_none() {
            start_fetch(&origin);
        }
        if let Ok(mut queue) = held.lock() {
            queue.push(HeldToast {
                toast,
                origin,
                started: Instant::now(),
            });
            // The fetch wakes the notch when it ends; a slow one must still give up on time.
            slint::Timer::single_shot(HOLD_LIMIT, crate::notch::wake);
        }
    }
    if let Ok(mut queue) = held.lock() {
        drain_held(&mut queue, &mut notices);
    }
    notices
}

#[cfg(windows)]
fn cache() -> &'static Mutex<HashMap<String, Favicon>> {
    FAVICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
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
    to_notice_with(toast, None)
}

#[cfg(windows)]
fn to_notice_with(toast: MonitoredToast, favicon: Option<RgbaIcon>) -> AppNotice {
    let logo = favicon
        .or_else(|| toast.logo.as_deref().and_then(decode_logo))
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
fn cached_logo(bytes: Option<Vec<u8>>) -> Option<RgbaIcon> {
    bytes.as_deref().and_then(decode_logo)
}

#[cfg(windows)]
fn start_fetch(origin: &str) {
    if let Ok(mut map) = cache().lock() {
        map.insert(origin.to_owned(), Favicon::Pending);
    }
    let origin = origin.to_owned();
    thread::spawn(move || {
        let result = match crate::media_favicon::fetch_outcome(&origin) {
            crate::media_favicon::FetchOutcome::Found(bytes) if decode_logo(&bytes).is_some() => {
                Favicon::Ready(Some(bytes))
            }
            crate::media_favicon::FetchOutcome::Found(_)
            | crate::media_favicon::FetchOutcome::Missing => Favicon::Ready(None),
            crate::media_favicon::FetchOutcome::Retry => {
                if let Ok(mut map) = cache().lock() {
                    map.remove(&origin);
                }
                crate::notch::wake();
                return;
            }
        };
        if let Ok(mut map) = cache().lock() {
            map.insert(origin, result);
        }
        crate::notch::wake();
    });
}

#[cfg(windows)]
fn drain_held(queue: &mut Vec<HeldToast>, notices: &mut Vec<AppNotice>) {
    let now = Instant::now();
    let mut still = Vec::new();
    for held in queue.drain(..) {
        let state = cache()
            .lock()
            .ok()
            .and_then(|map| map.get(&held.origin).cloned());
        match state {
            Some(Favicon::Ready(bytes)) => {
                notices.push(to_notice_with(held.toast, cached_logo(bytes)));
            }
            Some(Favicon::Pending) if now.duration_since(held.started) < HOLD_LIMIT => {
                still.push(held);
            }
            Some(Favicon::Pending) | None => notices.push(to_notice(held.toast)),
        }
    }
    *queue = still;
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

/// System notifications need the Windows toast listener; on this platform only the voice-typing notices arrive.
#[cfg(not(windows))]
pub fn start(_enabled: bool) {}

/// No toast listener on this platform; nothing to pause.
#[cfg(not(windows))]
pub fn set_enabled(_enabled: bool) {}

#[cfg(not(windows))]
/// Turns the browser-notification favicon lookup on or off.
pub fn set_favicons(_enabled: bool) {}

/// The voice-typing notices, since no toast listener runs on this platform.
#[cfg(not(windows))]
#[must_use]
pub fn take() -> Vec<AppNotice> {
    crate::speech::take_notices()
}

/// No app activation on this platform.
#[cfg(not(windows))]
pub fn activate(_app_id: String) {}
