//! Steam's download progress: the install folder from the registry, then the library list and app manifests.
//!
//! Read-only. The files are small text, read whole each time the source is polled.

#[cfg(windows)]
use std::fs;
#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::ptr;

#[cfg(windows)]
use vnotch_core::pill_status::steam;
use vnotch_core::pill_status::Chip;
#[cfg(windows)]
use vnotch_core::pill_status::Transfer;
#[cfg(windows)]
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};

#[cfg(windows)]
use crate::wide::wide;

#[cfg(not(windows))]
/// Steam is not read on this platform yet.
pub fn poll() -> Option<Chip> {
    None
}

#[cfg(windows)]
/// The first Steam app that is downloading, as a chip, or `None` when Steam is not installed or nothing downloads.
#[must_use]
pub fn poll() -> Option<Chip> {
    let root = steam_root()?;
    let vdf =
        fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
    let mut libraries = vec![root];
    libraries.extend(steam::library_paths(&vdf).into_iter().map(PathBuf::from));
    libraries.iter().find_map(|library| downloading_in(library))
}

#[cfg(windows)]
/// The Steam install folder: `HKCU\Software\Valve\Steam\SteamPath`, else the machine-wide install path.
fn steam_root() -> Option<PathBuf> {
    read_registry_string(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath")
        .or_else(|| {
            read_registry_string(
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\WOW6432Node\Valve\Steam",
                "InstallPath",
            )
        })
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

#[cfg(windows)]
fn downloading_in(library: &Path) -> Option<Chip> {
    let entries = fs::read_dir(library.join("steamapps")).ok()?;
    entries
        .flatten()
        .filter(|entry| is_manifest(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| fs::read_to_string(entry.path()).ok())
        .filter_map(|text| steam::manifest(&text))
        .find_map(|app| {
            steam::download_percent(&app).is_some().then(|| {
                Chip::Download(Transfer {
                    name: app.name.clone(),
                    done_bytes: app.bytes_downloaded,
                    total_bytes: Some(app.bytes_to_download),
                    bytes_per_sec: None,
                })
            })
        })
}

#[cfg(windows)]
fn is_manifest(name: &str) -> bool {
    name.starts_with("appmanifest_")
        && Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("acf"))
}

#[cfg(windows)]
/// Reads a `REG_SZ` value, or `None` when the key or value is missing.
fn read_registry_string(hive: HKEY, subkey: &str, value: &str) -> Option<String> {
    let key = wide(subkey);
    let name = wide(value);
    let mut bytes: u32 = 0;
    // SAFETY: the wide strings are NUL-terminated and outlive the call; a null data pointer asks only for the size.
    let status = unsafe {
        RegGetValueW(
            hive,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            ptr::null_mut(),
            &raw mut bytes,
        )
    };
    if status != 0 || bytes == 0 {
        return None;
    }
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2) + 1];
    let mut capacity = u32::try_from(buffer.len() * 2).ok()?;
    // SAFETY: `buffer` holds `capacity` bytes, which is what `capacity` tells the call; the strings outlive it.
    let status = unsafe {
        RegGetValueW(
            hive,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &raw mut capacity,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}
