//! The app and system light/dark theme under `HKCU\...\Themes\Personalize`. Switching writes both `AppsUseLightTheme` and
//! `SystemUsesLightTheme` (so the taskbar follows, as the Windows setting does), then broadcasts `WM_SETTINGCHANGE` so
//! open windows repaint.

#[cfg(windows)]
use std::ptr::null_mut;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LPARAM};
#[cfg(windows)]
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};

/// The per-user key holding the theme values.
#[cfg(windows)]
const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
/// Apps use the light theme when this is `1`, dark when `0`.
#[cfg(windows)]
const APPS_VALUE: &str = "AppsUseLightTheme";
/// The taskbar, Start and system surfaces use the light theme when this is `1`.
#[cfg(windows)]
const SYSTEM_VALUE: &str = "SystemUsesLightTheme";
/// The string Windows broadcasts with `WM_SETTINGCHANGE` when the colour set changes.
#[cfg(windows)]
const COLOR_SET: &str = "ImmersiveColorSet";
/// How long one window may take to answer the broadcast, in milliseconds.
#[cfg(windows)]
const BROADCAST_TIMEOUT_MS: u32 = 200;

/// Whether dark is on, from the `AppsUseLightTheme` value (`None` when it is missing or unrecognised).
#[must_use]
pub const fn dark_from_value(apps_use_light: Option<u32>) -> Option<bool> {
    match apps_use_light {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// The value both theme keys take for `dark`.
#[must_use]
pub const fn value_for(dark: bool) -> u32 {
    if dark { 0 } else { 1 }
}

/// NUL-terminated UTF-16 of `text`.
#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Opens the personalize key with `access`, or `None` when it cannot be opened.
#[cfg(windows)]
fn open(access: u32) -> Option<HKEY> {
    let mut key: HKEY = null_mut();
    let path = wide(PERSONALIZE);
    // SAFETY: `path` is NUL-terminated and `key` is a live out-pointer.
    let status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, access, &raw mut key) };
    (status == ERROR_SUCCESS).then_some(key)
}

/// Reads the `REG_DWORD` value `name` from the open `key`.
#[cfg(windows)]
fn read_dword(key: HKEY, name: &str) -> Option<u32> {
    let name = wide(name);
    let mut value = 0u32;
    let mut size = u32::try_from(std::mem::size_of::<u32>()).ok()?;
    // SAFETY: `value` and `size` are live locals sized for a DWORD, and `name` is NUL-terminated.
    let status = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            null_mut(),
            null_mut(),
            (&raw mut value).cast(),
            &raw mut size,
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

/// Whether dark is on, read from the registry; `None` when the value cannot be read.
#[cfg(windows)]
#[must_use]
pub fn read_dark() -> Option<bool> {
    let key = open(KEY_QUERY_VALUE)?;
    let apps = read_dword(key, APPS_VALUE);
    // SAFETY: `key` came from a successful `RegOpenKeyExW` and is closed exactly once here.
    unsafe { RegCloseKey(key) };
    dark_from_value(apps)
}

/// Writes the `REG_DWORD` value `name` into the open `key`.
#[cfg(windows)]
fn write_dword(key: HKEY, name: &str, value: u32) -> bool {
    let name = wide(name);
    // SAFETY: `value` outlives the call and its size is passed with it; `name` is NUL-terminated.
    let status = unsafe {
        RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            REG_DWORD,
            (&raw const value).cast(),
            u32::try_from(std::mem::size_of::<u32>()).unwrap_or(4),
        )
    };
    status == ERROR_SUCCESS
}

/// Sets dark or light for apps and the system, then tells open windows.
///
/// # Errors
/// Returns a message when the key cannot be opened or a value cannot be written.
#[cfg(windows)]
pub fn write_dark(dark: bool) -> Result<(), String> {
    let key = open(KEY_SET_VALUE).ok_or_else(|| "cannot open theme key".to_owned())?;
    let value = value_for(dark);
    let written = write_dword(key, APPS_VALUE, value) && write_dword(key, SYSTEM_VALUE, value);
    // SAFETY: `key` came from a successful `RegOpenKeyExW` and is closed exactly once here.
    unsafe { RegCloseKey(key) };
    if !written {
        return Err("cannot write theme values".to_owned());
    }
    broadcast_colors();
    Ok(())
}

/// Broadcasts `WM_SETTINGCHANGE` for the colour set to every top-level window.
#[cfg(windows)]
fn broadcast_colors() {
    let color_set = wide(COLOR_SET);
    let mut result: usize = 0;
    // SAFETY: `color_set` is NUL-terminated and outlives the synchronous call; `result` is a live out-pointer.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            color_set.as_ptr() as LPARAM,
            SMTO_ABORTIFHUNG,
            BROADCAST_TIMEOUT_MS,
            &raw mut result,
        );
    }
}

/// Linux has no per-app light/dark registry value, so the theme cannot be read.
#[cfg(not(windows))]
#[must_use]
pub fn read_dark() -> Option<bool> {
    None
}

/// Linux has no per-app light/dark registry value, so the theme cannot be written.
///
/// # Errors
/// Always fails on this platform.
#[cfg(not(windows))]
pub fn write_dark(_dark: bool) -> Result<(), String> {
    Err("unsupported on this platform".to_owned())
}

#[cfg(test)]
mod tests {
    use super::{dark_from_value, value_for};

    #[test]
    fn registry_values_map_to_dark() {
        assert_eq!(dark_from_value(Some(0)), Some(true));
        assert_eq!(dark_from_value(Some(1)), Some(false));
        assert_eq!(dark_from_value(Some(7)), None);
        assert_eq!(dark_from_value(None), None);
    }

    #[test]
    fn dark_writes_zero_and_light_writes_one() {
        assert_eq!(value_for(true), 0);
        assert_eq!(value_for(false), 1);
        assert_eq!(dark_from_value(Some(value_for(true))), Some(true));
    }
}
