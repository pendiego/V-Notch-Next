//! The secondary windows (translation): each is a popup created on first use and then shown and
//! hidden.
//!
//! Opening goes through here from the tray or a [`Request`] queued by another window. Requests are
//! queued and then drained on the notch thread (`WM_HUB_REQUEST`), so a window never opens another
//! one while its own model is borrowed. Models never call into the hub's window table, so the hub
//! may hold it while windows are shown.
//!
//! Each window module provides a model type with `new(&NotchSettings)`, `attach(hwnd)`,
//! `open(..)`, `prepare_snapshot(..)` and a `popup::Handler` implementation, plus a `SPEC`.

pub mod snapshot;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use vnotch_core::settings::model::NotchSettings;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::log;
use crate::settings_ui::live;
use crate::translation::Translation;
use crate::window_kit::popup::{Handler, Popup, Spec};

/// Posted to the notch window when a request is queued; the notch thread then calls [`drain`].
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
    static HUB: RefCell<Hub> = RefCell::new(Hub::default());
    static REQUESTS: RefCell<Vec<Request>> = const { RefCell::new(Vec::new()) };
    /// The notch window as a `usize`, readable while the hub itself is borrowed.
    static NOTCH: Cell<usize> = const { Cell::new(0) };
}

/// A window that has been created: its model and its popup, which owns the window.
struct Slot<M> {
    model: Rc<RefCell<M>>,
    popup: Popup,
}

#[derive(Default)]
struct Hub {
    settings: Option<Rc<NotchSettings>>,
    translation: Option<Slot<Translation>>,
}

/// Binds the hub to the notch window.
pub fn install(notch: HWND, settings: &NotchSettings) {
    NOTCH.with(|n| n.set(notch as usize));
    HUB.with(|hub| hub.borrow_mut().settings = Some(Rc::new(settings.clone())));
}

/// Re-reads the live settings. The windows re-read their own settings when notified.
pub fn apply_settings() {
    let settings = live::current();
    HUB.with(|hub| hub.borrow_mut().settings = Some(Rc::new((*settings).clone())));
}

/// Queues `request` for the notch thread and wakes it.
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
    HUB.with(|hub| {
        let mut hub = hub.borrow_mut();
        report(match window {
            Window::Translation => hub.open_translation(initial),
        });
    });
}

/// Destroys the windows. Called once the message loop has ended.
pub fn shutdown() {
    drop(HUB.with(|hub| std::mem::take(&mut *hub.borrow_mut())));
}

fn report(result: Result<(), String>) {
    if let Err(e) = result {
        log::error("WINDOWS", &e);
    }
}

fn settings_of(hub: &Hub) -> Result<Rc<NotchSettings>, String> {
    hub.settings
        .clone()
        .ok_or_else(|| "windows used before install".to_owned())
}

/// Creates the window's model and popup on first use and returns the slot.
fn ensure<M: Handler + 'static>(
    slot: &mut Option<Slot<M>>,
    spec: Spec,
    make: impl FnOnce() -> Result<M, String>,
) -> Result<&Slot<M>, String> {
    if slot.is_none() {
        let model = Rc::new(RefCell::new(make()?));
        let popup = Popup::create(spec, &model)?;
        model.borrow_mut().attach(popup.hwnd())?;
        *slot = Some(Slot { model, popup });
    }
    slot.as_ref()
        .ok_or_else(|| "window slot missing".to_owned())
}

impl Hub {
    fn open_translation(&mut self, text: Option<String>) -> Result<(), String> {
        let settings = settings_of(self)?;
        let slot = ensure(&mut self.translation, crate::translation::SPEC, || {
            Translation::new(&settings)
        })?;
        slot.model.borrow_mut().open(text);
        slot.popup.show();
        Ok(())
    }
}

pub use snapshot::Snapshot;
