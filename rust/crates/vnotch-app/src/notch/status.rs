//! The status row's settings gear and update icon on the open notch. A click on the gear opens the
//! settings window (C# `Settings_Click`, with the right button too). A click on the update icon
//! downloads the offered update and installs it once verified (C# `UpdateNotification_Click` and
//! `InstallAvailableUpdateAsync`).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use vnotch_core::updater::ReleaseInfo;

use super::request_quit;
#[cfg(windows)]
use crate::i18n;
use crate::log;
use crate::updates::{self, CheckState, DownloadState, UpdateService};

/// Folder under the temp directory the installer is downloaded into; the What's New window uses it too.
const DOWNLOAD_DIR: &str = "updates";

/// Set while a download started by a click is pending, so the installer launches once it is verified.
static INSTALL_PENDING: AtomicBool = AtomicBool::new(false);

/// Installs the update a click started, once its download is verified, and reports a failed download.
/// The updater's event thread calls it after every batch of events.
pub(crate) fn update_changed() {
    if !INSTALL_PENDING.load(Ordering::Acquire) {
        return;
    }
    let Some(service) = updates::service() else {
        return;
    };
    match service.status().1 {
        DownloadState::Running { .. } | DownloadState::Idle => {}
        DownloadState::Ready(installer) => {
            if INSTALL_PENDING.swap(false, Ordering::AcqRel) {
                launch(&installer);
            }
        }
        DownloadState::Failed(error) => {
            if INSTALL_PENDING.swap(false, Ordering::AcqRel) {
                install_failed(&error);
            }
        }
    }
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

/// Starts downloading `release`; the installer launches from [`update_changed`] once it is verified.
fn start_download(service: &UpdateService, release: &ReleaseInfo) {
    let directory = std::env::temp_dir().join("V-Notch").join(DOWNLOAD_DIR);
    INSTALL_PENDING.store(true, Ordering::Release);
    if let Err(error) = service.start_download(release, &directory) {
        INSTALL_PENDING.store(false, Ordering::Release);
        install_failed(&error);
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

/// Logs an update that could not be installed and tells the user in a message box.
#[cfg(windows)]
fn install_failed(error: &str) {
    log::error("UPDATE", error);
    let spec = crate::message_dialog::Spec::ok(
        i18n::tr("error.updateFailedTitle"),
        i18n::tr("error.updateFailed"),
    );
    crate::message_dialog::show(spec, |answer| {
        if answer == crate::message_dialog::Answer::Failed {
            log::error("UPDATE", "the update failure notice could not be shown");
        }
    });
}

/// Logs an update that could not be installed; this platform has no message box.
#[cfg(not(windows))]
fn install_failed(error: &str) {
    log::error("UPDATE", error);
}
