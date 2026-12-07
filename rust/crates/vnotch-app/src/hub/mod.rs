//! The secondary windows (translation): each is a Slint window created on first use and then shown
//! and hidden.
//!
//! Opening goes through here from the tray or a [`Request`] queued by another window. Requests are
//! queued and then drained on the notch thread (`WM_HUB_REQUEST`), which hands them to the window's
//! own module: the windows live on the Slint thread.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::log;
use crate::settings_ui::live;

/// Posted to the notch window when a request is queued; the notch thread then calls [`drain`].
#[cfg(windows)]
pub const WM_HUB_REQUEST: u32 = WM_APP + 0x20;

/// One of the secondary windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    /// Text translation.
    Translation,
}

impl Window {
    /// The window named by a command-line key: `translation`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        key.eq_ignore_ascii_case("translation")
            .then_some(Self::Translation)
    }
}

/// A window the hub should show, with the text for its input when it takes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The window to show.
    pub window: Window,
    /// Initial input text.
    pub text: Option<String>,
}

thread_local! {
    static REQUESTS: RefCell<Vec<Request>> = const { RefCell::new(Vec::new()) };
    /// The notch window as a `usize`, readable while the hub itself is borrowed.
    static NOTCH: Cell<usize> = const { Cell::new(0) };
}

thread_local! {
    static SETTINGS: RefCell<Option<Rc<NotchSettings>>> = const { RefCell::new(None) };
}

/// Binds the hub to the notch window.
#[cfg(windows)]
pub fn install(notch: HWND, settings: &NotchSettings) {
    NOTCH.with(|n| n.set(notch as usize));
    SETTINGS.with(|s| *s.borrow_mut() = Some(Rc::new(settings.clone())));
}

/// Re-reads the live settings and tells the open windows to do the same.
pub fn apply_settings() {
    let settings = live::current();
    SETTINGS.with(|s| *s.borrow_mut() = Some(Rc::new((*settings).clone())));
    crate::translation::settings_changed();
}

/// Queues `request` for the notch thread and wakes it.
#[cfg(windows)]
pub fn request(window: Window, text: Option<String>) {
    REQUESTS.with(|queue| queue.borrow_mut().push(Request { window, text }));
    let notch = NOTCH.with(Cell::get) as HWND;
    if !notch.is_null() {
        // SAFETY: posting to the notch window, which is alive for the whole process.
        unsafe {
            PostMessageW(notch, WM_HUB_REQUEST, 0, 0);
        }
    }
}

/// Runs the queued requests. Called on the notch thread for each `WM_HUB_REQUEST`.
pub fn drain() {
    let pending = REQUESTS.with(|queue| std::mem::take(&mut *queue.borrow_mut()));
    for item in pending {
        open(item.window, item.text);
    }
}

/// Shows `window` with `initial` text where the window takes one.
pub fn open(window: Window, initial: Option<String>) {
    let Some(settings) = SETTINGS.with(|s| s.borrow().clone()) else {
        log::error("WINDOWS", "windows used before install");
        return;
    };
    match window {
        Window::Translation => crate::translation::show((*settings).clone(), initial),
    }
}

/// Forgets the settings. Called once the message loop has ended; the windows themselves close with
/// the Slint runtime.
pub fn shutdown() {
    SETTINGS.with(|s| *s.borrow_mut() = None);
}

/// Queues a window request for the notch thread: Windows-only; this platform has no hub window yet.
#[cfg(not(windows))]
pub fn request(_window: Window, _text: Option<String>) {}
