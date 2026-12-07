//! Operating-system helpers of the wizard: install-directory rules from the core, the startup
//! registration read, the folder picker and the launch of the installed app.

use std::path::Path;
use std::sync::mpsc::{self, Receiver};
#[cfg(windows)]
use std::thread;

use vnotch_core::VnCoreError;
use vnotch_core::security::paths::paths_overlap;
#[cfg(windows)]
use vnotch_core::setup::paths::{requires_admin_for_install_path, validate_install_directory};
use vnotch_core::setup::APP_EXE_NAME;
#[cfg(windows)]
use vnotch_core::setup::{APP_NAME, STARTUP_REGISTRY_PATH};
#[cfg(windows)]
use vnotch_rust::sys::fs::Win32ReparseInspector;
#[cfg(windows)]
use vnotch_rust::sys::setup_fs::{
    is_network_drive, is_running_as_administrator, query_known_setup_folders,
};
#[cfg(windows)]
use vnotch_rust::sys::setup_reg::select_default_install_dir;
#[cfg(windows)]
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
#[cfg(windows)]
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize};
#[cfg(windows)]
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegOpenKeyExW,
    RegQueryValueExW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::{
    BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, ILFree, SHBrowseForFolderW,
    SHGetPathFromIDListW,
};

use crate::log;
#[cfg(windows)]
use crate::wide::wide;

/// `COINIT_APARTMENTTHREADED`: one apartment per thread, as the shell's folder picker needs.
#[cfg(windows)]
const APARTMENT_THREADED: u32 = 0x2;

/// Path buffer length in UTF-16 units (`MAX_PATH`).
#[cfg(windows)]
const PATH_UNITS: usize = 260;
/// Name of the folder the installer creates inside a chosen folder.
const FOLDER_NAME: &str = "V-Notch";

/// The install directory the wizard proposes when no installation is known.
#[must_use]
#[cfg(windows)]
pub fn default_install_dir() -> String {
    select_default_install_dir()
}

/// Whether this process runs elevated.
#[must_use]
#[cfg(windows)]
pub fn is_admin() -> bool {
    is_running_as_administrator()
}

/// Whether installing into `path` needs elevation (drive roots and protected system folders).
#[must_use]
#[cfg(windows)]
pub fn requires_admin(path: &str) -> bool {
    let folders = query_known_setup_folders();
    let protected = [
        folders.windows.as_str(),
        folders.program_files.as_str(),
        folders.program_files_x86.as_str(),
        folders.program_data.as_str(),
    ];
    requires_admin_for_install_path(path, &protected)
}

/// Validates and normalizes a typed or browsed install directory; the error is the core's message.
///
/// # Errors
/// Returns the core's message when the directory is unusable.
#[cfg(windows)]
pub fn validate_dir(raw: &str) -> Result<String, String> {
    validate_install_directory(raw, &Win32ReparseInspector, &is_network_drive)
        .map_err(|error| message(&error))
}

/// The message of a core error without its category prefix, as the C# `Exception.Message`.
#[must_use]
pub fn message(error: &VnCoreError) -> String {
    match error {
        VnCoreError::InvalidArg(text)
        | VnCoreError::LimitExceeded(text)
        | VnCoreError::TimedOut(text)
        | VnCoreError::Unauthorized(text) => (*text).to_owned(),
        VnCoreError::Failure(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The existing installation at `candidate` when an unattended update may use it: it validates,
/// holds `V-Notch.exe`, does not contain the payload `source`, and needs no missing elevation.
#[must_use]
pub fn auto_update_dir(candidate: &str, source: &Path) -> Option<String> {
    if candidate.trim().is_empty() {
        return None;
    }
    let normalized = match validate_dir(candidate) {
        Ok(dir) => dir,
        Err(reason) => {
            log::info("SETUP", &format!("auto-update skipped: {reason}"));
            return None;
        }
    };
    if !Path::new(&normalized).join(APP_EXE_NAME).is_file() {
        return None;
    }
    let source_full = std::path::absolute(source)
        .unwrap_or_else(|_| source.to_path_buf())
        .to_string_lossy()
        .into_owned();
    if paths_overlap(&source_full, &normalized) {
        return None;
    }
    if requires_admin(&normalized) && !is_admin() {
        return None;
    }
    Some(normalized)
}

/// The directory the wizard installs into after a folder was picked: the folder itself, or
/// `folder\V-Notch` unless the folder is already named that.
#[must_use]
pub fn installation_folder(picked: &str) -> String {
    let trimmed = picked.trim_end_matches(['\\', '/']);
    let leaf = Path::new(trimmed)
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    if leaf.eq_ignore_ascii_case(FOLDER_NAME) {
        trimmed.to_owned()
    } else {
        Path::new(trimmed)
            .join(FOLDER_NAME)
            .to_string_lossy()
            .into_owned()
    }
}

/// Whether the `HKCU` Run value of V-Notch is set to a non-blank command, as the C# checkbox seed.
#[must_use]
#[cfg(windows)]
pub fn startup_registered() -> bool {
    let path = wide(STARTUP_REGISTRY_PATH);
    let name = wide(APP_NAME);
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: the key path is NUL-terminated and `key` receives the handle only on success.
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &raw mut key,
        )
    };
    if opened != ERROR_SUCCESS {
        return false;
    }
    let command = read_string_value(key, &name);
    // SAFETY: `key` was opened above and is closed exactly once here.
    unsafe { RegCloseKey(key) };
    command.is_some_and(|text| !text.trim().is_empty())
}

#[cfg(windows)]
fn read_string_value(key: HKEY, name: &[u16]) -> Option<String> {
    let mut kind = 0u32;
    let mut bytes = 0u32;
    // SAFETY: size-only query; the value name is NUL-terminated and no data buffer is passed.
    let probe = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null(),
            &raw mut kind,
            std::ptr::null_mut(),
            &raw mut bytes,
        )
    };
    if probe != ERROR_SUCCESS || (kind != REG_SZ && kind != REG_EXPAND_SZ) || bytes == 0 {
        return None;
    }
    let mut units = vec![0u16; usize::try_from(bytes).ok()?.div_ceil(2)];
    let mut size = bytes;
    // SAFETY: `units` holds at least `size` bytes, the size the probe above reported.
    let read = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null(),
            &raw mut kind,
            units.as_mut_ptr().cast::<u8>(),
            &raw mut size,
        )
    };
    if read != ERROR_SUCCESS {
        return None;
    }
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..end]))
}

