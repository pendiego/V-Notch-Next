//! Webcam capture for the Camera page: a worker thread owns the capture engine and publishes the newest BGRA frame.
//!
//! Frames cycle through two recycled buffers, so a running preview copies each frame once and allocates nothing.

use std::sync::Arc;
#[cfg(windows)]
use std::sync::Mutex;
#[cfg(windows)]
use std::thread;
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;

#[cfg(windows)]
use vnotch_core::VnCoreError;
#[cfg(windows)]
use vnotch_core::webcam::WebcamFrameKind;
#[cfg(windows)]
use vnotch_rust::events::{EventQueue, WM_VNOTCH_WAKE};
#[cfg(windows)]
use vnotch_rust::sys::webcam::capture::{
    CaptureStartConfig, WebcamCaptureEngine, WebcamEventSink, WebcamSessionEvent,
};

#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::media_feed::Doorbell;

/// Safety wakeup while a session runs; frames, failures and commands wake the worker at once.
#[cfg(windows)]
const SESSION_WAIT: Duration = Duration::from_millis(250);
/// Capacity of the queue the capture engine publishes frame and failure events to.
#[cfg(windows)]
const EVENT_CAPACITY: usize = 64;
/// Events drained per poll.
#[cfg(windows)]
const EVENT_BATCH: usize = 64;
/// `stop_mode` of an immediate stop.
#[cfg(windows)]
const STOP_IMMEDIATE: u32 = 0;
/// `stop_mode` of a graceful stop, which lets the reader drain before the device closes.
#[cfg(windows)]
const STOP_GRACEFUL: u32 = 1;

/// Where the capture session is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CameraStatus {
    /// No session.
    #[default]
    Idle,
    /// The device is opening; no frame has arrived yet.
    Starting,
    /// Frames are arriving.
    Active,
    /// The device could not be opened, or failed while running; carries the diagnostic.
    Failed(String),
}

/// One CPU frame in `BGRA8`.
#[derive(Debug)]
pub struct CameraFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bytes per row.
    pub stride: u32,
    /// Pixels: at least `stride * height` bytes.
    pub bgra: Vec<u8>,
    /// Increases with every published frame, so the page uploads each frame once.
    pub seq: u64,
}

/// What the Camera page shows: the session status and the newest frame, if any.
#[derive(Debug, Clone, Default)]
pub struct CameraView {
    /// Session status.
    pub status: CameraStatus,
    /// Newest frame of the running session.
    pub frame: Option<Arc<CameraFrame>>,
    /// Increases with every failure, so the page reacts to each one once.
    pub failures: u64,
}

#[cfg(windows)]
enum Command {
    Start(String),
    Stop { graceful: bool },
}

/// State shared by the UI thread and the worker.
#[cfg(windows)]
struct Shared {
    command: Mutex<Option<Command>>,
    view: Mutex<CameraView>,
    /// Frame and failure events of the capture engine.
    events: Arc<EventQueue<WebcamSessionEvent>>,
    /// Rung by commands to wake the worker.
    bell: Doorbell,
}

#[cfg(windows)]
impl Shared {
    fn new() -> Self {
        Self {
            command: Mutex::new(None),
            view: Mutex::new(CameraView::default()),
            events: Arc::new(EventQueue::new(EVENT_CAPACITY, 0, WM_VNOTCH_WAKE)),
            bell: Doorbell::new(),
        }
    }
}

/// Owns the camera worker thread; cheap to query from the UI thread.
#[cfg(windows)]
pub struct CameraFeed {
    shared: Arc<Shared>,
}

#[cfg(windows)]
impl CameraFeed {
    /// Starts the idle worker thread.
    #[must_use]
    pub fn start() -> Self {
        let shared = Arc::new(Shared::new());
        let worker_shared = Arc::clone(&shared);
        thread::spawn(move || Worker::new(&worker_shared).run());
        Self { shared }
    }

    /// The session status and newest frame.
    #[must_use]
    pub fn view(&self) -> CameraView {
        self.shared
            .view
            .lock()
            .map_or_else(|_| CameraView::default(), |v| v.clone())
    }

