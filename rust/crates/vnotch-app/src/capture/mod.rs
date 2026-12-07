//! Screen capture: area and full-monitor screenshots, text recognition (OCR), a colour picker and QR scans.
//!
//! Shortcuts start the work from the notch's UI thread ([`hotkeys`]). Area, text, QR and colour picks use a
//! frozen copy of the monitor under the pointer and a topmost overlay ([`overlay`]); the pixels then go to a
//! worker thread ([`jobs`]), and the result shows as a banner card ([`notice`]). A click on a card may open a
//! link or the screenshots folder ([`actions`]); nothing opens by itself and nothing touches the network.

pub mod actions;
mod bitmap;
mod color;
mod geometry;
pub mod hotkeys;
mod jobs;
mod naming;
pub mod notice;
mod ocr;
mod overlay;
mod qr;
mod screen;
mod session;

pub use actions::{ocr_file_action, open_folder_action};
pub(crate) use overlay::{
    close_for_shutdown as close_overlay_for_shutdown, write_snapshot as write_overlay_snapshot,
};
