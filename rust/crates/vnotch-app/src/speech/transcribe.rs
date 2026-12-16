//! Runs the speech worker process (`OpenVINO` on Intel NPU, or Whisper on Vulkan GPU / CPU) on a recording.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::speech::{Backend, Layout, SAMPLE_RATE, SpeechModel, clean_transcript, to_mono_16k};

use super::{backend, hardware};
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

/// What one dictation is transcribed with.
pub(super) struct Options {
    pub(super) model: &'static SpeechModel,
    /// Spoken language code, or `auto`.
    pub(super) language: String,
}

/// A dictation's engine, started when the recording starts.
pub(super) enum Pending {
    /// A speech worker loading its pipeline or model while the user talks. Dropping it kills the worker.
    Worker { backend: Backend, worker: Worker },
    /// The worker did not start.
    Failed,
}

/// The running OpenVINO worker process.
pub(super) struct Worker {
    pub(super) child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Message>,
    /// The device the pipeline loaded on, once the worker said so.
    device: Option<String>,
    started: Instant,
}

/// What the worker's stdout delivered.
enum Message {
    /// The `ready <DEVICE>` line.
    Ready(String),
    /// The transcript line, sent before the worker frees its pipeline, so nobody waits for that teardown.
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
    let backend = backend::detect();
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
            layout.ov_model_dir(options.model).as_os_str(),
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
            layout.model_path(options.model).as_os_str(),
            OsStr::new(&options.language),
            OsStr::new(mode),
            OsStr::new(&threads),
        ],
        true,
    )
}

fn worker_exe() -> Result<std::path::PathBuf, &'static str> {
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
    let stdin = child.stdin.take();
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
        stdin,
        messages,
        device: None,
        started: Instant::now(),
    })
}

/// Relays the worker's output: the ready line, then the transcript line.
fn forward(stdout: impl Read, tx: &mpsc::Sender<Message>) {
    let mut lines = BufReader::new(stdout).lines();
    let Some(Ok(ready)) = lines.next() else {
        let _ = tx.send(Message::Closed);
        return;
    };
    let _ = tx.send(Message::Ready(ready.trim().to_owned()));
    let _ = tx.send(match lines.next() {
        Some(Ok(text)) => Message::Text(text),
        _ => Message::Closed,
    });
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

    /// Sends the audio and waits for the transcript, `timeout` at most.
    fn transcribe(&mut self, pcm: &[i16], timeout: Duration) -> Result<String, &'static str> {
        let mut data = Vec::with_capacity(4 + pcm.len() * 4);
        data.extend_from_slice(&u32::try_from(pcm.len()).unwrap_or(u32::MAX).to_le_bytes());
        for &s in pcm {
            data.extend_from_slice(&(f32::from(s) / 32_768.0).to_le_bytes());
        }
        let mut stdin = self.stdin.take().ok_or("speech.error.engine")?;
        stdin.write_all(&data).map_err(|e| {
            log::error("SPEECH", &format!("worker input: {e}"));
            "speech.error.engine"
        })?;
        drop(stdin);
        match self.messages.recv_timeout(timeout) {
            Ok(Message::Text(text)) => Ok(clean_transcript(&text)),
            Err(RecvTimeoutError::Timeout) => {
                log::error("SPEECH", "worker killed: timeout");
                Err("speech.error.timeout")
            }
            _ => {
                log::error(
                    "SPEECH",
                    &format!("worker ended without a transcript: {:?}", self.child.wait()),
                );
                Err("speech.error.engine")
            }
        }
    }
}

/// Transcribes mono float `samples` recorded at `rate` Hz with the engine `pending` started. An empty text means
/// no speech was found.
///
/// # Errors
/// Returns the i18n key of the failure: the engine did not run, or failed.
#[allow(
    clippy::too_many_arguments,
    reason = "keeps existing finish entry-point signature across speech callers"
)]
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
    match run_worker(&mut worker, &pcm, options.model) {
        Ok(text) => Ok(text),
        Err("speech.error.engine") if backend == Backend::WhisperVulkan => {
            drop(worker);
            log::error("SPEECH", "Vulkan worker failed; retrying on CPU");
            let mut fallback = spawn_whisper_worker(layout, options, Backend::WhisperVulkan, false)?;
            run_worker(&mut fallback, &pcm, options.model)
        }
        Err(err) => Err(err),
    }
}

fn run_worker(
    worker: &mut Worker,
    pcm: &[i16],
    model: &SpeechModel,
) -> Result<String, &'static str> {
    let device = worker.wait_ready(LOAD_TIMEOUT)?;
    log::info("SPEECH", &format!("worker {device}"));
    worker.transcribe(pcm, timeout(model, pcm))
}

/// How long the engine may take on `pcm`.
fn timeout(model: &SpeechModel, pcm: &[i16]) -> Duration {
    let audio_seconds = u32::try_from(pcm.len() / usize::try_from(SAMPLE_RATE).unwrap_or(16_000))
        .unwrap_or(u32::MAX);
    let slowdown = u32::try_from((model.asset.size_bytes / TIMEOUT_MODEL_STEP).max(1)).unwrap_or(1);
    TIMEOUT_BASE.saturating_add(
        TIMEOUT_PER_AUDIO_SECOND
            .saturating_mul(slowdown)
            .saturating_mul(audio_seconds),
    )
}
