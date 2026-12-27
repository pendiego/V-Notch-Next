//! Runs the speech worker process (`OpenVINO` on Intel NPU, or Whisper on Vulkan GPU / CPU) on a recording.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::speech::{Backend, Layout, SAMPLE_RATE, clean_transcript, to_mono_16k};

use super::hardware;
use crate::log;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long the engine may run before it is killed, on top of [`TIMEOUT_PER_AUDIO_SECOND`] per second of audio.
const TIMEOUT_BASE: Duration = Duration::from_secs(60);
/// Engine time allowed per second of recording for the small model, which runs near real time on a slow CPU.
const TIMEOUT_PER_AUDIO_SECOND: Duration = Duration::from_secs(2);
/// Model bytes per extra multiple of [`TIMEOUT_PER_AUDIO_SECOND`]: medium and large run about three times slower.
const TIMEOUT_MODEL_STEP: u64 = 150_000_000;
/// How long a worker may take to load its pipeline or model, counted from the start of the recording. The first
/// compile on an NPU takes about 75 s (the install does it ahead); a cached load or GPU/CPU load takes ~1-3 s.
const LOAD_TIMEOUT: Duration = Duration::from_secs(180);
/// Request kinds: the byte before each audio block sent to a worker. A partial is answered with one line and the
/// worker keeps waiting; the final one is answered and the worker exits.
const KIND_PARTIAL: u8 = 0;
pub(super) const KIND_FINAL: u8 = 1;
/// Pause between the end of one partial transcript and the next request.
const PARTIAL_EVERY: Duration = Duration::from_secs(1);
/// A partial transcribes at most this much of the newest audio, so each one stays fast.
const PARTIAL_WINDOW_SECS: usize = 30;
/// Shortest audio, in 16 kHz samples, worth a partial (0.5 s).
const PARTIAL_MIN: usize = 8_000;

pub(super) struct Options {
    pub(super) backend: Backend,
    /// The ggml model file (Whisper engines) or the OpenVINO model folder.
    pub(super) model_path: PathBuf,
    /// The model's size in bytes; it scales the transcription timeout.
    pub(super) model_bytes: u64,
    /// Spoken language code, or `auto`.
    pub(super) language: String,
}

/// A dictation's engine, started when the recording starts.
pub(super) enum Pending {
    /// A speech worker loading its pipeline or model while the user talks. Dropping it kills the worker.
    Worker { backend: Backend, worker: Worker },
    Failed,
}

/// Whether the engine gives text while the recording still runs.
pub(super) enum LivePartials {
    Loading,
    Available,
    Unavailable,
}

pub(super) struct Worker {
    pub(super) child: Child,
    /// Encoded requests for the writer thread that owns the worker's stdin, so no caller blocks on the pipe.
    requests: Option<mpsc::SyncSender<Vec<u8>>>,
    messages: Receiver<Message>,
    /// The device the pipeline loaded on, once the worker said so.
    device: Option<String>,
    started: Instant,
    /// A partial request is out and its line has not come back.
    in_flight: bool,
    /// When the last partial request went out.
    last_partial: Instant,
    /// Set once a partial failed, so none is asked again.
    partials_failed: bool,
}

enum Message {
    /// The `ready <DEVICE>` line.
    Ready(String),
    /// A transcript line (one per request), sent before the worker frees its pipeline, so nobody waits for that
    /// teardown.
    Text(String),
    /// The output ended before it said anything.
    Closed,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts the engine for a dictation that is about to record.
pub(super) fn prepare(layout: &Layout, options: &Options) -> Pending {
    let backend = options.backend;
    let started = match backend {
        Backend::OpenVino => spawn_worker(layout, options, true),
        Backend::WhisperVulkan => {
            spawn_whisper_worker(layout, options, Backend::WhisperVulkan, true)
        }
        Backend::WhisperCpp => spawn_whisper_worker(layout, options, Backend::WhisperCpp, false),
    };
    started.map_or(Pending::Failed, |worker| Pending::Worker { backend, worker })
}

/// Starts the OpenVINO worker, hidden. With `piped` its stdin and stdout are connected, else they are null.
pub(super) fn spawn_worker(
    layout: &Layout,
    options: &Options,
    piped: bool,
) -> Result<Worker, &'static str> {
    spawn_with_args(
        [
            OsStr::new(super::openvino::WORKER_FLAG),
            layout.engine_dir(Backend::OpenVino).as_os_str(),
            options.model_path.as_os_str(),
            layout.ov_cache_dir().as_os_str(),
            OsStr::new(&options.language),
        ],
        piped,
    )
}

