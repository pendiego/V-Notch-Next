//! The GPUI application, on a thread of its own, shared by every GPUI window.
//!
//! GPUI's Windows backend takes the thread that creates it as its main thread, so the notch's message loop keeps the
//! process's main thread and this one runs beside it.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, OnceLock, PoisonError, mpsc};
use std::time::Duration;

use gpui_kit::{App, QuitMode};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::log;

/// How long [`start`] waits for the thread to report whether the platform came up.
const START_TIMEOUT: Duration = Duration::from_secs(5);
/// How long [`stop`] waits for the application to close its windows.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

type Job = Box<dyn FnOnce(&mut App) + Send>;
type Started = mpsc::Sender<Result<(), String>>;

struct Runtime {
    jobs: UnboundedSender<Job>,
    /// Disconnects when the application thread ends.
    ended: Mutex<mpsc::Receiver<()>>,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// Starts the GPUI thread and waits until its platform is up.
///
/// # Errors
///
/// Returns why the platform could not be created, or a timeout message.
pub(crate) fn start() -> Result<(), String> {
    let _ = ::log::set_logger(&Forward).map(|()| ::log::set_max_level(::log::LevelFilter::Warn));
    let (jobs, queue) = unbounded_channel::<Job>();
    let (started, up) = mpsc::channel();
    let (running, ended) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("vnotch-gpui".into())
        .spawn(move || {
            let _running = running;
            run(queue, &started);
        })
        .map_err(|e| e.to_string())?;
    up.recv_timeout(START_TIMEOUT).map_err(|e| e.to_string())??;
    let runtime = Runtime { jobs, ended: Mutex::new(ended) };
    RUNTIME.set(runtime).map_err(|_| "gpui runtime already started".to_owned())
}

/// Body of the thread. GPUI panics when the platform or its D3D11 device cannot be created, so the panic is caught and
/// reported as the start error.
fn run(mut queue: UnboundedReceiver<Job>, started: &Started) {
    let up = started.clone();
    let result = catch_unwind(AssertUnwindSafe(move || {
        gpui_kit::application().with_quit_mode(QuitMode::Explicit).run(move |cx| {
            gpui_kit::init(cx);
            cx.spawn(async move |cx| {
                while let Some(job) = queue.recv().await {
                    cx.update(job);
                }
            })
            .detach();
            let _ = up.send(Ok(()));
        });
    }));
    if let Err(panic) = result {
        let reason = panic_text(panic.as_ref());
        log::error("GPUI", &format!("application thread panicked: {reason}"));
        let _ = started.send(Err(reason));
    }
}

fn panic_text(panic: &(dyn Any + Send)) -> String {
    panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// Quits the application, which closes its windows, and waits for its thread. Call from outside the GPUI thread.
pub(crate) fn stop() {
    let Some(runtime) = RUNTIME.get() else {
        return;
    };
    post(|cx| cx.quit());
    let ended = runtime.ended.lock().unwrap_or_else(PoisonError::into_inner);
    if ended.recv_timeout(STOP_TIMEOUT) == Err(mpsc::RecvTimeoutError::Timeout) {
        log::error("GPUI", "gpui shutdown timed out");
    }
}

/// Runs `f` on the GPUI thread.
pub(crate) fn post(f: impl FnOnce(&mut App) + Send + 'static) {
    if let Err(e) = try_post(f) {
        log::error("GPUI", &format!("gpui post: {e}"));
    }
}

/// Runs `f` on the GPUI thread; the error says why it cannot run there, and `f` is then dropped.
///
/// # Errors
///
/// Returns a message when the application is not running.
pub(crate) fn try_post(f: impl FnOnce(&mut App) + Send + 'static) -> Result<(), String> {
    let runtime = RUNTIME.get().ok_or("gpui runtime is not running")?;
    runtime.jobs.send(Box::new(f)).map_err(|e| e.to_string())
}

/// Sends GPUI's own warnings and errors to the app's log.
struct Forward;

impl ::log::Log for Forward {
    fn enabled(&self, metadata: &::log::Metadata<'_>) -> bool {
        metadata.level() <= ::log::Level::Warn
    }

    fn log(&self, record: &::log::Record<'_>) {
        if self.enabled(record.metadata()) {
            log::error("GPUI", &format!("{} {}: {}", record.level(), record.target(), record.args()));
        }
    }

    fn flush(&self) {}
}
