//! Runs the whisper.cpp command line on a recording.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::speech::{
    Layout, SAMPLE_RATE, SpeechModel, clean_transcript, cli_args, to_mono_16k, wav_bytes,
};

use crate::log;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long the engine may run before it is killed, on top of [`TIMEOUT_PER_AUDIO_SECOND`] per second of audio.
const TIMEOUT_BASE: Duration = Duration::from_secs(60);
/// Engine time allowed per second of recording for the small model, which runs near real time on a slow CPU.
const TIMEOUT_PER_AUDIO_SECOND: Duration = Duration::from_secs(2);
/// Model bytes per extra multiple of [`TIMEOUT_PER_AUDIO_SECOND`]: medium and large run about three times slower.
const TIMEOUT_MODEL_STEP: u64 = 150_000_000;
/// Most threads the engine is given.
const MAX_THREADS: usize = 8;
/// The recording, in the speech folder.
const WAV: &str = "dictation.wav";
/// What the engine names its transcript: `-of` plus `.txt`.
const OUT_BASE: &str = "dictation";
/// The transcript file.
const TXT: &str = "dictation.txt";

/// What one dictation is transcribed with.
pub(super) struct Options {
    /// The model the settings select.
    pub(super) model: &'static SpeechModel,
    /// Spoken language code, or `auto`.
    pub(super) language: String,
}

/// Transcribes mono float `samples` recorded at `rate` Hz. An empty text means no speech was found.
///
/// # Errors
/// Returns the i18n key of the failure: the engine did not run, or failed.
pub(super) fn run(
    layout: &Layout,
    samples: &[f32],
    rate: u32,
    options: &Options,
) -> Result<String, &'static str> {
    let mut pcm = to_mono_16k(samples, 1, rate);
    let second = usize::try_from(SAMPLE_RATE).unwrap_or(16_000);
    if pcm.len() < second / 10 {
        return Ok(String::new());
    }
    // whisper.cpp skips input shorter than one second, which would drop a short "yes".
    pcm.resize(pcm.len().max(second), 0);
    let root = layout.root();
    let result = transcribe(layout, &pcm, options);
    let _ = std::fs::remove_file(root.join(WAV));
    let _ = std::fs::remove_file(root.join(TXT));
    result
}

fn transcribe(layout: &Layout, pcm: &[i16], options: &Options) -> Result<String, &'static str> {
    let root = layout.root();
    let wav = root.join(WAV);
    std::fs::write(&wav, wav_bytes(pcm)).map_err(|e| {
        log::error("SPEECH", &format!("temp file {}: {e}", wav.display()));
        "speech.error.engine"
    })?;
    let audio_seconds = u32::try_from(pcm.len() / usize::try_from(SAMPLE_RATE).unwrap_or(16_000))
        .unwrap_or(u32::MAX);
    let slowdown =
        u32::try_from((options.model.asset.size_bytes / TIMEOUT_MODEL_STEP).max(1)).unwrap_or(1);
    let timeout = TIMEOUT_BASE.saturating_add(
        TIMEOUT_PER_AUDIO_SECOND
            .saturating_mul(slowdown)
            .saturating_mul(audio_seconds),
    );
    let status = wait(&mut spawn(layout, options)?, timeout)?;
    if !status.success() {
        log::error("SPEECH", &format!("engine exited with {status}"));
        return Err("speech.error.engine");
    }
    let raw = std::fs::read(root.join(TXT)).map_err(|e| {
        log::error("SPEECH", &format!("transcript unreadable: {e}"));
        "speech.error.engine"
    })?;
    // A segment boundary can split a multi-byte character, so invalid bytes must not lose the whole transcript.
    let raw = String::from_utf8_lossy(&raw);
    Ok(clean_transcript(&raw))
}

/// Starts the engine on the recording, hidden.
fn spawn(layout: &Layout, options: &Options) -> Result<Child, &'static str> {
    let threads = thread::available_parallelism()
        .map_or(4, usize::from)
        .min(MAX_THREADS);
    // whisper-cli reads its arguments in the ANSI code page, so it gets plain ASCII names relative to the speech
    // folder; a profile path with non-ASCII letters would not open.
    let args = cli_args(
        Path::new(options.model.asset.file_name),
        Path::new(WAV),
        Path::new(OUT_BASE),
        &options.language,
        threads,
    );
    Command::new(layout.cli_path())
        .args(args)
        .current_dir(layout.root())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| {
            log::error("SPEECH", &format!("engine not started: {e}"));
            "speech.error.engine"
        })
}

/// Waits for the engine to exit, killing it after `timeout`.
fn wait(child: &mut Child, timeout: Duration) -> Result<ExitStatus, &'static str> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(100)),
            other => {
                log::error("SPEECH", &format!("engine killed: {other:?}"));
                let _ = child.kill();
                let _ = child.wait();
                return Err(if other.is_ok() {
                    "speech.error.timeout"
                } else {
                    "speech.error.engine"
                });
            }
        }
    }
}
