//! The secondary windows (translation): each is a Slint window created on first use and then shown
//! and hidden.
//!
//! Opening goes through here from the tray or a [`Request`] queued by another window. Requests are
//! queued from any thread and then drained on the Slint thread, which hands them to the window's
//! own module: the windows live there.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use vnotch_core::settings::model::NotchSettings;

use crate::log;
use crate::settings_ui::live;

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

static REQUESTS: Mutex<Vec<Request>> = Mutex::new(Vec::new());
static SETTINGS: Mutex<Option<Arc<NotchSettings>>> = Mutex::new(None);

/// Locks `m`; a panic while it was held leaves the data usable.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Gives the hub the settings its windows open with.
pub fn install(settings: &NotchSettings) {
    *lock(&SETTINGS) = Some(Arc::new(settings.clone()));
}

/// Re-reads the live settings and tells the open windows to do the same.
pub fn apply_settings() {
    let settings = live::current();
    *lock(&SETTINGS) = Some(Arc::new((*settings).clone()));
    crate::translation::settings_changed();
}

/// Queues `request` from any thread; the Slint thread then runs it.
pub fn request(window: Window, text: Option<String>) {
    lock(&REQUESTS).push(Request { window, text });
    // Unit tests have no Slint loop; they drain by hand.
    #[cfg(not(test))]
    crate::slint_ui::runtime::post(drain);
}

/// Runs the queued requests.
pub fn drain() {
    let pending = std::mem::take(&mut *lock(&REQUESTS));
    for item in pending {
        open(item.window, item.text);
    }
}

/// Shows `window` with `initial` text where the window takes one.
pub fn open(window: Window, initial: Option<String>) {
    #[cfg(test)]
    tests::OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let Some(settings) = lock(&SETTINGS).clone() else {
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
    *lock(&SETTINGS) = None;
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{Window, drain, request};

    /// How many times [`super::open`] ran.
    pub(super) static OPENED: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn a_request_from_another_thread_opens_once() {
        let before = OPENED.load(Ordering::Relaxed);
        std::thread::spawn(|| request(Window::Translation, Some("hi".into())))
            .join()
            .unwrap_or_default();
        drain();
        drain();
        assert_eq!(OPENED.load(Ordering::Relaxed) - before, 1);
    }
}
