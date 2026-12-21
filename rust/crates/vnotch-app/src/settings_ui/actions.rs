//! Side effects of the Settings buttons: `.vns` export and import, cache and log clearing,
//! auto-start, the GPU preference, restart and opening links. Ports the C# `SettingsWindow`
//! actions, `SettingsApplicationService`, `WindowsStartupManager`, `SafeLauncher` and
//! `App.RestartApplication`.
#![allow(
    clippy::unnecessary_wraps,
    reason = "button actions share the `ActionFn` signature, which may report a notice"
)]

use std::fs;
use std::io::{self, Read};
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt as _;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(windows)]
use std::ptr::{null, null_mut};

#[cfg(not(windows))]
use super::store::{INSPECTOR, PROTECTOR};
use vnotch_core::security::launcher::{UrlPrefixClass, validate_url};
#[cfg(windows)]
use vnotch_core::security::paths::is_reparse_point_attr;
use vnotch_core::security::paths::{SafeDeleteMode, safe_delete_path, validate_delete_path};
use vnotch_core::settings::model::NotchSettings;
use vnotch_core::settings::normalize::{NetworkPrivacyFlags, network_privacy_allows};
use vnotch_core::settings::store::{
    MAX_IMPORT_PAYLOAD_BYTES, export_settings_to_string, import_settings_from_string,
};
#[cfg(windows)]
use vnotch_rust::sys::dpapi::Win32DpapiProtector;
#[cfg(windows)]
use vnotch_rust::sys::fs::Win32ReparseInspector;
#[cfg(windows)]
use vnotch_rust::sys::m04::process_startup::{startup_is_enabled, startup_set_enabled_u16};
#[cfg(windows)]
use windows::Win32::Foundation::{HWND as ComHwnd, RPC_E_CHANGED_MODE};
#[cfg(windows)]
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
#[cfg(windows)]
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
#[cfg(windows)]
use windows::Win32::UI::Shell::{
    FILEOPENDIALOGOPTIONS, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT,
    FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog,
    IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
};
#[cfg(windows)]
use windows::core::{HRESULT, PCWSTR};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
#[cfg(windows)]
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW,
    RegSetValueExW,
};
#[cfg(windows)]
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::ShellExecuteW;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::HWND;
use super::live;
use super::schema::{ActionCx, Confirm, Notice, Tone};
use super::tr_fmt;
use crate::i18n::tr;
use crate::local_time::SYSTEMTIME;
#[cfg(windows)]
use crate::wide::wide;
use crate::{log, settings};

#[cfg(windows)]
static INSPECTOR: Win32ReparseInspector = Win32ReparseInspector;
/// C# `NetworkFeature.ExternalLinks`; the core treats it as allowed unless local-only mode is on.
const EXTERNAL_LINKS: i32 = 7;
/// C# `SettingsWindow.SkinLiquidGlass`, compared case-insensitively.
const SKIN_LIQUID_GLASS: &str = "liquidglass";
#[cfg(windows)]
const USER_GPU_PREFERENCES: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
const CRASH_LOG_FILE_NAME: &str = "vnotch-crash.log";
const CACHE_SUBDIRS: [&str; 5] = [
    "cache",
    "canvas_cache",
    "lyrics_cache",
    "thumbnails",
    "temp",
];
#[cfg(windows)]
const SAVE_FILTERS: [(&str, &str); 2] = [
    ("Settings files (*.vns)", "*.vns"),
    ("All Files (*.*)", "*.*"),
];
#[cfg(windows)]
const OPEN_FILTERS: [(&str, &str); 4] = [
    ("Settings files (*.vns;*.json)", "*.vns;*.json"),
    ("Settings files (*.vns)", "*.vns"),
    ("JSON Files (*.json)", "*.json"),
    ("All Files (*.*)", "*.*"),
];
/// `HRESULT_FROM_WIN32(ERROR_CANCELLED)`: the user dismissed a file dialog.
#[cfg(windows)]
const E_CANCELLED: HRESULT = HRESULT::from_win32(1223);

/// C# `SettingsWindow.ClearCache_Click` confirmation (`DialogStyle.Normal`).
pub const CLEAR_CACHE_CONFIRM: Confirm = Confirm {
    title: "settings.clearCache.title",
    message: "settings.clearCache.confirm",
    detail: Some("settings.clearCache.detail"),
    danger: false,
};

