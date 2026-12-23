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
/// Steam's library folders; none are read on this platform.
#[must_use]
pub(crate) fn libraries() -> Vec<std::path::PathBuf> {
    Vec::new()
}

#[cfg(not(windows))]
/// Steam is not read on this platform yet.
pub fn poll() -> Option<Chip> {
    None
}

#[cfg(not(windows))]
pub fn reset() {}

#[cfg(windows)]
/// Forgets the tracked download, so the next look starts its write count from zero again.
pub fn reset() {
    if let Ok(mut track) = TRACK.lock() {
        *track = None;
    }
}

/// Steam's install folder and every library in `libraryfolders.vdf`; empty when Steam is not installed.
#[cfg(windows)]
#[must_use]
pub(crate) fn libraries() -> Vec<PathBuf> {
    let Some(root) = steam_root() else {
        return Vec::new();
    };
    let vdf =
        fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
    let mut libraries = vec![root];
    libraries.extend(steam::library_paths(&vdf).into_iter().map(PathBuf::from));
    libraries
}

#[cfg(windows)]
/// The first Steam app that is downloading, as a chip, or `None` when Steam is not installed or nothing downloads.
#[must_use]
pub fn poll() -> Option<Chip> {
    let libraries = libraries();
    if libraries.is_empty() {
        return None;
    }
    let writes = steam_writes();
    let chip = libraries
        .iter()
        .find_map(|library| downloading_in(library, writes));
    if chip.is_none() {
        reset();
    }
    chip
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
struct Track {
    app_id: u32,
    writes_at_start: Option<u64>,
    last_done: u64,
    last_seen: std::time::Instant,
}

#[cfg(windows)]
static TRACK: std::sync::Mutex<Option<Track>> = std::sync::Mutex::new(None);

#[cfg(windows)]
fn downloading_in(library: &Path, steam_writes_total: Option<u64>) -> Option<Chip> {
    let entries = fs::read_dir(library.join("steamapps")).ok()?;
    entries
        .flatten()
        .filter(|entry| is_manifest(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| fs::read_to_string(entry.path()).ok())
        .filter_map(|text| steam::manifest(&text))
        .find_map(|app| {
            steam::is_downloading(&app).then_some(())?;
            let now = std::time::Instant::now();
            let mut guard = TRACK.lock().ok()?;
            if guard.as_ref().is_none_or(|t| t.app_id != app.app_id) {
                *guard = Some(Track {
                    app_id: app.app_id,
                    writes_at_start: None,
                    last_done: 0,
                    last_seen: now,
                });
            }
            let track = guard.as_mut()?;
            if track.writes_at_start.is_none() {
                track.writes_at_start =
                    steam_writes_total.map(|w| w.saturating_sub(app.bytes_staged));
            }
            let written = steam_writes_total
                .zip(track.writes_at_start)
                .map_or(0, |(w, start)| w.saturating_sub(start));
            let done = steam::downloaded_bytes(&app, written);
            let bytes_per_sec = (done > track.last_done && track.last_done > 0)
                .then(|| {
                    let secs = now.duration_since(track.last_seen).as_secs_f64().max(0.001);
                    #[allow(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        clippy::cast_precision_loss
                    )]
                    let rate = ((done - track.last_done) as f64 / secs) as u64;
                    rate
                })
                .filter(|&rate| rate > 0);
            if done != track.last_done {
                track.last_done = done;
                track.last_seen = now;
            }
            Some(Chip::Download(Transfer {
                name: app.name.clone(),
                source: vnotch_core::pill_status::TransferSource::Steam,
                done_bytes: done,
                total_bytes: (done > 0 && app.bytes_to_download > 0)
                    .then_some(app.bytes_to_download),
                bytes_per_sec,
            }))
        })
}

#[cfg(windows)]
/// Bytes `steam.exe` has written since it started, or `None` when Steam is not running or cannot be opened. Steam
/// writes every downloaded file through that process, so the count grows with the download.
fn steam_writes() -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessIoCounters, IO_COUNTERS, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: takes a process snapshot; the handle is closed below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: PROCESSENTRY32W is plain data; `dwSize` is set as the API requires.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0);
    // SAFETY: `snap` is a valid snapshot and `entry` a valid, sized out-buffer.
    let mut ok = unsafe { Process32FirstW(snap, &raw mut entry) };
    let mut pid = None;
    while ok != 0 {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case("steam.exe") {
            pid = Some(entry.th32ProcessID);
            break;
        }
        // SAFETY: advances the Toolhelp32 enumeration.
        ok = unsafe { Process32NextW(snap, &raw mut entry) };
    }
    // SAFETY: `snap` is the handle opened above and is closed exactly once.
    unsafe { CloseHandle(snap) };
    // SAFETY: opens the process for a counters query only; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid?) };
    if process.is_null() {
        return None;
    }
    // SAFETY: IO_COUNTERS is plain data.
    let mut counters: IO_COUNTERS = unsafe { std::mem::zeroed() };
    // SAFETY: `process` is a valid handle and `counters` a valid out-buffer.
    let read = unsafe { GetProcessIoCounters(process, &raw mut counters) };
    // SAFETY: `process` is the handle opened above and is closed exactly once.
    unsafe { CloseHandle(process) };
    (read != 0).then_some(counters.WriteTransferCount)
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
pub(crate) fn read_registry_string(hive: HKEY, subkey: &str, value: &str) -> Option<String> {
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
        let Some(Chip::Download(t)) = downloading_in(&dir, None) else {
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
        let Some(Chip::Download(t)) = downloading_in(&dir, None) else {
            panic!("expected a download chip");
        };
        assert_eq!((t.done_bytes, t.total_bytes), (0, None));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn manifest_progress_gives_a_total() {
        let dir = library_with("some", 250);
        let Some(Chip::Download(t)) = downloading_in(&dir, None) else {
            panic!("expected a download chip");
        };
        assert_eq!((t.done_bytes, t.total_bytes), (250, Some(1000)));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn steam_writes_since_the_first_look_count_as_progress() {
        let dir = library_with("writes", 0);
        downloading_in(&dir, Some(10_000));
        let Some(Chip::Download(t)) = downloading_in(&dir, Some(10_400)) else {
            panic!("expected a download chip");
        };
        assert_eq!((t.done_bytes, t.total_bytes), (400, Some(1000)));
        fs::remove_dir_all(dir).ok();
    }
}
