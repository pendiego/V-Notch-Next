//! Results from worker threads for a popup: workers post into a shared box and wake the window,
//! whose model takes them on [`super::popup::Event::Wake`].

use std::sync::{Arc, Mutex, PoisonError};

#[cfg(windows)]
use vnotch_rust::events::WM_VNOTCH_WAKE;
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
#[cfg(not(windows))]
type HWND = *mut std::ffi::c_void;

/// A queue of `T` filled by worker threads and drained on the window's thread.
pub struct Mailbox<T> {
    items: Arc<Mutex<Vec<T>>>,
    hwnd: isize,
}

impl<T> Clone for Mailbox<T> {
    fn clone(&self) -> Self {
        Self {
            items: Arc::clone(&self.items),
            hwnd: self.hwnd,
        }
    }
}

impl<T> Mailbox<T> {
    /// A mailbox that wakes `hwnd` (a null handle wakes nothing; offscreen models poll it).
    #[must_use]
    pub fn new(hwnd: HWND) -> Self {
        Self {
            items: Arc::new(Mutex::new(Vec::new())),
            hwnd: hwnd as isize,
        }
    }

    /// Queues `item` and wakes the window.
    pub fn post(&self, item: T) {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(item);
        #[cfg(windows)]
        if self.hwnd != 0 {
            // SAFETY: posting to a window handle; a window destroyed meanwhile makes this a no-op.
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_VNOTCH_WAKE, 0, 0);
            }
        }
    }

    /// Takes everything queued so far, oldest first.
    #[must_use]
    pub fn take(&self) -> Vec<T> {
        std::mem::take(&mut *self.items.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