/// Saves the edited settings to a `.vns` file the user picks (C# `ExportSettings_Click`).
pub fn export(cx: &mut ActionCx<'_>) -> Option<Notice> {
    let file_name = export_file_name(&local_now());
    let path = match pick_save_path(cx.hwnd, &tr("settings.exportSettings"), &file_name) {
        Ok(Some(path)) => path,
        Ok(None) => return None,
        Err(e) => return Some(Notice::new(e, Tone::Error)),
    };
    let text =
        match export_settings_to_string(cx.draft, env!("VNOTCH_APP_VERSION"), &iso_utc(&utc_now()))
        {
            Ok(text) => text,
            Err(e) => return Some(Notice::new(e.to_string(), Tone::Error)),
        };
    match write_export(&path, &text) {
        Ok(()) => Some(Notice::new(tr("settings.export.success"), Tone::Success)),
        Err(e) => Some(Notice::new(e, Tone::Error)),
    }
}

/// Replaces the edited settings with a `.vns` or JSON file the user picks.
pub fn import(cx: &mut ActionCx<'_>) -> Option<Notice> {
    let path = match pick_open_path(cx.hwnd, &tr("settings.importSettings")) {
        Ok(Some(path)) => path,
        Ok(None) => return None,
        Err(e) => return Some(import_error(&e)),
    };
    *cx.draft = match read_import(&path, cx.draft) {
        Ok(settings) => settings,
        Err(e) => return Some(import_error(&e)),
    };
    Some(Notice::new(tr("settings.import.success"), Tone::Success))
}

/// Deletes the cache folders and the cache files under `%APPDATA%\V-Notch` and the executable folder
/// (C# `ClearCache_Click`, `DeleteCacheDirectories`, `DeleteExplicitCacheFiles`), and what this shell
/// caches under `%LOCALAPPDATA%\V-Notch`.
pub fn clear_cache(_cx: &mut ActionCx<'_>) -> Option<Notice> {
    let roots = delete_roots();
    let mut count = settings::local_dir().map_or(0, |local| delete_local_cache(&local, &roots));
    if let Some(app_data) = app_data_dir() {
        count += cache_dirs(&app_data)
            .iter()
            .map(|dir| delete_cache_dir(dir, &roots))
            .sum::<usize>();
        count += exe_dir().map_or(0, |exe| delete_cache_files(&app_data, &exe, &roots));
    }
    Some(cache_notice(count))
}

/// Deletes the diagnostic log, its `.old` backup and every crash log (C# `RuntimeLog.ClearLogAsync`
/// and `CrashReporter.DeleteCrashLogs`).
pub fn clear_log(_cx: &mut ActionCx<'_>) -> Option<Notice> {
    let app_data = app_data_dir();
    let primary_crash = app_data.as_ref().map(|dir| dir.join(CRASH_LOG_FILE_NAME));
    if let Err(e) = log::clear(primary_crash.as_deref()) {
        return Some(unexpected(&e));
    }
    let exe = exe_dir();
    for path in crash_log_files(app_data.as_deref(), exe.as_deref(), &std::env::temp_dir()) {
        if let Err(e) = remove_with_backup(&path) {
            return Some(unexpected(&e));
        }
    }
    Some(cleared_notice())
}

/// Lets the user pick the folder LocalSend saves received files in.
pub fn pick_localsend_dir(cx: &mut ActionCx<'_>) -> Option<Notice> {
    match pick_folder_path(cx.hwnd, &tr("settings.trayLocalSend.saveDir.dialog")) {
        Ok(Some(dir)) => {
            cx.draft.localsend_save_dir = dir.to_string_lossy().into_owned();
            None
        }
        Ok(None) => None,
        Err(e) => Some(Notice::new(e, Tone::Error)),
    }
}

/// Sends received LocalSend files back to the Downloads folder.
pub fn reset_localsend_dir(cx: &mut ActionCx<'_>) -> Option<Notice> {
    cx.draft.localsend_save_dir.clear();
    None
}

/// Whether the `V-Notch` HKCU Run entry exists (C# `WindowsStartupManager.IsAutoStartEnabled`).
#[cfg(windows)]
#[must_use]
pub fn is_auto_start_enabled() -> bool {
    startup_is_enabled()
}

#[cfg(not(windows))]
#[must_use]
pub fn is_auto_start_enabled() -> bool {
    autostart_file().is_some_and(|path| path.is_file())
}

/// Adds or removes the `V-Notch` HKCU Run entry for this executable (C# `WindowsStartupManager.SetAutoStart`).
///
/// # Errors
/// Returns the Win32 error code when the Run key cannot be updated.
#[cfg(windows)]
pub fn set_auto_start(on: bool) -> Result<(), String> {
    let exe: Vec<u16> = if on {
        std::env::current_exe()
            .map_err(|e| e.to_string())?
            .as_os_str()
            .encode_wide()
            .collect()
    } else {
        Vec::new()
    };
    startup_set_enabled_u16(on, &exe)
        .map_err(|code| format!("startup registration failed (win32={code})"))
}

