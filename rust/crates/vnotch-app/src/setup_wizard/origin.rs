use std::path::Path;
use std::process::ExitCode;
use std::ptr::null;
use std::sync::mpsc;

use vnotch_core::security::integrity::check_download_origin;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_sys::w;

use crate::message_dialog::{self, Answer, Spec};
use crate::{i18n, log};

/// Warns when the installer came from an untrusted origin. Needs the Slint runtime started.
pub(super) fn check(installer_path: Option<&str>) -> Option<ExitCode> {
    let (trusted, origin) = if let Some(path) = installer_path {
        check_download_origin(Path::new(path))
    } else {
        check_download_origin(&std::env::current_exe().ok()?)
    };
    let origin = origin.filter(|url| !url.trim().is_empty())?;
    if trusted {
        return None;
    }

    match confirm(&origin) {
        Some(Answer::Yes) => {
            open_official_releases();
            Some(ExitCode::SUCCESS)
        }
        Some(Answer::Failed) | None => {
            log::error("SETUP", "download origin warning could not be shown");
            Some(ExitCode::FAILURE)
        }
        Some(_) => None,
    }
}

/// Asks in a Slint box; `None` when no answer ever arrived.
fn confirm(origin: &str) -> Option<Answer> {
    let spec = Spec::yes_no(
        i18n::tr("integrity.warningTitle"),
        i18n::tr_with("integrity.untrustedSource", &[origin]),
        i18n::tr("integrity.openOfficialRepo"),
        i18n::tr("integrity.ignore"),
    );
    let (tx, rx) = mpsc::channel();
    message_dialog::show(spec, move |answer| {
        let _ = tx.send(answer);
    });
    rx.recv().ok()
}

fn open_official_releases() {
    let url = w!("https://github.com/pendiego/V-Notch-Next/releases");
    // SAFETY: The verb and fixed URL are NUL-terminated; other arguments are optional.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            w!("open"),
            url,
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        log::error("SETUP", "could not open the official releases page");
    }
}
