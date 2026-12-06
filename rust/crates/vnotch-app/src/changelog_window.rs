//! What's New window: the merged release history from the update service, the installed release
//! marked, and the update action for a newer release. One window; [`open`] brings it to the front
//! when it is already showing.

mod markdown;
mod model;
mod page;
mod text;
mod view;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use vnotch_core::settings::model::NotchSettings;

use crate::settings_ui;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

use crate::top_window::{self, WindowSpec};
use crate::updates::{self, CheckState, UpdateService};
use crate::{i18n, log};
use page::WhatsNew;

const CLASS: &str = "VNotchRustWhatsNew";
const SIZE_DIP: (f64, f64) = (520.0, 440.0);
const SNAPSHOT_WAIT: Duration = Duration::from_secs(15);
const SNAPSHOT_POLL: Duration = Duration::from_millis(50);
const CLASS_BUFFER: usize = 64;

/// Handle of the open window as `usize`, zero when none has been opened.
static OPEN_WINDOW: AtomicUsize = AtomicUsize::new(0);

/// Opens the What's New window, or brings the open one to the front.
///
/// # Errors
/// Returns a message when the update service or the window cannot be created.
pub fn open() -> Result<(), String> {
    if let Some(hwnd) = open_window() {
        bring_to_front(hwnd);
        log::info("WHATSNEW", "window already open; brought to front");
        return Ok(());
    }
    let service = updates::init()?;
    let cfg = settings_ui::live::current();
    start_fetches(service, &cfg);
    let page = WhatsNew::new(service, cfg.enable_local_only_mode);
    let hwnd = top_window::open(&spec(), Box::new(page))?;
    OPEN_WINDOW.store(hwnd as usize, Ordering::Release);
    log::info("WHATSNEW", "window opened");
    Ok(())
}

/// Renders the What's New window offscreen to `path`, after the changelog has loaded or failed.
///
/// # Errors
/// Returns a message when the window cannot be rendered or written.
pub fn write_snapshot(path: &Path, scale: f32) -> Result<(), String> {
    let service = updates::init()?;
    let cfg = settings_ui::live::current();
    start_fetches(service, &cfg);
    wait_for_changelog(service, cfg.enable_local_only_mode);
    let page = WhatsNew::new(service, cfg.enable_local_only_mode);
    top_window::write_snapshot(&spec(), &page, scale, path)
}

fn spec() -> WindowSpec {
    WindowSpec {
        class: CLASS,
        title: i18n::tr("changelog.windowTitle"),
        size_dip: SIZE_DIP,
        quit_on_close: false,
    }
}

/// Starts the update check and the first changelog page when they have not run yet. Local-only
/// mode blocks both, as the legacy shell does.
fn start_fetches(service: &UpdateService, cfg: &NotchSettings) {
    if cfg.enable_local_only_mode {
        return;
    }
    let state = service.snapshot();
    if matches!(state.check, CheckState::Idle) {
        service.check(cfg.include_prerelease_updates);
        log::info("WHATSNEW", "update check started");
    }
    if state.changelog.is_none() && !state.changelog_loading {
        request_page(service, 1);
    }
}

/// Requests one changelog page and records the request.
pub(super) fn request_page(service: &UpdateService, page: u32) {
    service.load_changelog_page(page);
    log::info("WHATSNEW", &format!("changelog page {page} requested"));
}

/// Pumps the update service until the first page has loaded, failed, or the wait runs out.
fn wait_for_changelog(service: &UpdateService, local_only: bool) {
    if local_only {
        return;
    }
    let deadline = Instant::now() + SNAPSHOT_WAIT;
    loop {
        service.pump();
        let state = service.snapshot();
        if state.changelog.is_some()
            || state.changelog_error.is_some()
            || Instant::now() >= deadline
        {
            return;
        }
        std::thread::sleep(SNAPSHOT_POLL);
    }
}

/// The open window, when the handle still belongs to a What's New window.
fn open_window() -> Option<HWND> {
    let hwnd = OPEN_WINDOW.load(Ordering::Acquire) as HWND;
    (!hwnd.is_null() && is_whats_new(hwnd)).then_some(hwnd)
}

/// Whether `hwnd` is a live window of this window class. A stale handle reads back no class.
fn is_whats_new(hwnd: HWND) -> bool {
    let mut class = [0u16; CLASS_BUFFER];
    let capacity = i32::try_from(class.len()).unwrap_or(0);
    // SAFETY: `class` holds `capacity` UTF-16 units; GetClassNameW accepts any handle value.
    let written = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), capacity) };
    let Ok(len) = usize::try_from(written) else {
        return false;
    };
    class
        .get(..len)
        .is_some_and(|units| String::from_utf16_lossy(units) == CLASS)
}

fn bring_to_front(hwnd: HWND) {
    // SAFETY: `hwnd` was checked by `is_whats_new`; both calls accept any window handle.
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}