#[cfg(not(windows))]
pub fn set_auto_start(on: bool) -> Result<(), String> {
    let path = autostart_file().ok_or("no configuration directory for the autostart entry")?;
    if !on {
        return match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        };
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec=\"{}\"\nX-GNOME-Autostart-enabled=true\n",
        exe.display(),
        name = vnotch_core::branding::DISPLAY_NAME
    );
    fs::write(&path, entry).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn autostart_file() -> Option<PathBuf> {
    settings::xdg_base("XDG_CONFIG_HOME", ".config")
        .map(|dir| dir.join("autostart").join("vnotch.desktop"))
}

/// The GPU preference the app runs with: `2` while Liquid Glass uses both GPU options, else the
/// stored value (C# `GetEffectiveGpuPreference`).
#[must_use]
pub fn effective_gpu_preference(settings: &NotchSettings) -> i32 {
    effective_gpu(
        &settings.notch_style,
        settings.liquid_glass.use_ultimate_gpu,
        settings.gpu_preference,
    )
}

/// Writes the GPU preference of this executable under `DirectX\UserGpuPreferences`, deleting it for `0`.
/// Failures are logged only, as in C# `ApplyGpuPreference`.
#[cfg(windows)]
pub fn apply_gpu_preference(preference: i32) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let name: Vec<u16> = exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    if let Err(e) = write_gpu_preference(&name, preference) {
        log::error("SETTINGS", &format!("Failed to set GPU preference: {e}"));
    }
}

/// The Linux build keeps no per-executable GPU preference, so the setting has no effect yet.
#[cfg(not(windows))]
pub fn apply_gpu_preference(_preference: i32) {}

/// Starts a second copy with `--restart` and asks the notch to quit (C# `App.RestartApplication`).
/// A failure is logged and returned as a notice for the settings window.
#[cfg(windows)]
pub fn restart_with_notice() -> Option<Notice> {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return Some(unexpected(&e.to_string())),
    };
    let dir = exe.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    if let Err(e) = Command::new(&exe).arg("--restart").current_dir(dir).spawn() {
        log::error("APP", &format!("Restart failed: {e}"));
        return Some(unexpected(&e.to_string()));
    }
    crate::notch::request_quit();
    None
}

/// The Linux build cannot restart yet: the shell's quit path is Win32-only.
#[cfg(not(windows))]
pub fn restart_with_notice() -> Option<Notice> {
    Some(unexpected("restart is not available on this platform"))
}

/// Tray restart: the failure is already logged by [`restart_with_notice`].
pub fn restart_application() {
    let _ = restart_with_notice();
}

/// Opens `url` in the default handler when the URL is allowed (C# `SafeLauncher.TryOpenUrl`).
#[cfg(windows)]
pub fn open_url(url: &str) {
    let local_only = live::current().enable_local_only_mode;
    if !may_open(url, local_only) {
        log::info(
            "SAFE-LAUNCHER",
            &format!("Blocked attempt to launch unsafe or invalid URL: {url}"),
        );
        return;
    }
    let target = wide(url);
    let verb = wide("open");
    // SAFETY: `verb` and `target` are NUL-terminated and live across the call; a null owner is allowed.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        log::error("SAFE-LAUNCHER", &format!("Failed to launch URL: {url}"));
    }
}

/// Opens `url` with `xdg-open` when the URL is allowed (C# `SafeLauncher.TryOpenUrl`).
#[cfg(not(windows))]
pub fn open_url(url: &str) {
    let local_only = live::current().enable_local_only_mode;
    if !may_open(url, local_only) {
        log::info(
            "SAFE-LAUNCHER",
            &format!("Blocked attempt to launch unsafe or invalid URL: {url}"),
        );
        return;
    }
    if let Err(e) = Command::new("xdg-open").arg(url).spawn() {
        log::error(
            "SAFE-LAUNCHER",
            &format!("Failed to launch URL: {url} ({e})"),
        );
    }
}

/// The effective GPU preference from the style, whether both Liquid Glass GPU options are on, and
/// the stored value.
fn effective_gpu(style: &str, both_gpu_options: bool, preference: i32) -> i32 {
    if style.eq_ignore_ascii_case(SKIN_LIQUID_GLASS) && both_gpu_options {
        2
    } else {
        preference
    }
}

/// Whether `url` may be opened: a valid http, https or mailto link while external links are allowed,
/// or the `ms-settings:batterysaver` page, which C# opens regardless of the privacy policy.
fn may_open(url: &str, local_only: bool) -> bool {
    let (valid, class) = validate_url(url);
    if !valid {
        return false;
    }
    class == UrlPrefixClass::AllowedMsSettings
        || network_privacy_allows(
            EXTERNAL_LINKS,
            NetworkPrivacyFlags {
                enable_local_only_mode: local_only,
                ..NetworkPrivacyFlags::default()
            },
        )
}