/// Opens a folder picker on a worker thread so the window's message loop keeps running. The
/// receiver yields the chosen folder, or `None` when the picker was dismissed.
#[must_use]
#[cfg(windows)]
pub fn browse_folder(title: &str) -> Receiver<Option<String>> {
    let (sender, receiver) = mpsc::channel();
    let title = wide(title);
    let spawned = thread::Builder::new()
        .name("setup-browse".to_owned())
        .spawn(move || {
            let _ = sender.send(pick_folder(&title));
        });
    if let Err(error) = spawned {
        log::error("SETUP", &format!("folder picker unavailable: {error}"));
    }
    receiver
}

#[cfg(windows)]
fn pick_folder(title: &[u16]) -> Option<String> {
    // SAFETY: initializes COM for this worker thread only; balanced by `CoUninitialize` below.
    let com = unsafe { CoInitializeEx(std::ptr::null(), APARTMENT_THREADED) };
    let mut display = [0u16; PATH_UNITS];
    let info = BROWSEINFOW {
        hwndOwner: std::ptr::null_mut(),
        pidlRoot: std::ptr::null_mut(),
        pszDisplayName: display.as_mut_ptr(),
        lpszTitle: title.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        lpfn: None,
        lParam: 0,
        iImage: 0,
    };
    // SAFETY: `info` and the buffers it points at outlive the call.
    let pidl = unsafe { SHBrowseForFolderW(&raw const info) };
    let picked = if pidl.is_null() {
        None
    } else {
        selected_path(pidl)
    };
    if com >= 0 {
        // SAFETY: balances the successful `CoInitializeEx` above on this thread.
        unsafe { CoUninitialize() };
    }
    picked
}

#[cfg(windows)]
fn selected_path(pidl: *mut windows_sys::Win32::UI::Shell::Common::ITEMIDLIST) -> Option<String> {
    let mut path = [0u16; PATH_UNITS];
    // SAFETY: `pidl` came from `SHBrowseForFolderW` and `path` has `PATH_UNITS` units.
    let ok = unsafe { SHGetPathFromIDListW(pidl, path.as_mut_ptr()) };
    // SAFETY: `pidl` is owned by this call and is freed exactly once here.
    unsafe { ILFree(pidl) };
    if ok == 0 {
        return None;
    }
    let end = path
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(path.len());
    Some(String::from_utf16_lossy(&path[..end]))
}

/// Starts the installed `V-Notch.exe` with no arguments from `install_dir`, as the C# finish
/// step does; does nothing when the executable is missing.
pub fn launch_installed(install_dir: &Path) {
    let exe = install_dir.join(APP_EXE_NAME);
    if !exe.is_file() {
        return;
    }
    match std::process::Command::new(&exe)
        .current_dir(install_dir)
        .spawn()
    {
        Ok(child) => {
            log::info("SETUP", &format!("launched {}", exe.display()));
            drop(child);
        }
        Err(error) => log::error("SETUP", &format!("launch failed: {error}")),
    }
}

/// Linux: no install directory is proposed, so the wizard starts with an empty path.
#[cfg(not(windows))]
#[must_use]
pub fn default_install_dir() -> String {
    String::new()
}

/// Linux: there is no elevation check; no install path needs it.
#[cfg(not(windows))]
#[must_use]
pub fn is_admin() -> bool {
    false
}

/// Linux: no install path needs elevation.
#[cfg(not(windows))]
#[must_use]
pub fn requires_admin(_path: &str) -> bool {
    false
}

/// Linux: install directories are validated by the Windows filesystem rules only.
///
/// # Errors
/// Always fails on this platform.
#[cfg(not(windows))]
pub fn validate_dir(_raw: &str) -> Result<String, String> {
    Err("unsupported on this platform".to_owned())
}

/// Linux: there is no HKCU Run value, so startup is never registered.
#[cfg(not(windows))]
#[must_use]
pub fn startup_registered() -> bool {
    false
}

/// Linux: the folder picker is unavailable, so the receiver yields the dismissed result at once.
#[cfg(not(windows))]
#[must_use]
pub fn browse_folder(_title: &str) -> Receiver<Option<String>> {
    let (sender, receiver) = mpsc::channel();
    let _ = sender.send(None);
    receiver
}
