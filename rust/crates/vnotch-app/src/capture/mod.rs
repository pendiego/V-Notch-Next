//! Screen capture: area and full-monitor screenshots, text recognition (OCR), a colour picker and QR scans.
//!
//! Shortcuts start the work from the notch's UI thread ([`hotkeys`]). Area, text, QR and colour picks use a
//! frozen copy of the monitor under the pointer and a topmost overlay ([`overlay`]); the pixels then go to a
//! worker thread ([`jobs`]), and the result shows as a banner card ([`notice`]). A click on a card may open a
//! link or the screenshots folder ([`actions`]); nothing opens by itself and nothing touches the network.

#[cfg(windows)]
pub mod actions;
mod bitmap;
mod color;
mod geometry;
#[cfg(windows)]
pub mod hotkeys;
#[cfg(windows)]
mod jobs;
mod naming;
pub mod notice;
#[cfg(windows)]
mod ocr;
#[cfg(windows)]
mod overlay;
mod qr;
#[cfg(windows)]
mod screen;
mod session;

/// Linux stand-in for the card actions and the settings buttons that open folders or pick images.
#[cfg(not(windows))]
pub mod actions {
    use crate::banner::CardAction;
    use crate::settings_ui::{ActionCx, Notice};

    /// Card clicks do nothing on this platform yet.
    pub fn run(_action: CardAction) {}

    /// The screenshots-folder button does nothing on this platform yet.
    pub fn open_folder_action(_cx: &mut ActionCx<'_>) -> Option<Notice> {
        None
    }

    /// The OCR file button does nothing on this platform yet.
    pub fn ocr_file_action(_cx: &mut ActionCx<'_>) -> Option<Notice> {
        None
    }
}

/// Linux stand-in for the capture shortcuts, which register Win32 hotkeys.
#[cfg(not(windows))]
pub mod hotkeys {
    use vnotch_core::settings::model::NotchSettings;

    /// Shortcut registrations; none exist on this platform.
    #[derive(Default)]
    pub struct Slots;

    /// Registers nothing on this platform.
    pub unsafe fn apply(_hwnd: *mut core::ffi::c_void, _slots: &Slots, _cfg: &NotchSettings) {}

    /// Handles no hotkey on this platform.
    pub(crate) fn on_hotkey(_id: i32) {}

    /// Releases nothing on this platform.
    pub(crate) unsafe fn release(_hwnd: *mut core::ffi::c_void) {}
}

pub use actions::{ocr_file_action, open_folder_action};
#[cfg(windows)]
pub(crate) use overlay::{
    close_for_shutdown as close_overlay_for_shutdown, write_snapshot as write_overlay_snapshot,
};

/// Linux: no capture overlay window exists, so there is nothing to close.
#[cfg(not(windows))]
pub(crate) fn close_overlay_for_shutdown() {}

/// Saves and/or copies a BGRA frame (`width * height * 4` bytes, top-down) as a screenshot, as the settings say, and
/// raises the capture banner. Returns whether the buffer was a valid image.
#[cfg(windows)]
pub(crate) fn screenshot_frame(width: u32, height: u32, bgra: Vec<u8>) -> bool {
    let Some(mut bitmap) = bitmap::Bitmap::from_bgra(width, height, bgra) else {
        return false;
    };
    bitmap.make_opaque();
    jobs::screenshot(bitmap);
    true
}

/// Linux: no screenshot job exists, so a frame is never taken.
#[cfg(not(windows))]
pub(crate) fn screenshot_frame(_width: u32, _height: u32, _bgra: Vec<u8>) -> bool {
    false
}