/// The value written under the GPU preference key for `preference`.
#[cfg(any(windows, test))]
fn gpu_value_string(preference: i32) -> String {
    format!("GpuPreference={preference};")
}

#[cfg(windows)]
fn write_gpu_preference(name: &[u16], preference: i32) -> Result<(), String> {
    let subkey = wide(USER_GPU_PREFERENCES);
    let mut handle: HKEY = null_mut();
    // SAFETY: `subkey` is NUL-terminated and `handle` receives the key that `RegKey` closes.
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null(),
            0,
            KEY_SET_VALUE,
            null(),
            &raw mut handle,
            null_mut(),
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(format!("RegCreateKeyExW failed (win32={rc})"));
    }
    let key = RegKey(handle);
    if preference == 0 {
        return delete_gpu_value(&key, name);
    }
    let data = wide(&gpu_value_string(preference));
    let bytes =
        u32::try_from(data.len() * 2).map_err(|_| "GPU preference value is too long".to_owned())?;
    // SAFETY: `data` is NUL-terminated UTF-16 of `bytes` bytes; `key` is open for writing.
    let rc =
        unsafe { RegSetValueExW(key.0, name.as_ptr(), 0, REG_SZ, data.as_ptr().cast(), bytes) };
    if rc == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("RegSetValueExW failed (win32={rc})"))
    }
}

/// Removes the GPU preference value `name`; a value that is already absent is success.
#[cfg(windows)]
fn delete_gpu_value(key: &RegKey, name: &[u16]) -> Result<(), String> {
    // SAFETY: `key` is open for writing and `name` is NUL-terminated.
    let rc = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };
    if rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("RegDeleteValueW failed (win32={rc})"))
    }
}

/// An open registry key, closed on drop.
#[cfg(windows)]
struct RegKey(HKEY);

#[cfg(windows)]
impl Drop for RegKey {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful `RegCreateKeyExW` and is closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

/// `%APPDATA%\V-Notch`, the folder of `settings.json` and the cache.
fn app_data_dir() -> Option<PathBuf> {
    settings::settings_path()?.parent().map(Path::to_path_buf)
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(Path::to_path_buf)
}

/// Folders whose UNC redirection the deletes trust (C# `AppPaths` roots).
fn delete_roots() -> Vec<String> {
    let legacy = std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("VNotch"));
    [app_data_dir(), settings::local_dir(), legacy]
        .into_iter()
        .flatten()
        .map(|dir| dir.to_string_lossy().into_owned())
        .collect()
}

fn cache_dirs(app_data: &Path) -> Vec<PathBuf> {
    CACHE_SUBDIRS.iter().map(|sub| app_data.join(sub)).collect()
}

/// The forecast and the update feed this shell caches under `%LOCALAPPDATA%\V-Notch`.
const LOCAL_CACHE_FILES: [&str; 2] = ["weather-cache.json", "update-cache.json"];

/// Deletes the shell's own caches under `local`; notes, clipboard history, models and usage stay.
fn delete_local_cache(local: &Path, roots: &[String]) -> usize {
    let files = LOCAL_CACHE_FILES
        .iter()
        .map(|name| local.join(name))
        .filter(|file| {
            file.is_file()
                && safe_delete_path(file, SafeDeleteMode::File, roots, &INSPECTOR).is_ok()
        })
        .count();
    files
}

fn cache_files(app_data: &Path, exe_dir: &Path) -> [PathBuf; 2] {
    [
        app_data.join("source_cache.json"),
        exe_dir.join("vnotch-debug.log.old"),
    ]
}

/// Deletes the files under one cache folder; a missing or unsafe folder counts as nothing deleted.
fn delete_cache_dir(dir: &Path, roots: &[String]) -> usize {
    if !dir.is_dir() || validate_delete_path(dir, roots, &INSPECTOR).is_err() {
        return 0;
    }
    delete_files_under(dir, roots)
}

/// Deletes every file below `dir`, skipping reparse points (C# `EnumerationOptions.AttributesToSkip`).
fn delete_files_under(dir: &Path, roots: &[String]) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let Ok(meta) = entry.metadata() else {
                return 0;
            };
            #[cfg(windows)]
            if is_reparse_point_attr(meta.file_attributes()) {
                return 0;
            }
            #[cfg(not(windows))]
            if meta.file_type().is_symlink() {
                return 0;
            }
            let path = entry.path();
            if meta.is_dir() {
                delete_files_under(&path, roots)
            } else {
                usize::from(
                    safe_delete_path(&path, SafeDeleteMode::File, roots, &INSPECTOR).is_ok(),
                )
            }
        })
        .sum()
}