/// Starts the Whisper worker for `backend` (`use_gpu` selects Vulkan GPU vs CPU mode).
fn spawn_whisper_worker(
    layout: &Layout,
    options: &Options,
    backend: Backend,
    use_gpu: bool,
) -> Result<Worker, &'static str> {
    let threads = hardware::cpu_threads(use_gpu).to_string();
    let mode = if use_gpu { "gpu" } else { "cpu" };
    spawn_with_args(
        [
            OsStr::new(super::whisper_worker::WORKER_FLAG),
            layout.engine_dir(backend).as_os_str(),
            options.model_path.as_os_str(),
            OsStr::new(&options.language),
            OsStr::new(mode),
            OsStr::new(&threads),
        ],
        true,
    )
}

pub(super) fn spawn_gpu_warm_up(
    layout: &Layout,
    options: &Options,
) -> Result<Worker, &'static str> {
    let worker = spawn_whisper_worker(layout, options, Backend::WhisperVulkan, true)?;
    let silence = vec![0_i16; usize::try_from(SAMPLE_RATE).unwrap_or(16_000)];
    worker
        .try_send(KIND_FINAL, &silence)
        .map_err(|_| "speech.error.engine")?;
    Ok(worker)
}

pub(super) fn worker_exe() -> Result<std::path::PathBuf, &'static str> {
    if let Some(exe) = std::env::var_os("VNOTCH_SPEECH_WORKER_EXE") {
        return Ok(exe.into());
    }
    std::env::current_exe().map_err(|e| {
        log::error("SPEECH", &format!("own exe unknown: {e}"));
        "speech.error.engine"
    })
}

fn spawn_with_args<'a>(
    args: impl IntoIterator<Item = &'a OsStr>,
    piped: bool,
) -> Result<Worker, &'static str> {
    let pipe_io = |on: bool| if on { Stdio::piped() } else { Stdio::null() };
    let mut child = Command::new(worker_exe()?)
        .args(args)
        .stdin(pipe_io(piped))
        .stdout(pipe_io(piped))
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| {
            log::error("SPEECH", &format!("worker not started: {e}"));
            "speech.error.engine"
        })?;
    let (request_tx, request_rx) = mpsc::sync_channel::<Vec<u8>>(1);
    let requests = match child.stdin.take() {
        Some(stdin) => {
            if thread::Builder::new()
                .name("speech-worker-in".to_owned())
                .spawn(move || write_requests(stdin, &request_rx))
                .is_err()
            {
                let _ = child.kill();
                let _ = child.wait();
                return Err("speech.error.engine");
            }
            Some(request_tx)
        }
        None => None,
    };
    let (tx, messages) = mpsc::channel();
    if let Some(stdout) = child.stdout.take()
        && thread::Builder::new()
            .name("speech-worker-out".to_owned())
            .spawn(move || forward(stdout, &tx))
            .is_err()
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err("speech.error.engine");
    }
    Ok(Worker {
        child,
        requests,
        messages,
        device: None,
        started: Instant::now(),
        in_flight: false,
        last_partial: Instant::now(),
        partials_failed: false,
    })
}

/// Writes each request to the worker's stdin. Ends when the sender is dropped or the pipe breaks (the worker was
/// killed), which is how a stalled write is released.
fn write_requests(mut stdin: ChildStdin, requests: &Receiver<Vec<u8>>) {
    while let Ok(data) = requests.recv() {
        if let Err(e) = stdin.write_all(&data).and_then(|()| stdin.flush()) {
            log::error("SPEECH", &format!("worker input: {e}"));
            return;
        }
    }
}

/// Relays the worker's output: the ready line, then one transcript line per request, then the end.
fn forward(stdout: impl Read, tx: &mpsc::Sender<Message>) {
    let mut lines = BufReader::new(stdout).lines();
    let Some(Ok(ready)) = lines.next() else {
        let _ = tx.send(Message::Closed);
        return;
    };
    let _ = tx.send(Message::Ready(ready.trim().to_owned()));
    for line in lines {
        let Ok(text) = line else { break };
        if tx.send(Message::Text(text)).is_err() {
            return;
        }
    }
    let _ = tx.send(Message::Closed);
}

