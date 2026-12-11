use std::path::Path;
use std::process::ExitCode;
use std::ptr::{null, null_mut};

use vnotch_core::security::integrity::check_download_origin;
use windows_sys::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_WARNING_ICON,
    TDF_ALLOW_DIALOG_CANCELLATION, TaskDialogIndirect,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{IDCANCEL, IDYES, SW_SHOWNORMAL};
use windows_sys::w;

use crate::{i18n, log, wide::wide};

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
        Ok(false) => None,
        Ok(true) => {
            open_official_releases();
            Some(ExitCode::SUCCESS)
        }
        Err(hr) => {
            log::error(
                "SETUP",
                &format!("download origin warning failed: {hr:#010x}"),
            );
            Some(ExitCode::FAILURE)
        }
    }
}

fn confirm(origin: &str) -> Result<bool, i32> {
    let title = wide(&i18n::tr("integrity.warningTitle"));
    let message = wide(&i18n::tr_with("integrity.untrustedSource", &[origin]));
    let official = wide(&i18n::tr("integrity.openOfficialRepo"));
    let ignore = wide(&i18n::tr("integrity.ignore"));
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: IDYES,
            pszButtonText: official.as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: IDCANCEL,
            pszButtonText: ignore.as_ptr(),
        },
    ];
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: title.as_ptr(),
        pszContent: message.as_ptr(),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: TD_WARNING_ICON,
        },
        cButtons: 2,
        pButtons: buttons.as_ptr(),
        nDefaultButton: IDYES,
        ..Default::default()
    };

    let mut pressed = 0;
    // SAFETY: The dialog is synchronous; config, buttons and NUL-terminated strings outlive it.
    let hr =
        unsafe { TaskDialogIndirect(&raw const config, &raw mut pressed, null_mut(), null_mut()) };
    if hr < 0 {
        Err(hr)
    } else {
        Ok(pressed == IDYES)
    }
}

fn open_official_releases() {
    let url = w!("https://github.com/pendiego/V-Notch-Next/releases");
    // SAFETY: The verb and fixed URL are NUL-terminated; other arguments are optional.
    let result =
        unsafe { ShellExecuteW(null_mut(), w!("open"), url, null(), null(), SW_SHOWNORMAL) };
    if result as isize <= 32 {
        log::error("SETUP", "could not open the official releases page");
    }
}