fn delete_cache_files(app_data: &Path, exe_dir: &Path, roots: &[String]) -> usize {
    cache_files(app_data, exe_dir)
        .iter()
        .filter(|file| {
            file.is_file()
                && safe_delete_path(file, SafeDeleteMode::File, roots, &INSPECTOR).is_ok()
        })
        .count()
}

fn cache_notice(count: usize) -> Notice {
    if count == 0 {
        return Notice::new(tr("settings.clearCache.clean"), Tone::Muted);
    }
    let count = count.to_string();
    Notice::new(
        tr_fmt("settings.clearCache.done", &[count.as_str()]),
        Tone::Muted,
    )
}

/// The crash logs that `CrashReporter.DeleteCrashLogs` removes: the roaming, executable and temp
/// folders (the primary one is passed to the log writer instead).
fn crash_log_files(
    app_data: Option<&Path>,
    exe_dir: Option<&Path>,
    temp_dir: &Path,
) -> Vec<PathBuf> {
    app_data
        .into_iter()
        .chain(exe_dir)
        .chain(std::iter::once(temp_dir))
        .map(|dir| dir.join(CRASH_LOG_FILE_NAME))
        .collect()
}

/// The `.old` backup that the logs rotate to.
fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

fn remove_with_backup(path: &Path) -> Result<(), String> {
    for file in [path.to_path_buf(), backup_path(path)] {
        fs::remove_file(&file)
            .or_else(|e| {
                if e.kind() == io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(e)
                }
            })
            .map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(())
}

fn cleared_notice() -> Notice {
    Notice::new(tr("settings.privacy.cleared"), Tone::Success)
}

fn unexpected(message: &str) -> Notice {
    Notice::new(tr_fmt("error.unexpected", &[message]), Tone::Error)
}

fn import_error(message: &str) -> Notice {
    Notice::new(tr_fmt("settings.import.error", &[message]), Tone::Error)
}

fn write_export(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(path, text).map_err(|e| e.to_string())
}

/// Parses the file as C# `ImportSettingsFromFile` does: at most 2 MiB, invalid UTF-8 replaced, and a
/// leading byte-order mark dropped.
fn read_import(path: &Path, current: &NotchSettings) -> Result<NotchSettings, String> {
    let bytes = read_capped(path)?;
    let lossy = String::from_utf8_lossy(&bytes);
    let text = lossy.strip_prefix('\u{feff}').unwrap_or(&lossy);
    #[cfg(windows)]
    let protector = &Win32DpapiProtector;
    #[cfg(not(windows))]
    let protector = &PROTECTOR;
    import_settings_from_string(text, Some(current), protector)
        .map(|(settings, _requires_restart)| settings)
        .map_err(|e| e.to_string())
}

fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_IMPORT_PAYLOAD_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_IMPORT_PAYLOAD_BYTES {
        return Err("Settings payload exceeds maximum allowed size (2 MB).".to_owned());
    }
    Ok(bytes)
}

/// `Notch-Settings-yyyyMMdd-HHmmss.vns` for local time `time`.
fn export_file_name(time: &SYSTEMTIME) -> String {
    format!(
        "{name}-Settings-{:04}{:02}{:02}-{:02}{:02}{:02}.vns",
        time.wYear,
        time.wMonth,
        time.wDay,
        time.wHour,
        time.wMinute,
        time.wSecond,
        name = vnotch_core::branding::DISPLAY_NAME
    )
}

/// Round-trip ISO 8601 UTC text for `time`, as .NET `DateTime.ToString("o")` writes it.
fn iso_utc(time: &SYSTEMTIME) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}0000Z",
        time.wYear,
        time.wMonth,
        time.wDay,
        time.wHour,
        time.wMinute,
        time.wSecond,
        time.wMilliseconds
    )
}

fn empty_time() -> SYSTEMTIME {
    SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    }
}

#[cfg(windows)]
fn local_now() -> SYSTEMTIME {
    let mut time = empty_time();
    // SAFETY: `time` is a valid `SYSTEMTIME` for the call to fill.
    unsafe { GetLocalTime(&raw mut time) };
    time
}

#[cfg(windows)]
fn utc_now() -> SYSTEMTIME {
    let mut time = empty_time();
    // SAFETY: `time` is a valid `SYSTEMTIME` for the call to fill.
    unsafe { GetSystemTime(&raw mut time) };
    time
}

#[cfg(not(windows))]
fn local_now() -> SYSTEMTIME {
    crate::local_time::local_parts(crate::local_time::now_unix_sec()).unwrap_or_else(empty_time)
}

