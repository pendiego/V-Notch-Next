//! Runs the whisper.cpp command line on a recording.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::speech::{
    Layout, MODEL, SAMPLE_RATE, clean_transcript, cli_args, to_mono_16k, wav_bytes,
};

use crate::log;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long the engine may run before it is killed.
const TIMEOUT: Duration = Duration::from_secs(120);
/// Most threads the engine is given.
const MAX_THREADS: usize = 8;
/// The recording, in the speech folder.
const WAV: &str = "dictation.wav";
/// What the engine names its transcript: `-of` plus `.txt`.
const OUT_BASE: &str = "dictation";
/// The transcript file.
const TXT: &str = "dictation.txt";

/// Transcribes mono float `samples` recorded at `rate` Hz. An empty text means no speech was found.
///
/// # Errors
/// Returns the i18n key of the failure: the engine did not run, or failed.
pub(super) fn run(
    layout: &Layout,
    samples: &[f32],
    rate: u32,
    language: &str,
) -> Result<String, &'static str> {
    let pcm = to_mono_16k(samples, 1, rate);
    if pcm.len() < usize::try_from(SAMPLE_RATE / 10).unwrap_or(0) {
        return Ok(String::new());
    }
    let root = layout.root();
    let result = transcribe(layout, &pcm, language);
    let _ = std::fs::remove_file(root.join(WAV));
    let _ = std::fs::remove_file(root.join(TXT));
    result
}

fn transcribe(layout: &Layout, pcm: &[i16], language: &str) -> Result<String, &'static str> {
    let root = layout.root();
    let wav = root.join(WAV);
    std::fs::write(&wav, wav_bytes(pcm)).map_err(|e| {
        log::error("SPEECH", &format!("temp file {}: {e}", wav.display()));
        "speech.error.engine"
    })?;
    let status = wait(&mut spawn(layout, language)?)?;
    if !status.success() {
        log::error("SPEECH", &format!("engine exited with {status}"));
        return Err("speech.error.engine");
    }
    let raw = std::fs::read_to_string(root.join(TXT)).map_err(|e| {
        log::error("SPEECH", &format!("transcript unreadable: {e}"));
        "speech.error.engine"
    })?;
    Ok(clean_transcript(&raw))
}

/// Starts the engine on the recording, hidden.
fn spawn(layout: &Layout, language: &str) -> Result<Child, &'static str> {
    let threads = thread::available_parallelism()
        .map_or(4, usize::from)
        .min(MAX_THREADS);
    // whisper-cli reads its arguments in the ANSI code page, so it gets plain ASCII names relative to the speech
    // folder; a profile path with non-ASCII letters would not open.
    let args = cli_args(
        Path::new(MODEL.file_name),
        Path::new(WAV),
        Path::new(OUT_BASE),
        language,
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

/// Waits for the engine to exit, killing it after [`TIMEOUT`].
fn wait(child: &mut Child) -> Result<ExitStatus, &'static str> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if started.elapsed() < TIMEOUT => thread::sleep(Duration::from_millis(100)),
            other => {
                log::error("SPEECH", &format!("engine killed: {other:?}"));
                let _ = child.kill();
                let _ = child.wait();
                return Err("speech.error.engine");
            }
        }
    }
}
