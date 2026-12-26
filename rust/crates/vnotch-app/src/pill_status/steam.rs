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
use std::cell::LazyCell;
#[cfg(windows)]
use std::collections::{HashMap, HashSet};
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
#[cfg(windows)]
use std::sync::{LazyLock, Mutex};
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
    let writes = LazyCell::new(steam_writes);
    let chip = libraries
        .iter()
        .find_map(|library| downloading_in(library, &writes));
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

/// A manifest as last read: file size, last write time and what it said.
#[cfg(windows)]
type Seen = (u64, u64, Option<steam::AppManifest>);

/// Manifests by path, so an unchanged one is not read again on every look.
#[cfg(windows)]
static MANIFESTS: LazyLock<Mutex<HashMap<PathBuf, Seen>>> = LazyLock::new(Mutex::default);

/// The first downloading app of `library`, in directory order. Unchanged manifests come from [`MANIFESTS`].
#[cfg(windows)]
fn first_downloading(library: &Path) -> Option<steam::AppManifest> {
    let dir = library.join("steamapps");
    let entries = fs::read_dir(&dir).ok()?;
    let mut manifests = MANIFESTS.lock().ok()?;
    let mut listed = HashSet::new();
    let mut found = None;
    for entry in entries.flatten() {
        if !is_manifest(&entry.file_name().to_string_lossy()) {
            continue;
        }
        // Size and date come with the directory listing: no file is opened for them.
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let (size, written) = (meta.file_size(), meta.last_write_time());
        let path = entry.path();
        if manifests
            .get(&path)
            .is_none_or(|seen| (seen.0, seen.1) != (size, written))
        {
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            manifests.insert(path.clone(), (size, written, steam::manifest(&text)));
        }
        if found.is_none() {
            found = manifests
                .get(&path)
                .and_then(|seen| seen.2.as_ref())
                .filter(|app| steam::is_downloading(app))
                .cloned();
        }
        listed.insert(path);
    }
    manifests.retain(|path, _| path.parent() != Some(dir.as_path()) || listed.contains(path));
    found
}

#[cfg(windows)]
fn downloading_in<F: FnOnce() -> Option<u64>>(
    library: &Path,
    steam_writes: &LazyCell<Option<u64>, F>,
) -> Option<Chip> {
    first_downloading(library).and_then(|app| {
        // Counting steam.exe's writes takes a snapshot of every process: only while something downloads.
        let steam_writes_total = **steam_writes;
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
            track.writes_at_start = steam_writes_total.map(|w| w.saturating_sub(app.bytes_staged));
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
            total_bytes: (done > 0 && app.bytes_to_download > 0).then_some(app.bytes_to_download),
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

    fn look(library: &Path, writes: Option<u64>) -> Option<Chip> {
        downloading_in(library, &LazyCell::new(move || writes))
    }

    #[test]
    fn zero_manifest_progress_is_indeterminate_not_fabricated() {
        let dir = library_with("zero", 0);
        let Some(Chip::Download(t)) = look(&dir, None) else {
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
        let Some(Chip::Download(t)) = look(&dir, None) else {
            panic!("expected a download chip");
        };
        assert_eq!((t.done_bytes, t.total_bytes), (0, None));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn manifest_progress_gives_a_total() {
        let dir = library_with("some", 250);
        let Some(Chip::Download(t)) = look(&dir, None) else {
            panic!("expected a download chip");
        };
        assert_eq!((t.done_bytes, t.total_bytes), (250, Some(1000)));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn steam_writes_since_the_first_look_count_as_progress() {
        let dir = library_with("writes", 0);
        look(&dir, Some(10_000));
        let Some(Chip::Download(t)) = look(&dir, Some(10_400)) else {
            panic!("expected a download chip");
        };
        assert_eq!((t.done_bytes, t.total_bytes), (400, Some(1000)));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_manifest_is_read_again_only_when_its_size_or_date_changes() {
        let dir = library_with("cache", 250);
        let path = dir.join("steamapps/appmanifest_2694490.acf");
        let written = fs::metadata(&path).unwrap().modified().unwrap();
        let touch = |time| {
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(time).unwrap();
        };
        let done = || first_downloading(&dir).map(|app| app.bytes_downloaded);
        assert_eq!(done(), Some(250));
        let acf = fs::read_to_string(&path).unwrap();
        fs::write(&path, acf.replace("\"250\"", "\"750\"")).unwrap();
        touch(written);
        assert_eq!(done(), Some(250));
        touch(written + std::time::Duration::from_secs(5));
        assert_eq!(done(), Some(750));
        fs::remove_file(&path).unwrap();
        assert_eq!(done(), None);
        assert!(!MANIFESTS.lock().unwrap().contains_key(&path));
        fs::remove_dir_all(dir).ok();
    }
}