#[cfg(not(windows))]
fn utc_now() -> SYSTEMTIME {
    crate::local_time::utc_parts(crate::local_time::now_unix_sec()).unwrap_or_else(empty_time)
}

/// Owned UTF-16 buffers of a COM filter table; the specs point into them.
#[cfg(windows)]
struct FilterTable {
    _buffers: Vec<Vec<u16>>,
    specs: Vec<COMDLG_FILTERSPEC>,
}

#[cfg(windows)]
impl FilterTable {
    fn new(filters: &[(&str, &str)]) -> Self {
        let buffers: Vec<Vec<u16>> = filters
            .iter()
            .flat_map(|(name, spec)| [wide(name), wide(spec)])
            .collect();
        let specs = buffers
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| COMDLG_FILTERSPEC {
                pszName: PCWSTR(pair[0].as_ptr()),
                pszSpec: PCWSTR(pair[1].as_ptr()),
            })
            .collect();
        Self {
            _buffers: buffers,
            specs,
        }
    }
}

/// What one common file dialog asks for.
#[cfg(windows)]
struct DialogSpec<'a> {
    title: &'a str,
    /// Initial file name, for save dialogs.
    file_name: Option<&'a str>,
    /// `(label, pattern)` pairs, as the C# `Filter` string.
    filters: &'a [(&'a str, &'a str)],
    /// Extension added to a typed name without one, without the dot.
    default_ext: &'a str,
    /// `FOS_*` flags on top of `FOS_FORCEFILESYSTEM`.
    options: u32,
}

/// COM for one dialog on this thread: initialized here and released on drop, unless the thread already
/// runs COM in another model.
#[cfg(windows)]
struct Com(bool);

#[cfg(windows)]
impl Com {
    fn enter() -> Result<Self, String> {
        // SAFETY: no pointer argument; the result is checked below.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() {
            Ok(Self(true))
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self(false))
        } else {
            Err(format!("CoInitializeEx failed ({hr:?})"))
        }
    }
}

#[cfg(windows)]
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Shows a save dialog owned by `owner`; `None` when the user cancels.
#[cfg(windows)]
fn pick_save_path(owner: HWND, title: &str, file_name: &str) -> Result<Option<PathBuf>, String> {
    let _com = Com::enter()?;
    // SAFETY: `FileSaveDialog` is a registered class id and the interface is released by its wrapper.
    let dialog: IFileSaveDialog =
        unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| e.to_string())?;
    show_dialog(
        &dialog,
        owner,
        &DialogSpec {
            title,
            file_name: Some(file_name),
            filters: &SAVE_FILTERS,
            default_ext: "vns",
            options: FOS_OVERWRITEPROMPT.0 | FOS_PATHMUSTEXIST.0,
        },
    )
}

/// Shows an open dialog owned by `owner`; `None` when the user cancels.
#[cfg(windows)]
fn pick_open_path(owner: HWND, title: &str) -> Result<Option<PathBuf>, String> {
    let _com = Com::enter()?;
    // SAFETY: `FileOpenDialog` is a registered class id and the interface is released by its wrapper.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| e.to_string())?;
    show_dialog(
        &dialog,
        owner,
        &DialogSpec {
            title,
            file_name: None,
            filters: &OPEN_FILTERS,
            default_ext: "vns",
            options: FOS_FILEMUSTEXIST.0 | FOS_PATHMUSTEXIST.0,
        },
    )
}

/// Shows a folder picker owned by `owner`; `None` when the user cancels.
#[cfg(windows)]
fn pick_folder_path(owner: HWND, title: &str) -> Result<Option<PathBuf>, String> {
    let _com = Com::enter()?;
    // SAFETY: `FileOpenDialog` is a registered class id and the interface is released by its wrapper.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| e.to_string())?;
    show_dialog(
        &dialog,
        owner,
        &DialogSpec {
            title,
            file_name: None,
            filters: &[],
            default_ext: "",
            options: FOS_PICKFOLDERS.0 | FOS_PATHMUSTEXIST.0,
        },
    )
}

/// Shows an open dialog for one model file, filtered to `label` and `pattern`: `GGUF (*.gguf)` and
/// `*.gguf` for a custom import, or a catalog model's own file name for a folder import. `None` when
/// the user cancels.
///
/// # Errors
/// Returns a message when the dialog cannot be created or shown.
#[cfg(windows)]
pub fn pick_gguf_path(
    owner: HWND,
    title: &str,
    label: &str,
    pattern: &str,
) -> Result<Option<PathBuf>, String> {
    let _com = Com::enter()?;
    // SAFETY: `FileOpenDialog` is a registered class id and the interface is released by its wrapper.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| e.to_string())?;
    let default_ext = pattern.rsplit_once('.').map_or("", |(_, ext)| ext);
    show_dialog(
        &dialog,
        owner,
        &DialogSpec {
            title,
            file_name: None,
            filters: &[(label, pattern)],
            default_ext,
            options: FOS_FILEMUSTEXIST.0 | FOS_PATHMUSTEXIST.0,
        },
    )
}

