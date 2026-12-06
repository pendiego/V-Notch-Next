//! The hidden message window that lets any thread ask the UI thread to show the settings window, and
//! the window helpers the Slint session shares (caption, icon, centring, recommended preset).
//!
//! Opening starts the edit session ([`live::begin_session`]) inside [`super::slint`]; closing reverts
//! what was not saved or keeps it (Save), then ends the session.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, HWND_MESSAGE, LoadIconW, PostMessageW, RegisterClassExW,
    WM_APP, WNDCLASSEXW,
};

use super::{live, pages};
use crate::log;
use crate::wide::wide;

const HOST_CLASS: &str = "VNotchSettingsHost";
const WM_OPEN: u32 = WM_APP + 4;

/// The performance preset this PC's hardware fits (`-1` until detected).
static RECOMMENDED_TIER: AtomicI32 = AtomicI32::new(-1);
/// Hardware detection starts once per process.
static TIER_STARTED: AtomicBool = AtomicBool::new(false);

/// The message window that receives [`open`] requests and the live-settings change notifications.
static HOST: AtomicIsize = AtomicIsize::new(0);

/// The page the next window show selects, set by [`open_page`] before it posts [`open`].
static PENDING_PAGE: AtomicUsize = AtomicUsize::new(NO_PAGE);
/// Marks [`PENDING_PAGE`] as holding no page.
const NO_PAGE: usize = usize::MAX;

/// The recommended performance preset, or `-1` until hardware detection has finished.
pub(super) fn recommended_tier() -> i32 {
    RECOMMENDED_TIER.load(Ordering::Acquire)
}

/// Asks the settings window, when open, to refresh what it shows. Safe to call from any thread.
pub fn request_repaint() {
    super::slint::refresh_soon();
}

/// Shows the settings window, creating it if needed. Safe to call from any thread.
///
/// Returns `false` when the message window is not registered (startup has not reached it yet).
pub fn open() -> bool {
    let host = HOST.load(Ordering::Acquire);
    if host == 0 {
        log::error(
            "SETTINGS",
            "open requested before the settings host window exists",
        );
        return false;
    }
    // SAFETY: posting to the message window; the handle is live until process exit.
    unsafe { PostMessageW(host as HWND, WM_OPEN, 0, 0) != 0 }
}

/// Shows the settings window on the page with `id` (a `PAGES` id such as `aiusage`); an empty `id` shows
/// it as [`open`] does. Safe to call from any thread.
///
/// Returns `false` when `id` names no page, or when the window is not ready.
#[must_use]
pub fn open_page(id: &str) -> bool {
    if id.is_empty() {
        return open();
    }
    let Some(index) = pages::index_of(id) else {
        log::error("SETTINGS", &format!("unknown settings page {id}"));
        return false;
    };
    PENDING_PAGE.store(index, Ordering::Release);
    let posted = open();
    if !posted {
        PENDING_PAGE.store(NO_PAGE, Ordering::Release);
    }
    posted
}

/// Takes the page the last [`open_page`] asked for, if any.
fn take_pending_page() -> Option<usize> {
    let index = PENDING_PAGE.swap(NO_PAGE, Ordering::AcqRel);
    (index != NO_PAGE).then_some(index)
}

/// Creates the hidden message window that receives [`open`] requests and the live-settings change
/// notifications. Call on the UI thread.
///
/// # Errors
/// Returns a message when the window class or the window cannot be created.
pub fn register_host() -> Result<(), String> {
    let class = wide(HOST_CLASS);
    // SAFETY: `GetModuleHandleW(null)` returns this executable's module handle.
    let hinst = unsafe { GetModuleHandleW(null()) };
    register_class(&class, hinst)?;
    // SAFETY: a message-only window has no parent or menu; all pointers are null or NUL-terminated.
    let host = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            hinst,
            null(),
        )
    };
    if host.is_null() {
        return Err("CreateWindowExW failed for the settings host".to_owned());
    }
    HOST.store(host as isize, Ordering::Release);
    live::subscribe(host);
    Ok(())
}

/// Registers the host window class. Registering it again is not an error.
fn register_class(name: &[u16], hinst: HINSTANCE) -> Result<(), String> {
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(host_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: app_icon(hinst),
        hCursor: null_mut(),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: name.as_ptr(),
        hIconSm: app_icon(hinst),
    };
    // SAFETY: `wc` and the class name it points to are valid for the call.
    let registered = unsafe { RegisterClassExW(&raw const wc) } != 0;
    // SAFETY: reads the calling thread's last error immediately after the failed call.
    if !registered && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS {
        return Err("RegisterClassExW failed for the settings host".to_owned());
    }
    Ok(())
}

/// # Safety
/// Called by Win32 on the host window's UI thread.
unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_OPEN => {
            super::slint::show(take_pending_page());
            0
        }
        live::SETTINGS_CHANGED => {
            super::slint::settings_changed();
            0
        }
        // SAFETY: forwarded from the window procedure contract.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Probes RAM, cores, GPU memory and battery on a worker (C# `DetectRecommendedPerformancePresetAsync`)
/// and refreshes the window with the performance preset it recommends.
pub(super) fn detect_recommended_tier() {
    if TIER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        let tier = vnotch_rust::sys::m03::perf::recommend_hardware_tier();
        log::info(
            "SETTINGS",
            &format!("recommended performance preset {tier}"),
        );
        RECOMMENDED_TIER.store(tier, Ordering::Release);
        request_repaint();
    });
}

/// The application icon embedded by build.rs (resource id 1); null when the exe has none.
pub(super) fn app_icon(hinst: HINSTANCE) -> *mut c_void {
    // SAFETY: integer resource id passed as MAKEINTRESOURCE, as LoadIconW expects.
    unsafe { LoadIconW(hinst, std::ptr::without_provenance(1)) }
}

/// Paints the title bar black with white text to match the content. Dark mode works on Windows
/// 10 20H1+, the caption colors on Windows 11 only; unsupported calls are ignored.
pub(super) fn apply_dark_caption(hwnd: HWND) {
    let dark: u32 = 1;
    let caption: u32 = 0x000A_0A0A;
    let text: u32 = 0x00F2_F2F2;
    for (attr, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, dark),
        (DWMWA_CAPTION_COLOR, caption),
        (DWMWA_TEXT_COLOR, text),
    ] {
        // SAFETY: `value` is a live u32 of the size passed.
        unsafe {
            DwmSetWindowAttribute(hwnd, attr as u32, (&raw const value).cast(), 4);
        }
    }
}

/// Top-left corner that centres a `w` by `h` window on the primary monitor's work area.
pub(super) fn centered_on_primary(w: i32, h: i32) -> (i32, i32) {
    // SAFETY: MONITORINFO is plain data and is fully initialized by the call.
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &raw mut info);
        let work = info.rcWork;
        (
            work.left + (work.right - work.left - w) / 2,
            work.top + (work.bottom - work.top - h) / 2,
        )
    }
}