impl Worker {
    /// Waits until the pipeline is loaded (`timeout` counted from the worker's start). Returns the device name.
    pub(super) fn wait_ready(&mut self, timeout: Duration) -> Result<&str, &'static str> {
        if self.device.is_some() {
            return Ok(self.device.as_deref().unwrap_or_default());
        }
        let left = timeout.saturating_sub(self.started.elapsed());
        match self.messages.recv_timeout(left) {
            Ok(Message::Ready(line)) => Ok(self.device.insert(line).as_str()),
            Ok(_) | Err(RecvTimeoutError::Disconnected) => {
                log::error("SPEECH", "worker ended before it was ready");
                Err("speech.error.engine")
            }
            Err(RecvTimeoutError::Timeout) => {
                log::error("SPEECH", "worker load timed out");
                Err("speech.error.timeout")
            }
        }
    }

    /// Encodes one request: its kind, the sample count and the samples as `f32`.
    fn encode(kind: u8, pcm: &[i16]) -> Vec<u8> {
        let mut data = Vec::with_capacity(5 + pcm.len() * 4);
        data.push(kind);
        data.extend_from_slice(&u32::try_from(pcm.len()).unwrap_or(u32::MAX).to_le_bytes());
        for &s in pcm {
            data.extend_from_slice(&(f32::from(s) / 32_768.0).to_le_bytes());
        }
        data
    }

    /// Queues a request for the writer thread; never blocks. Fails when the queue is full or the worker is gone.
    fn try_send(&self, kind: u8, pcm: &[i16]) -> Result<(), mpsc::TrySendError<Vec<u8>>> {
        let Some(requests) = &self.requests else {
            return Err(mpsc::TrySendError::Disconnected(Vec::new()));
        };
        requests.try_send(Self::encode(kind, pcm))
    }

    /// Queues a request, waiting for room until `deadline`.
    fn send_by(&self, kind: u8, pcm: &[i16], deadline: Instant) -> Result<(), &'static str> {
        let mut data = Self::encode(kind, pcm);
        let requests = self.requests.as_ref().ok_or("speech.error.engine")?;
        loop {
            match requests.try_send(data) {
                Ok(()) => return Ok(()),
                Err(mpsc::TrySendError::Disconnected(_)) => return Err("speech.error.engine"),
                Err(mpsc::TrySendError::Full(back)) => {
                    if Instant::now() >= deadline {
                        log::error("SPEECH", "worker killed: timeout");
                        return Err("speech.error.timeout");
                    }
                    data = back;
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    /// Sends the final audio and waits for the transcript, `timeout` at most. A partial still running is answered
    /// first and its line dropped.
    fn transcribe(&mut self, pcm: &[i16], timeout: Duration) -> Result<String, &'static str> {
        let deadline = Instant::now() + timeout;
        self.send_by(KIND_FINAL, pcm, deadline)?;
        let mut stale = usize::from(self.in_flight);
        loop {
            match self
                .messages
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(Message::Text(_)) if stale > 0 => stale -= 1,
                Ok(Message::Text(text)) => return Ok(clean_transcript(&text)),
                Err(RecvTimeoutError::Timeout) => {
                    log::error("SPEECH", "worker killed: timeout");
                    return Err("speech.error.timeout");
                }
                _ => {
                    log::error(
                        "SPEECH",
                        &format!("worker ended without a transcript: {:?}", self.child.wait()),
                    );
                    return Err("speech.error.engine");
                }
            }
        }
    }

    /// Sends a partial request and waits for its line (smoke tests).
    #[cfg(test)]
    pub(super) fn partial_blocking(
        &mut self,
        pcm: &[i16],
        timeout: Duration,
    ) -> Result<String, &'static str> {
        self.send_by(KIND_PARTIAL, pcm, Instant::now() + timeout)?;
        match self.messages.recv_timeout(timeout) {
            Ok(Message::Text(text)) => Ok(clean_transcript(&text)),
            _ => Err("speech.error.engine"),
        }
    }

    /// Whether the loaded device is fast enough for live partials: the NPU or a GPU.
    fn partials_wanted(&self) -> bool {
        !self.partials_failed
            && self
                .device
                .as_deref()
                .is_some_and(|d| d.ends_with("NPU") || d.ends_with("VULKAN"))
    }

    /// Called while recording, never blocks on the engine: collects a finished partial transcript and, when the
    /// worker is idle, asks for the next one over the newest audio. Returns the transcript that arrived.
    fn partial(&mut self, samples: &[f32], rate: u32) -> Option<String> {
        if self.device.is_none() {
            match self.messages.try_recv() {
                Ok(Message::Ready(line)) => self.device = Some(line),
                Err(mpsc::TryRecvError::Empty) => return None,
                _ => {
                    self.partials_failed = true;
                    return None;
                }
            }
        }
        if !self.partials_wanted() {
            return None;
        }
        let mut arrived = None;
        if self.in_flight {
            match self.messages.try_recv() {
                Ok(Message::Text(text)) => {
                    self.in_flight = false;
                    self.last_partial = Instant::now();
                    arrived = Some(clean_transcript(&text));
                }
                Err(mpsc::TryRecvError::Empty) => return None,
                Ok(_) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.partials_failed = true;
                    return None;
                }
            }
        }
        if self.last_partial.elapsed() >= PARTIAL_EVERY {
            let window = usize::try_from(rate).unwrap_or(0) * PARTIAL_WINDOW_SECS;
            let tail = &samples[samples.len().saturating_sub(window)..];
            let pcm = to_mono_16k(tail, 1, rate);
            if pcm.len() >= PARTIAL_MIN {
                match self.try_send(KIND_PARTIAL, &pcm) {
                    Ok(()) => self.in_flight = true,
                    // The writer is still busy with an earlier request: try again on a later call.
                    Err(mpsc::TrySendError::Full(_)) => {}
                    Err(mpsc::TrySendError::Disconnected(_)) => self.partials_failed = true,
                }
            }
        }
        arrived
    }
}