/// Applies the file-type filters and default extension; a folder picker has none.
#[cfg(windows)]
fn set_filters(dialog: &IFileDialog, table: &FilterTable, ext: &[u16]) -> Result<(), String> {
    if table.specs.is_empty() {
        return Ok(());
    }
    // SAFETY: the filter buffers and `ext` are NUL-terminated and outlive these calls; the dialog copies them.
    unsafe {
        dialog
            .SetFileTypes(&table.specs)
            .map_err(|e| e.to_string())?;
        dialog.SetFileTypeIndex(1).map_err(|e| e.to_string())?;
        dialog
            .SetDefaultExtension(PCWSTR(ext.as_ptr()))
            .map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
fn show_dialog(
    dialog: &IFileDialog,
    owner: HWND,
    spec: &DialogSpec<'_>,
) -> Result<Option<PathBuf>, String> {
    let table = FilterTable::new(spec.filters);
    let title = wide(spec.title);
    let ext = wide(spec.default_ext);
    let name = spec.file_name.map(wide);
    set_filters(dialog, &table, &ext)?;
    // SAFETY: `name` and `title` are NUL-terminated and outlive these calls; the dialog copies what it keeps.
    unsafe {
        if let Some(name) = &name {
            dialog
                .SetFileName(PCWSTR(name.as_ptr()))
                .map_err(|e| e.to_string())?;
        }
        dialog
            .SetTitle(PCWSTR(title.as_ptr()))
            .map_err(|e| e.to_string())?;
        dialog
            .SetOptions(FILEOPENDIALOGOPTIONS(spec.options | FOS_FORCEFILESYSTEM.0))
            .map_err(|e| e.to_string())?;
    }
    // SAFETY: `owner` is a live window of this thread; the dialog runs its own message loop while shown.
    match unsafe { dialog.Show(Some(ComHwnd(owner))) } {
        Ok(()) => {}
        Err(e) if e.code() == E_CANCELLED => return Ok(None),
        Err(e) => return Err(e.to_string()),
    }
    // SAFETY: the dialog returned success, so it has a result item.
    let item = unsafe { dialog.GetResult() }.map_err(|e| e.to_string())?;
    // SAFETY: `item` is a live shell item; the string it returns is freed below.
    let shown = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.map_err(|e| e.to_string())?;
    // SAFETY: `shown` is the string `GetDisplayName` allocated; it is read here and freed exactly once.
    let path = unsafe { shown.to_string() };
    // SAFETY: frees the allocation `GetDisplayName` returned, after its last use above.
    unsafe { CoTaskMemFree(Some(shown.0.cast_const().cast())) };
    path.map(|path| Some(PathBuf::from(path)))
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
const FILE_DIALOG_UNAVAILABLE: &str = "file dialogs are not available on this platform";

#[cfg(not(windows))]
fn pick_save_path(_owner: HWND, _title: &str, _file_name: &str) -> Result<Option<PathBuf>, String> {
    Err(FILE_DIALOG_UNAVAILABLE.to_owned())
}

#[cfg(not(windows))]
fn pick_open_path(_owner: HWND, _title: &str) -> Result<Option<PathBuf>, String> {
    Err(FILE_DIALOG_UNAVAILABLE.to_owned())
}

#[cfg(not(windows))]
fn pick_folder_path(_owner: HWND, _title: &str) -> Result<Option<PathBuf>, String> {
    Err(FILE_DIALOG_UNAVAILABLE.to_owned())
}

/// Linux build: no model file dialog yet, so the pick fails rather than reporting a cancel.
#[cfg(not(windows))]
pub fn pick_gguf_path(
    _owner: HWND,
    _title: &str,
    _label: &str,
    _pattern: &str,
) -> Result<Option<PathBuf>, String> {
    Err(FILE_DIALOG_UNAVAILABLE.to_owned())
}

/// Whether the GPU preference key is only deleted for `0`; kept as a pure helper for tests.
#[cfg(test)]
fn stored_value(preference: i32) -> Option<String> {
    (preference != 0).then(|| gpu_value_string(preference))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    fn time(date: (u16, u16, u16), clock: (u16, u16, u16), ms: u16) -> SYSTEMTIME {
        SYSTEMTIME {
            wYear: date.0,
            wMonth: date.1,
            wDayOfWeek: 0,
            wDay: date.2,
            wHour: clock.0,
            wMinute: clock.1,
            wSecond: clock.2,
            wMilliseconds: ms,
        }
    }

    #[test]
    fn cache_folders_are_the_five_cache_subfolders() {
        let dirs = cache_dirs(Path::new("roaming"));
        let names: Vec<&str> = dirs
            .iter()
            .filter_map(|p| p.file_name().and_then(OsStr::to_str))
            .collect();
        assert_eq!(
            names,
            [
                "cache",
                "canvas_cache",
                "lyrics_cache",
                "thumbnails",
                "temp"
            ]
        );
    }

    #[test]
    fn local_cache_clearing_keeps_the_users_own_files() {
        let local = std::env::temp_dir().join(format!("vnotch-cache-test-{}", std::process::id()));
        fs::create_dir_all(&local).expect("scratch folder");
        for name in [
            "weather-cache.json",
            "update-cache.json",
            "notes.json",
            "spotlight-usage.json",
        ] {
            fs::write(local.join(name), "{}").expect("scratch file");
        }
        let roots = [local.to_string_lossy().into_owned()];
        let deleted = delete_local_cache(&local, &roots);
        let kept: Vec<bool> = ["notes.json", "spotlight-usage.json"]
            .iter()
            .map(|name| local.join(name).is_file())
            .collect();
        let gone = !local.join("weather-cache.json").exists()
            && !local.join("update-cache.json").exists();
        let _ = fs::remove_dir_all(&local);
        assert_eq!(deleted, 2);
        assert!(gone);
        assert_eq!(kept, [true, true]);
    }

    #[test]
    fn cache_files_are_the_source_cache_and_the_old_debug_log() {
        let files = cache_files(Path::new("roaming"), Path::new("exe"));
        assert_eq!(files[0], Path::new("roaming").join("source_cache.json"));
        assert_eq!(files[1], Path::new("exe").join("vnotch-debug.log.old"));
    }

    #[test]
    fn crash_logs_cover_roaming_exe_and_temp_folders() {
        let files = crash_log_files(
            Some(Path::new("roaming")),
            Some(Path::new("exe")),
            Path::new("temp"),
        );
        assert_eq!(files.len(), 3);
        assert!(
            files
                .iter()
                .all(|f| f.file_name() == Some(OsStr::new(CRASH_LOG_FILE_NAME)))
        );
        assert_eq!(crash_log_files(None, None, Path::new("temp")).len(), 1);
    }

    #[test]
    fn backup_is_the_path_with_old_appended() {
        assert_eq!(backup_path(Path::new("x.log")), PathBuf::from("x.log.old"));
    }

    #[test]
    fn gpu_value_is_the_directx_preference_string() {
        assert_eq!(gpu_value_string(2), "GpuPreference=2;");
        assert_eq!(gpu_value_string(1), "GpuPreference=1;");
    }

    #[test]
    fn zero_gpu_preference_deletes_the_value() {
        assert_eq!(stored_value(0), None);
        assert_eq!(stored_value(1).as_deref(), Some("GpuPreference=1;"));
    }

    #[test]
    fn liquid_glass_with_both_gpu_options_forces_preference_two() {
        assert_eq!(effective_gpu("LiquidGlass", true, 0), 2);
        assert_eq!(effective_gpu("liquidglass", false, 1), 1);
        assert_eq!(effective_gpu("liquid-glass", true, 0), 0);
        assert_eq!(effective_gpu("default", true, 1), 1);
    }

    #[test]
    fn only_http_https_mailto_and_batterysaver_are_openable() {
        assert!(may_open("https://github.com/pendiego/V-Notch-Next", false));
        assert!(may_open("http://example.com/path?a=1", false));
        assert!(may_open("mailto:support@example.com", false));
        assert!(may_open("ms-settings:batterysaver", false));
        assert!(!may_open("javascript:alert(1)", false));
        assert!(!may_open("file:///C:/Windows/System32/cmd.exe", false));
        assert!(!may_open("ms-settings:windowsupdate", false));
        assert!(!may_open("", false));
    }

    #[test]
    fn local_only_mode_blocks_external_links_but_not_batterysaver() {
        assert!(!may_open("https://github.com/pendiego/V-Notch-Next", true));
        assert!(may_open("ms-settings:batterysaver", true));
    }

    #[test]
    fn export_name_is_the_local_timestamp() {
        assert_eq!(
            export_file_name(&time((2026, 12, 4), (9, 5, 7), 0)),
            format!(
                "{}-Settings-20261204-090507.vns",
                vnotch_core::branding::DISPLAY_NAME
            )
        );
    }

    #[test]
    fn export_timestamp_is_round_trip_utc() {
        assert_eq!(
            iso_utc(&time((2026, 12, 4), (9, 5, 7), 7)),
            "2026-12-04T09:05:07.0070000Z"
        );
    }
}
