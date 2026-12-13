//! Notification-area icon and its context menu. The menu is drawn in Slint ([`crate::tray_menu`]); the icon is native.

#[cfg(windows)]
use std::mem::{size_of, zeroed};
use std::path::Path;
#[cfg(windows)]
use std::ptr::{null, null_mut};

#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetSystemMetrics, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTSIZE,
    LR_LOADFROMFILE, LoadIconW, LoadImageW, SM_CXSMICON, SM_CYSMICON, WM_APP,
};
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

#[cfg(windows)]
use crate::slint_ui::runtime;
#[cfg(windows)]
use crate::wide::{copy_into, wide};
#[cfg(windows)]
use crate::tray_menu;
#[cfg(not(windows))]
use crate::settings_ui::HWND;

/// Private callback message the shell posts for tray mouse events.
#[cfg(windows)]
pub const TRAY_MSG: u32 = WM_APP + 1;
#[cfg(not(windows))]
pub const TRAY_MSG: u32 = 0x8001;
/// Menu command id for quitting.
pub const CMD_QUIT: usize = 1001;
/// Menu command id for opening the settings window.
pub const CMD_SETTINGS: usize = 1002;
/// Menu command id for opening the What's New window.
pub const CMD_WHATS_NEW: usize = 1006;
/// Menu command id for checking the release feed for an update.
pub const CMD_CHECK_UPDATES: usize = 1007;

/// Menu command id that expands the notch for keyboard use.
pub const CMD_EXPAND: usize = 1008;
/// Menu command id that shows or hides the notch.
pub const CMD_TOGGLE: usize = 1009;
/// Menu command id that puts the notch back at its default position.
pub const CMD_RESET: usize = 1010;
/// Menu command id that restarts the app.
pub const CMD_RESTART: usize = 1012;
/// Menu command id that turns Invisible mode on or off.
pub const CMD_INVISIBLE: usize = 1011;
/// Menu command id that starts or stops a screen recording.
pub const CMD_RECORD: usize = 1013;
/// Command id that flips "Hide over full-screen programs" (the Spotlight action; not in the tray menu).
pub const CMD_HIDE_FULLSCREEN: usize = 1020;

#[cfg(windows)]
const TOOLTIP: &str = vnotch_core::branding::DISPLAY_NAME;
/// What the context menu shows that depends on the shell: the show/hide label.
#[derive(Clone, Copy)]
pub struct MenuState {
    /// Whether the notch is shown (the toggle then reads "Hide Notch").
    pub visible: bool,
    /// Whether Invisible mode is on (the item then reads "Disable Invisible mode" and is ticked).
    pub invisible: bool,
}

/// Owns the tray icon handle; the icon is registered against one window.
#[cfg(windows)]
pub struct Tray {
    icon: HICON,
    /// Whether `icon` came from `LoadImageW` (ours to destroy) rather than the shared stock icon.
    owned: bool,
}

#[cfg(windows)]
impl Tray {
    /// Loads the icon embedded in the executable (resource id 1, at the tray size), else `logo.ico` from `exe_dir`, else
    /// the stock application icon.
    #[must_use]
    pub fn new(exe_dir: &Path) -> Self {
        // SAFETY: the module handle is this executable's; resource id 1 is passed as MAKEINTRESOURCE, and the metrics
        // are plain reads.
        let mut icon = unsafe {
            LoadImageW(
                GetModuleHandleW(null()),
                std::ptr::without_provenance(1),
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                0,
            )
        };
        if icon.is_null() {
            let path = wide(&exe_dir.join("logo.ico").to_string_lossy());
            // SAFETY: `path` is NUL-terminated; a null instance with LR_LOADFROMFILE loads from disk.
            icon = unsafe {
                LoadImageW(
                    null_mut(),
                    path.as_ptr(),
                    IMAGE_ICON,
                    0,
                    0,
                    LR_LOADFROMFILE | LR_DEFAULTSIZE,
                )
            };
        }
        let owned = !icon.is_null();
        if !owned {
            // SAFETY: IDI_APPLICATION is a predefined resource id, valid with a null instance.
            icon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
        }
        Self { icon, owned }
    }

    fn data(&self, hwnd: HWND) -> NOTIFYICONDATAW {
        // SAFETY: NOTIFYICONDATAW is plain data; all-zero is a valid starting state.
        let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = TRAY_MSG;
        nid.hIcon = self.icon;
        copy_into(&mut nid.szTip, TOOLTIP);
        nid
    }

    /// Registers the icon; call again after the shell restarts (`TaskbarCreated`).
    pub fn add(&self, hwnd: HWND) -> bool {
        let nid = self.data(hwnd);
        // SAFETY: `nid` is fully initialized and lives across the call.
        unsafe { Shell_NotifyIconW(NIM_ADD, &raw const nid) != 0 }
    }

    /// Removes the icon from the notification area.
    pub fn remove(&self, hwnd: HWND) {
        let nid = self.data(hwnd);
        // SAFETY: `nid` identifies the icon by window and id.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &raw const nid);
        }
    }

    /// Opens the context menu at the pointer. A chosen item posts its command id to `hwnd` as `WM_COMMAND`, the same
    /// message the native menu sent.
    pub fn show_menu(hwnd: HWND, state: MenuState) {
        let owner = hwnd as usize;
        let entries = tray_menu::entries(state, crate::i18n::tr);
        runtime::post(move || tray_menu::show(owner as HWND, entries));
    }
}

#[cfg(windows)]
impl Drop for Tray {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: the handle came from `LoadImageW` and the tray is unregistered before it drops.
            unsafe { DestroyIcon(self.icon) };
        }
    }
}

/// The notification-area icon is Windows-only; this platform has no tray icon yet.
#[cfg(not(windows))]
pub struct Tray;

#[cfg(not(windows))]
impl Tray {
    /// Creates no icon on this platform.
    pub fn new(_exe_dir: &Path) -> Self {
        Self
    }

    /// No notification area here, so the icon is never registered.
    pub fn add(&self, _hwnd: HWND) -> bool {
        false
    }

    /// Nothing is registered, so nothing is removed.
    pub fn remove(&self, _hwnd: HWND) {}

    /// No context menu on this platform.
    pub fn show_menu(_hwnd: HWND, _state: MenuState) {}
}
