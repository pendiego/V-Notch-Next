//! Real-system smoke tests of voice typing. They download about 70 MB, run the whisper.cpp engine and open the
//! microphone, so they are `#[ignore]`d. Point `LOCALAPPDATA` at a scratch folder (the speech files land in
//! `%LOCALAPPDATA%\V-Notch\speech`) and `VNOTCH_SPEECH_WAV` at a 16 kHz mono PCM16 WAV of the words "ask not what
//! your country can do for you" (whisper.cpp's `samples/jfk.wav`), then run
//! `vnotch-<hash>.exe speech::smoke --ignored --test-threads=1 --nocapture`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::speech::model;

use super::{InstallState, install, layout, mic, transcribe};

/// Longest wait for the download and unpacking.
const INSTALL_WAIT: Duration = Duration::from_mins(30);
/// Bytes before the samples in a canonical WAV file.
const WAV_HEADER: usize = 44;

/// Installs the engine and the base model, then transcribes the sample recording with them.
#[test]
#[ignore = "downloads ~70 MB and runs the speech engine"]
fn install_then_transcribe() {
    let base = model("base");
    assert_eq!(install::start(base), Ok(()));
    let started = Instant::now();
    while matches!(install::state(base), InstallState::Downloading { .. }) {
        assert!(started.elapsed() < INSTALL_WAIT, "install still running");
        thread::sleep(Duration::from_millis(500));
    }
    assert_eq!(install::state(base), InstallState::Installed);
    assert_eq!(install::state(model("small")), InstallState::Missing);

    let Some(samples) = sample_recording() else {
        panic!("VNOTCH_SPEECH_WAV must name a readable WAV file");
    };
    let Some(layout) = layout() else {
        panic!("LOCALAPPDATA is not set");
    };
    let options = transcribe::Options {
        model: base,
        language: "auto".to_owned(),
    };
    let text = transcribe::run(&layout, &samples, 16_000, &options);
    let Ok(text) = text else {
        panic!("engine failed: {text:?}");
    };
    assert!(
        text.to_lowercase()
            .contains("ask not what your country can do for you"),
        "{text}"
    );
    assert_eq!(install::remove(base), Ok(()));
    assert_eq!(install::state(base), InstallState::Missing);
    assert!(!layout.root().exists(), "engine kept after its last model");
}

/// The samples of the WAV file `VNOTCH_SPEECH_WAV` names, as floats; `None` when it is unset or unreadable.
fn sample_recording() -> Option<Vec<f32>> {
    let wav = std::fs::read(std::env::var_os("VNOTCH_SPEECH_WAV")?).ok()?;
    Some(
        wav.get(WAV_HEADER..)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0)
            .collect(),
    )
}

/// Opens the default microphone and records half a second.
#[test]
#[ignore = "opens the default microphone"]
fn microphone_records() {
    let capture = mic::Capture::open();
    let Ok(capture) = capture else {
        panic!("microphone: {:?}", capture.err());
    };
    let stop = AtomicBool::new(false);
    let (samples, rate) = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(500));
            stop.store(true, Ordering::Release);
        });
        capture.record(&stop)
    })
    .unwrap_or_default();
    assert!(rate > 0);
    assert!(
        samples.len() > usize::try_from(rate / 4).unwrap_or(0),
        "{} samples",
        samples.len()
    );
}