    /// Whether the camera is opening or delivering frames (the LED is on).
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.shared
            .view
            .lock()
            .is_ok_and(|v| matches!(v.status, CameraStatus::Starting | CameraStatus::Active))
    }

    /// Opens `device_id` (empty for the first camera). Returns immediately; the outcome arrives in [`Self::view`].
    pub fn request_start(&self, device_id: &str) {
        self.send(Command::Start(device_id.to_owned()));
    }

    /// Closes the session at once (`DetachForSafeStop`). Returns immediately.
    pub fn request_stop(&self) {
        self.send(Command::Stop { graceful: false });
    }

    /// Closes the session after the reader drains (`TryBeginGracefulStop`). Returns immediately.
    pub fn request_graceful_stop(&self) {
        self.send(Command::Stop { graceful: true });
    }

    /// Starts `device_id` and waits up to `timeout` for the first frame or a failure; used by the offscreen snapshot.
    #[must_use]
    pub fn start_and_wait(&self, device_id: &str, timeout: Duration) -> CameraView {
        self.request_start(device_id);
        let deadline = Instant::now() + timeout;
        loop {
            let view = self.view();
            let settled = view.frame.is_some() || matches!(view.status, CameraStatus::Failed(_));
            if settled || Instant::now() >= deadline {
                return view;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn send(&self, command: Command) {
        if let Ok(mut slot) = self.shared.command.lock() {
            *slot = Some(command);
        }
        self.shared.bell.ring();
    }
}

#[cfg(windows)]
/// The worker's capture engine, its session generation and the recycled frame buffers.
struct Worker<'a> {
    shared: &'a Shared,
    engine: Arc<WebcamCaptureEngine>,
    /// Generation of the running session, or `None` when no session runs.
    generation: Option<u64>,
    /// The frame published before the current one; its buffer is reused once the page lets go of it.
    previous: Option<Arc<CameraFrame>>,
    /// A buffer left over from a frame that could not be acquired.
    spare: Vec<u8>,
    seq: u64,
}

#[cfg(windows)]
impl<'a> Worker<'a> {
    fn new(shared: &'a Shared) -> Self {
        let events = Arc::clone(&shared.events);
        Self {
            shared,
            engine: Arc::new(WebcamCaptureEngine::new(WebcamEventSink::Local(events))),
            generation: None,
            previous: None,
            spare: Vec::new(),
            seq: 0,
        }
    }

    fn run(mut self) {
        loop {
            match take_command(self.shared) {
                Some(Command::Start(device_id)) => self.start_session(&device_id),
                Some(Command::Stop { graceful }) => self.stop_session(graceful),
                None => {}
            }
            self.drain_events();
            // Frames, failures and commands wake this wait; a running session also gets a safety wakeup.
            let safety = self.generation.is_some().then_some(SESSION_WAIT);
            self.shared.bell.wait_with(&self.shared.events, safety);
        }
    }

    fn publish(&self, status: CameraStatus, frame: Option<Arc<CameraFrame>>, failed: bool) {
        if let Ok(mut view) = self.shared.view.lock() {
            view.status = status;
            view.frame = frame;
            view.failures += u64::from(failed);
        }
    }

    fn start_session(&mut self, device_id: &str) {
        self.engine.stop(STOP_IMMEDIATE);
        let cfg = CaptureStartConfig {
            device_id: (!device_id.is_empty()).then(|| device_id.to_owned()),
            ..CaptureStartConfig::default()
        };
        match self.engine.start(cfg) {
            Ok(generation) => {
                log::info(
                    "CAMERA",
                    &format!("start requested device='{device_id}' generation={generation}"),
                );
                self.generation = Some(generation);
                self.publish(CameraStatus::Starting, None, false);
            }
            Err(e) => {
                let message = e.to_string();
                log::error("CAMERA", &format!("start failed: {message}"));
                self.generation = None;
                self.publish(CameraStatus::Failed(message), None, true);
            }
        }
    }

    fn stop_session(&mut self, graceful: bool) {
        self.engine.stop(if graceful {
            STOP_GRACEFUL
        } else {
            STOP_IMMEDIATE
        });
        self.generation = None;
        self.publish(CameraStatus::Idle, None, false);
        log::info("CAMERA", &format!("stopped graceful={graceful}"));
    }

    /// Handles the queued capture events of the running session; events of older sessions are ignored.
    fn drain_events(&mut self) {
        let mut frame_ready = false;
        for event in self.engine.drain_local_events(EVENT_BATCH) {
            match event {
                WebcamSessionEvent::FrameReady { generation } => {
                    frame_ready |= Some(generation) == self.generation;
                }
                WebcamSessionEvent::Failed {
                    generation,
                    message,
                } if Some(generation) == self.generation => {
                    log::error("CAMERA", &format!("capture failed: {message}"));
                    self.engine.stop(STOP_IMMEDIATE);
                    self.generation = None;
                    self.publish(CameraStatus::Failed(message), None, true);
                    return;
                }
                WebcamSessionEvent::Failed { .. } => {}
            }
        }
        if frame_ready {
            self.present_frame();
        }
    }

    /// Copies the newest CPU frame into a recycled buffer and publishes it.
    fn present_frame(&mut self) {
        let mut buffer = self.recycled_buffer();
        let Some((width, height, stride)) = acquire_cpu_frame(&self.engine, &mut buffer) else {
            self.spare = buffer;
            return;
        };
        self.seq += 1;
        let frame = Arc::new(CameraFrame {
            width,
            height,
            stride,
            bgra: buffer,
            seq: self.seq,
        });
        let first = self
            .shared
            .view
            .lock()
            .is_ok_and(|v| v.status != CameraStatus::Active);
        if first {
            log::info("CAMERA", &format!("preview {width}x{height}"));
        }
        let shown = self.shared.view.lock().ok().and_then(|mut view| {
            view.status = CameraStatus::Active;
            view.frame.replace(Arc::clone(&frame))
        });
        self.previous = shown;
    }

    /// A leftover buffer, or the previous frame's buffer when the page no longer holds it, or a fresh one.
    fn recycled_buffer(&mut self) -> Vec<u8> {
        if self.spare.capacity() > 0 {
            return std::mem::take(&mut self.spare);
        }
        self.previous
            .take()
            .and_then(|frame| Arc::try_unwrap(frame).ok())
            .map_or_else(Vec::new, |frame| frame.bgra)
    }
}

#[cfg(windows)]
fn take_command(shared: &Shared) -> Option<Command> {
    shared.command.lock().ok()?.take()
}

#[cfg(windows)]
/// Copies the front CPU frame into `buffer`, growing it once if needed; returns `(width, height, stride)`.
/// GPU and fallback frames are skipped.
fn acquire_cpu_frame(
    engine: &WebcamCaptureEngine,
    buffer: &mut Vec<u8>,
) -> Option<(u32, u32, u32)> {
    let mut grown = false;
    loop {
        match engine.acquire_frame(0, Some(buffer.as_mut_slice())) {
            Ok(frame) if frame.kind == WebcamFrameKind::CpuReady => {
                let width = u32::try_from(frame.width).ok()?;
                let height = u32::try_from(frame.height).ok()?;
                let stride = u32::try_from(frame.stride).ok()?;
                let len = usize::try_from(u64::from(stride) * u64::from(height)).ok()?;
                return (width > 0 && height > 0 && buffer.len() >= len)
                    .then_some((width, height, stride));
            }
            Ok(_) => return None,
            Err(VnCoreError::BufferTooSmall { required }) if !grown => {
                grown = true;
                buffer.resize(usize::try_from(required).ok()?, 0);
            }
            Err(e) => {
                log::error("CAMERA", &format!("frame acquire failed: {e}"));
                return None;
            }
        }
    }
}

/// Camera capture needs the Windows capture engine; on this platform the session never starts.
#[cfg(not(windows))]
pub struct CameraFeed {
    view: CameraView,
}

#[cfg(not(windows))]
impl CameraFeed {
    /// An inert feed whose view reports the capture backend as unavailable.
    #[must_use]
    pub fn start() -> Self {
        Self {
            view: CameraView {
                status: CameraStatus::Failed(
                    "camera capture is unavailable on this platform".to_owned(),
                ),
                ..CameraView::default()
            },
        }
    }

    /// The session status and newest frame.
    #[must_use]
    pub fn view(&self) -> CameraView {
        self.view.clone()
    }

    /// Whether the camera is opening or delivering frames (the LED is on).
    #[must_use]
    pub fn is_running(&self) -> bool {
        false
    }

    /// No capture backend on this platform; the request is dropped.
    pub fn request_start(&self, _device_id: &str) {}

    /// No capture backend on this platform; nothing to stop.
    pub fn request_stop(&self) {}

    /// No capture backend on this platform; nothing to stop.
    pub fn request_graceful_stop(&self) {}

    /// Returns the unavailable view at once.
    #[must_use]
    pub fn start_and_wait(&self, _device_id: &str, _timeout: Duration) -> CameraView {
        self.view()
    }
}
