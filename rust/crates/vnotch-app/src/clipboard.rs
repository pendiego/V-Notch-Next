//! Plain-text clipboard access (`CF_UNICODETEXT`) for the popup windows.

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

/// The clipboard's text, or `None` when it holds no text or cannot be opened.
#[must_use]
pub fn get_text() -> Option<String> {
    // SAFETY: the clipboard is opened, read and closed on this call; the locked memory is read
    // up to its NUL terminator and unlocked before the clipboard is closed.
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return None;
        }
        let text = read_locked();
        CloseClipboard();
        text
    }
}

/// # Safety
/// The caller must hold the clipboard open.
unsafe fn read_locked() -> Option<String> {
    // SAFETY: the handle is only dereferenced between GlobalLock and GlobalUnlock, and never past
    // the size of its block, so text without a terminator cannot be over-read.
    unsafe {
        let handle = GetClipboardData(u32::from(CF_UNICODETEXT));
        if handle.is_null() {
            return None;
        }
        let capacity = GlobalSize(handle) / std::mem::size_of::<u16>();
        let ptr = GlobalLock(handle).cast::<u16>();
        if ptr.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(ptr, capacity);
        let len = units.iter().position(|&u| u == 0).unwrap_or(capacity);
        let text = String::from_utf16_lossy(&units[..len]);
        GlobalUnlock(handle);
        Some(text)
    }
}

/// Replaces the clipboard's contents with `text`. Returns whether the clipboard accepted it.
#[must_use]
pub fn set_text(text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = units.len() * std::mem::size_of::<u16>();
    // SAFETY: the global block is allocated, filled and unlocked before ownership passes to the
    // clipboard; on failure it is freed here. The clipboard is opened and closed within the call.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if block.is_null() {
            return false;
        }
        let dst = GlobalLock(block).cast::<u16>();
        if dst.is_null() {
            GlobalFree(block);
            return false;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
        GlobalUnlock(block);
        if OpenClipboard(null_mut()) == 0 {
            GlobalFree(block);
            return false;
        }
        EmptyClipboard();
        let stored = !SetClipboardData(u32::from(CF_UNICODETEXT), block).is_null();
        CloseClipboard();
        if !stored {
            GlobalFree(block);
        }
        stored
    }
}