impl Pending {
    /// See [`Worker::partial`]; `None` when there is no worker or nothing new.
    pub(super) fn partial(&mut self, samples: &[f32], rate: u32) -> Option<String> {
        match self {
            Self::Worker { worker, .. } => worker.partial(samples, rate),
            Self::Failed => None,
        }
    }

    pub(super) fn live_partials(&self) -> LivePartials {
        match self {
            Self::Worker { worker, .. } if !worker.partials_failed => {
                if worker.device.is_none() {
                    LivePartials::Loading
                } else if worker.partials_wanted() {
                    LivePartials::Available
                } else {
                    LivePartials::Unavailable
                }
            }
            _ => LivePartials::Unavailable,
        }
    }
}

/// Transcribes mono float `samples` recorded at `rate` Hz with the engine `pending` started. An empty text means
/// no speech was found.
///
/// # Errors
/// Returns the i18n key of the failure: the engine did not run, or failed.
pub(super) fn finish(
    layout: &Layout,
    pending: Pending,
    samples: &[f32],
    rate: u32,
    options: &Options,
) -> Result<String, &'static str> {
    let pcm = to_mono_16k(samples, 1, rate);
    if pcm.len() < usize::try_from(SAMPLE_RATE / 10).unwrap_or(1_600) {
        return Ok(String::new());
    }
    let Pending::Worker {
        backend,
        mut worker,
    } = pending
    else {
        return Err("speech.error.engine");
    };
    match run_worker(&mut worker, &pcm, options.model_bytes) {
        Ok(text) => Ok(text),
        Err("speech.error.engine") if backend == Backend::WhisperVulkan => {
            drop(worker);
            log::error("SPEECH", "Vulkan worker failed; retrying on CPU");
            let mut fallback = spawn_whisper_worker(layout, options, Backend::WhisperVulkan, false)?;
            run_worker(&mut fallback, &pcm, options.model_bytes)
        }
        Err(err) => Err(err),
    }
}

fn run_worker(worker: &mut Worker, pcm: &[i16], model_bytes: u64) -> Result<String, &'static str> {
    let device = worker.wait_ready(LOAD_TIMEOUT)?;
    log::info("SPEECH", &format!("worker {device}"));
    worker.transcribe(pcm, timeout(model_bytes, pcm))
}

fn timeout(model_bytes: u64, pcm: &[i16]) -> Duration {
    let audio_seconds = u32::try_from(pcm.len() / usize::try_from(SAMPLE_RATE).unwrap_or(16_000))
        .unwrap_or(u32::MAX);
    let slowdown = u32::try_from((model_bytes / TIMEOUT_MODEL_STEP).max(1)).unwrap_or(1);
    TIMEOUT_BASE.saturating_add(
        TIMEOUT_PER_AUDIO_SECOND
            .saturating_mul(slowdown)
            .saturating_mul(audio_seconds),
    )
}
