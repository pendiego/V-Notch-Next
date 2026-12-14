//! The Slint event loop, on a thread of its own, shared by every Slint window.
//!
//! Winit allows an event loop off the main thread only with `with_any_thread`, so the notch's
//! message loop keeps the main thread and this loop runs beside it.

use std::sync::mpsc;
use std::time::Duration;

#[cfg(windows)]
use slint::winit_030::{EventLoopBuilder, SlintEvent, winit};
#[cfg(windows)]
use winit::platform::windows::EventLoopBuilderExtWindows;

use crate::log;

/// How long [`start`] waits for the loop thread to report whether its backend came up.
const START_TIMEOUT: Duration = Duration::from_secs(5);
/// How long [`stop`] waits for the loop thread to close its windows.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// Starts the Slint event loop thread and waits until its backend is selected.
///
/// # Errors
///
/// Returns the reason the backend could not be created, or a timeout message.
pub(crate) fn start() -> Result<(), String> {
    let (tx, rx) = mpsc::channel::<Result<(), String>>();
    std::thread::Builder::new()
        .name("vnotch-slint".into())
        .spawn(move || run(&tx))
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(START_TIMEOUT) {
        Ok(result) => result,
        Err(e) => Err(e.to_string()),
    }
}

/// Body of the loop thread on Linux: installs the layer-shell platform, reports the outcome, then runs until quit.
#[cfg(not(windows))]
fn run(tx: &mpsc::Sender<Result<(), String>>) {
    let platform = match super::layer::LayerPlatform::new() {
        Ok(platform) => platform,
        Err(e) => {
            let _ = tx.send(Err(e));
            return;
        }
    };
    if let Err(e) = slint::platform::set_platform(Box::new(platform)) {
        let _ = tx.send(Err(e.to_string()));
        return;
    }
    let _ = tx.send(Ok(()));
    if let Err(e) = slint::run_event_loop_until_quit() {
        log::error("SLINT", &format!("slint event loop: {e}"));
    }
    finished::signal();
}

/// Body of the loop thread: selects the winit backend, reports the outcome, then runs until quit.
#[cfg(windows)]
fn run(tx: &mpsc::Sender<Result<(), String>>) {
    let mut builder: EventLoopBuilder =
        winit::event_loop::EventLoop::<SlintEvent>::with_user_event();
    builder.with_any_thread(true);
    // The manifest and `main` already declare PerMonitorV2 awareness.
    builder.with_dpi_aware(false);
    builder.with_msg_hook(|msg| crate::settings_ui::msg_hook(msg.cast()));
    // The GL renderer pulls the GPU driver's OpenGL stack into the process (idle RSS 190 -> 79 MB with software).
    if let Err(e) = slint::BackendSelector::new()
        .renderer_name("software".into())
        .with_winit_event_loop_builder(builder)
        .with_winit_window_attributes_hook(crate::notch_ui::window_attributes)
        .select()
    {
        let _ = tx.send(Err(e.to_string()));
        return;
    }
    let _ = tx.send(Ok(()));
    if let Err(e) = slint::run_event_loop_until_quit() {
        log::error("SLINT", &format!("slint event loop: {e}"));
    }
}

/// Lets the Linux `main` block until the Slint loop thread has quit (Windows keeps the main thread in its message loop).
#[cfg(not(windows))]
mod finished {
    use std::sync::{Condvar, Mutex};

    static DONE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

    pub(super) fn signal() {
        *DONE.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        DONE.1.notify_all();
    }

    pub(super) fn wait() {
        let mut done = DONE.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while !*done {
            done = DONE.1.wait(done).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

/// Blocks until the Slint loop thread has quit.
#[cfg(not(windows))]
pub(crate) fn wait() {
    finished::wait();
}

/// Asks the Slint loop to close its windows and quit, and waits until the notch is closed (tray icon removed, shortcuts
/// released). Does not join the thread: the process is exiting. Call from outside the Slint thread.
pub(crate) fn stop() {
    let (tx, rx) = mpsc::channel::<()>();
    let posted = try_post(move || {
        crate::settings_ui::close_slint_for_shutdown();
        crate::changelog_window::close_for_shutdown();
        crate::capture::close_overlay_for_shutdown();
        crate::translation::close_for_shutdown();
        crate::spotlight_ui::close_for_shutdown();
        crate::notch_ui::close_for_shutdown();
        let _ = tx.send(());
        let _ = slint::quit_event_loop();
    });
    match posted {
        Err(e) => log::error("SLINT", &format!("slint post: {e}")),
        Ok(()) if rx.recv_timeout(STOP_TIMEOUT).is_err() => {
            log::error("SLINT", "slint shutdown timed out");
        }
        Ok(()) => {}
    }
}

/// Runs `f` on the Slint loop thread.
pub(crate) fn post(f: impl FnOnce() + Send + 'static) {
    if let Err(e) = try_post(f) {
        log::error("SLINT", &format!("slint post: {e}"));
    }
}

/// Runs `f` on the Slint loop thread; the error says why it cannot run there, and `f` is then dropped.
///
/// # Errors
///
/// Returns a message when the loop is not running.
pub(crate) fn try_post(f: impl FnOnce() + Send + 'static) -> Result<(), String> {
    slint::invoke_from_event_loop(f).map_err(|e| e.to_string())
}
