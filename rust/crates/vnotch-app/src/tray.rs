//! Notification-area icon and its context menu.

#[cfg(windows)]
use std::mem::{size_of, zeroed};
use std::path::Path;
#[cfg(windows)]
use std::ptr::{null, null_mut};

#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, POINT};
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, HICON, HMENU, IDI_APPLICATION,
    IMAGE_ICON, LR_DEFAULTSIZE, LR_LOADFROMFILE, LoadIconW, LoadImageW, MF_CHECKED, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, PostMessageW, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_APP, WM_NULL,
    GetSystemMetrics, SM_CXSMICON, SM_CYSMICON,
};
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

#[cfg(windows)]
use crate::i18n;
#[cfg(windows)]
use crate::wide::{copy_into, wide};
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

    /// Shows the context menu at the cursor and posts the chosen command to `hwnd`.
    pub fn show_menu(hwnd: HWND, state: MenuState) {
        let mut pt = POINT { x: 0, y: 0 };
        // SAFETY: standard popup-menu sequence on the calling UI thread; every pointer is valid.
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            append_items(menu, state);
            GetCursorPos(&raw mut pt);
            // Required so the menu dismisses when focus moves elsewhere.
            SetForegroundWindow(hwnd);
            TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                null(),
            );
            PostMessageW(hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
        }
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

/// Appends one labelled item (`key` is a locale key) to `menu`.
///
/// # Safety
/// `menu` must be a live popup menu on the calling thread.
#[cfg(windows)]
unsafe fn item(menu: HMENU, id: usize, key: &str) {
    let text = wide(&i18n::tr(key));
    // SAFETY: `menu` is live (caller contract); the label buffer outlives the call.
    unsafe { AppendMenuW(menu, MF_STRING, id, text.as_ptr()) };
}

/// Appends a separator to `menu`.
///
/// # Safety
/// `menu` must be a live popup menu on the calling thread.
#[cfg(windows)]
unsafe fn separator(menu: HMENU) {
    // SAFETY: as above; a separator takes no label buffer.
    unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, null()) };
}

/// Appends a checkable item labelled by locale key `key`, ticked when `checked`.
///
/// # Safety
/// `menu` must be a live popup menu on the calling thread.
#[cfg(windows)]
unsafe fn check_item(menu: HMENU, id: usize, key: &str, checked: bool) {
    let text = wide(&i18n::tr(key));
    let tick = if checked { MF_CHECKED } else { MF_UNCHECKED };
    // SAFETY: `menu` is live (caller contract); the label buffer outlives the call.
    unsafe { AppendMenuW(menu, MF_STRING | tick, id, text.as_ptr()) };
}

/// Appends the items in the C# `TrayIcon.ContextMenu` order (`MainWindow.xaml`). What's New and Check for
/// updates have no C# tray item; they stay after Settings, as the Rust app's own entries.
///
/// # Safety
/// `menu` must be a live popup menu on the calling thread.
#[cfg(windows)]
unsafe fn append_items(menu: HMENU, state: MenuState) {
    let toggle = if state.visible {
        "tray.hide"
    } else {
        "tray.show"
    };
    let invisible = if state.invisible {
        "settings.privacy.invisible.disable"
    } else {
        "settings.privacy.invisible.enable"
    };
    // SAFETY: forwarded caller contract for every call below.
    unsafe {
        item(menu, CMD_EXPAND, "tooltip.expand");
        item(menu, CMD_TOGGLE, toggle);
        item(menu, CMD_RESET, "tray.reset");
        item(menu, CMD_RECORD, "tray.recording");
        separator(menu);
        item(menu, CMD_SETTINGS, "tray.settings");
        item(menu, CMD_WHATS_NEW, "changelog.title");
        item(menu, CMD_CHECK_UPDATES, "tooltip.checkUpdates");
        separator(menu);
        check_item(menu, CMD_INVISIBLE, invisible, state.invisible);
        item(menu, CMD_RESTART, "tray.restart");
        separator(menu);
        item(menu, CMD_QUIT, "tray.exit");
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
