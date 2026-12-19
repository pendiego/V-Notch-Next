//! Steam's download progress: the install folder from the registry, then the library list and app manifests.
//!
//! Read-only. The files are small text, read whole each time the source is polled.

#[cfg(windows)]
use std::fs;
#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::ptr;

use vnotch_core::pill_status::Chip;
#[cfg(windows)]
use vnotch_core::pill_status::Transfer;
#[cfg(windows)]
use vnotch_core::pill_status::steam;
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
/// The app, bytes and instant of the previous look, to measure the manifest's progress against.
static PREVIOUS: std::sync::Mutex<Option<(u32, u64, std::time::Instant)>> =
    std::sync::Mutex::new(None);

#[cfg(windows)]
fn downloading_in(library: &Path) -> Option<Chip> {
    let entries = fs::read_dir(library.join("steamapps")).ok()?;
    entries
        .flatten()
        .filter(|entry| is_manifest(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| fs::read_to_string(entry.path()).ok())
        .filter_map(|text| steam::manifest(&text))
        .find_map(|app| {
            // Steam rewrites `BytesDownloaded` only every so often. Disk sizes are not comparable with it (staged
            // files can be preallocated), so while it still reads 0 the bar stays indeterminate.
            steam::is_downloading(&app).then_some(())?;
            let measured = app.bytes_downloaded > 0 && app.bytes_to_download > 0;
            let now = std::time::Instant::now();
            let mut previous = PREVIOUS.lock().ok()?;
            let bytes_per_sec = previous
                .filter(|&(id, bytes, _)| id == app.app_id && app.bytes_downloaded > bytes)
                .map(|(_, bytes, at)| {
                    let secs = now.duration_since(at).as_secs_f64().max(0.001);
                    #[allow(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        clippy::cast_precision_loss
                    )]
                    let rate = ((app.bytes_downloaded - bytes) as f64 / secs) as u64;
                    rate
                })
                .filter(|&rate| rate > 0);
            if previous
                .is_none_or(|(id, bytes, _)| id != app.app_id || app.bytes_downloaded != bytes)
            {
                *previous = Some((app.app_id, app.bytes_downloaded, now));
            }
            Some(Chip::Download(Transfer {
                name: app.name.clone(),
                source: vnotch_core::pill_status::TransferSource::Steam,
                done_bytes: app.bytes_downloaded,
                total_bytes: measured.then_some(app.bytes_to_download),
                bytes_per_sec,
            }))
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn library_with(tag: &str, acf_bytes_downloaded: u64) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vnotch-steam-test-{tag}"));
        let apps = dir.join("steamapps");
        fs::create_dir_all(&apps).unwrap();
        let acf = format!(
            "\"AppState\"\n{{\n\"appid\" \"2694490\"\n\"name\" \"Path of Exile 2\"\n\"StateFlags\" \"1026\"\n\"BytesToDownload\" \"1000\"\n\"BytesDownloaded\" \"{acf_bytes_downloaded}\"\n}}"
        );
        fs::write(apps.join("appmanifest_2694490.acf"), acf).unwrap();
        dir
    }

    #[test]
    fn zero_manifest_progress_is_indeterminate_not_fabricated() {
        let dir = library_with("zero", 0);
        let Some(Chip::Download(t)) = downloading_in(&dir) else {
            panic!("expected a download chip");
        };
        assert_eq!((t.name.as_str(), t.total_bytes), ("Path of Exile 2", None));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn running_update_with_no_total_yet_still_shows() {
        let dir = library_with("nototal", 0);
        let acf = fs::read_to_string(dir.join("steamapps/appmanifest_2694490.acf")).unwrap();
        fs::write(
            dir.join("steamapps/appmanifest_2694490.acf"),
            acf.replace("\"BytesToDownload\" \"1000\"", "\"BytesToDownload\" \"0\""),
        )
        .unwrap();
        let Some(Chip::Download(t)) = downloading_in(&dir) else {
            panic!("expected a download chip");
        };
        assert_eq!((t.done_bytes, t.total_bytes), (0, None));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn manifest_progress_gives_a_total() {
        let dir = library_with("some", 250);
        let Some(Chip::Download(t)) = downloading_in(&dir) else {
            panic!("expected a download chip");
        };
        assert_eq!((t.done_bytes, t.total_bytes), (250, Some(1000)));
        fs::remove_dir_all(dir).ok();
    }
}
