//! The Slint event loop, on a thread of its own, shared by every Slint window.
//!
//! Winit allows an event loop off the main thread only with `with_any_thread`, so the notch's
//! message loop keeps the main thread and this loop runs beside it.

use std::sync::mpsc;
use std::time::Duration;

use slint::winit_030::{EventLoopBuilder, SlintEvent, winit};
use winit::platform::windows::EventLoopBuilderExtWindows;

use crate::log;

/// How long [`start`] waits for the loop thread to report whether its backend came up.
const START_TIMEOUT: Duration = Duration::from_secs(5);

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

/// Body of the loop thread: selects the winit backend, reports the outcome, then runs until quit.
fn run(tx: &mpsc::Sender<Result<(), String>>) {
    let mut builder: EventLoopBuilder =
        winit::event_loop::EventLoop::<SlintEvent>::with_user_event();
    builder.with_any_thread(true);
    // The manifest and `main` already declare PerMonitorV2 awareness.
    builder.with_dpi_aware(false);
    builder.with_msg_hook(|msg| crate::settings_ui::msg_hook(msg.cast()));
    if let Err(e) = slint::BackendSelector::new()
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

/// Asks the Slint loop to close its windows and quit. Does not join the thread: the process is exiting.
pub(crate) fn stop() {
    post(|| {
        crate::settings_ui::close_slint_for_shutdown();
        crate::changelog_window::close_for_shutdown();
        crate::capture::close_overlay_for_shutdown();
        crate::translation::close_for_shutdown();
        crate::spotlight_ui::close_for_shutdown();
        crate::notch_ui::close_for_shutdown();
        let _ = slint::quit_event_loop();
    });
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
