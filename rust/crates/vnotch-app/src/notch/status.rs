//! The status row's settings gear and update icon on the open notch. A click on the gear opens the
//! settings window (C# `Settings_Click`, with the right button too). A click on the update icon
//! downloads the offered update and installs it once verified (C# `UpdateNotification_Click` and
//! `InstallAvailableUpdateAsync`).

use std::path::Path;
#[cfg(windows)]
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use vnotch_core::updater::ReleaseInfo;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MessageBoxW};

#[cfg(windows)]
use super::pin;
#[cfg(windows)]
use super::State;
use super::request_quit;
use crate::updates::{self, CheckState, DownloadState, UpdateService};
#[cfg(windows)]
use crate::wide::wide;
#[cfg(windows)]
use crate::{app_settings, i18n};
use crate::log;

/// Folder under the temp directory the installer is downloaded into; the What's New window uses it too.
const DOWNLOAD_DIR: &str = "updates";
/// The pending download is checked on every this many clock ticks (about a quarter second).
const POLL_EVERY_TICKS: u32 = 8;

/// Set while a download started by a click is pending, so the installer launches once it is verified.
static INSTALL_PENDING: AtomicBool = AtomicBool::new(false);
/// Clock ticks seen while a download is pending.
static TICKS: AtomicU32 = AtomicU32::new(0);

/// A left press at `(x, y)` (DIPs from the notch's top-left) on the open notch: the battery opens its Windows page,
/// the update icon starts or launches the update, the gear opens settings. Returns whether the press was on any.
#[cfg(windows)]
pub(super) fn press(st: &State, x: f32, y: f32) -> bool {
    if !pressable(st) {
        return false;
    }
    let width = page_width(st);
    if st.shell.press_battery(x, y, width) {
        return true;
    }
    if st.shell.update_hit(x, y, width) {
        update_clicked();
        return true;
    }
    if st.shell.pin_hit(x, y, width) {
        pin::toggle();
        return true;
    }
    open_if_gear(st, x, y, width)
}

/// A right press on the gear opens settings too; the update icon ignores the right button.
#[cfg(windows)]
pub(super) fn gear_press(st: &State, x: f32, y: f32) -> bool {
    pressable(st) && open_if_gear(st, x, y, page_width(st))
}

/// Installs the update a click started, once its download is verified, and reports a failed download.
/// Called from the clock, which checks the download only every few ticks.
pub(crate) fn poll_install() {
    if !INSTALL_PENDING.load(Ordering::Acquire) {
        return;
    }
    if !TICKS
        .fetch_add(1, Ordering::Relaxed)
        .is_multiple_of(POLL_EVERY_TICKS)
    {
        return;
    }
    let Some(service) = updates::service() else {
        return;
    };
    match service.snapshot().download {
        DownloadState::Running { .. } | DownloadState::Idle => {}
        DownloadState::Ready(installer) => {
            INSTALL_PENDING.store(false, Ordering::Release);
            launch(&installer);
        }
        DownloadState::Failed(error) => {
            INSTALL_PENDING.store(false, Ordering::Release);
            install_failed(&error);
        }
    }
}

/// Whether a press may act now: not while the greeting plays or a banner is up (C# `IsGreetingInteractionBlocked`).
#[cfg(windows)]
fn pressable(st: &State) -> bool {
    let now = st.rt.borrow().now_ms();
    !st.shell.greeting_active(now) && !st.shell.banner_open()
}

/// The width of the open page in DIPs.
#[cfg(windows)]
fn page_width(st: &State) -> f32 {
    st.shell.page_size_now(st.metrics.get().island).0 as f32
}

/// Opens the settings window when `(x, y)` is on the gear.
#[cfg(windows)]
fn open_if_gear(st: &State, x: f32, y: f32, width: f32) -> bool {
    if !st.shell.gear_hit(x, y, width) {
        return false;
    }
    log::info("NOTCH", "settings gear pressed");
    app_settings::open_settings("");
    true
}

/// Starts the download of the offered update, or launches the installer when it is already verified. A
/// running download is left alone.
pub(crate) fn update_clicked() {
    let Some(service) = updates::service() else {
        return;
    };
    let state = service.snapshot();
    let CheckState::Available(release) = &state.check else {
        return;
    };
    match &state.download {
        DownloadState::Running { .. } => {}
        DownloadState::Ready(installer) => launch(installer),
        DownloadState::Idle | DownloadState::Failed(_) => start_download(service, release),
    }
}

/// Starts downloading `release`; the installer launches from [`poll_install`] once it is verified.
fn start_download(service: &UpdateService, release: &ReleaseInfo) {
    let directory = std::env::temp_dir().join("V-Notch").join(DOWNLOAD_DIR);
    match service.start_download(release, &directory) {
        Ok(()) => INSTALL_PENDING.store(true, Ordering::Release),
        Err(error) => install_failed(&error),
    }
}

/// Starts the verified installer, then closes the app so the installer can replace the running files.
fn launch(installer: &Path) {
    match updates::launch_installer(installer) {
        Ok(()) => {
            log::info("UPDATE", "installer launched; closing the app");
            request_quit();
        }
        Err(error) => install_failed(&error),
    }
}

/// Logs an update that could not be installed and tells the user with the C# message box.
#[cfg(windows)]
fn install_failed(error: &str) {
    log::error("UPDATE", error);
    let text = wide(&i18n::tr("error.updateFailed"));
    let title = wide(&i18n::tr("error.updateFailedTitle"));
    // SAFETY: both strings are NUL-terminated and live for the call; the box has no owner window.
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONWARNING,
        )
    };
}

/// Logs an update that could not be installed; this platform has no message box.
#[cfg(not(windows))]
fn install_failed(error: &str) {
    log::error("UPDATE", error);
}
