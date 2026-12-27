//! Real-system smoke tests of voice typing. They download about 70 MB (the OpenVINO ones several hundred), run the
//! speech engine and open the microphone, so they are `#[ignore]`d. The engine is whatever `backend::detect` picks;
//! `VNOTCH_SPEECH_BACKEND=whisper|openvino` forces one. The OpenVINO tests start the worker from a real exe: point
//! `VNOTCH_SPEECH_WORKER_EXE` at a built `vnotch.exe`, and run `openvino_latency` on its own (the backend is
//! decided once per process). Point `LOCALAPPDATA` at a scratch folder (the speech files land in
//! `%LOCALAPPDATA%\V-Notch\speech`) and `VNOTCH_SPEECH_WAV` at a 16 kHz mono PCM16 WAV of the words "ask not what
//! your country can do for you" (whisper.cpp's `samples/jfk.wav`), then run
//! `vnotch-<hash>.exe speech::smoke --ignored --test-threads=1 --nocapture`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::speech::{Backend, model};

use super::{InstallState, backend, install, layout, mic, transcribe};

const INSTALL_WAIT: Duration = Duration::from_mins(30);
/// Bytes before the samples in a canonical WAV file.
const WAV_HEADER: usize = 44;

#[test]
#[ignore = "downloads ~70 MB and runs the speech engine"]
fn install_then_transcribe() {
    let base = model("base");
    assert_eq!(install::start(install::Target::Model(base)), Ok(()));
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
    let options = options(&layout, base, backend::detect());
    let pending = transcribe::prepare(&layout, &options);
    let text = transcribe::finish(&layout, pending, &samples, 16_000, &options);
    let Ok(text) = text else {
        panic!("engine failed: {text:?}");
    };
    assert!(text.to_lowercase().contains(JFK), "{text}");
    assert_eq!(install::remove(base, false), Ok(()));
    assert_eq!(install::state(base), InstallState::Missing);
    assert!(!layout.root().exists(), "engine kept after its last model");
}

fn options(
    layout: &vnotch_core::speech::Layout,
    model: &'static vnotch_core::speech::SpeechModel,
    backend: Backend,
) -> transcribe::Options {
    let model_path = if backend.uses_ggml() {
        layout.model_path(model)
    } else {
        layout.ov_model_dir(model)
    };
    transcribe::Options {
        backend,
        model_path,
        model_bytes: model.asset.size_bytes,
        language: "auto".to_owned(),
    }
}

const JFK: &str = "ask not what your country can do for you";

#[test]
#[ignore = "downloads several hundred MB and runs the OpenVINO worker"]
fn openvino_latency() {
    run_latency_smoke(Some("openvino"), Backend::OpenVino);
}

/// On a PC with an Intel NPU, detection alone must pick OpenVINO and the worker must load on the NPU.
#[test]
#[ignore = "downloads several hundred MB; needs an Intel NPU"]
fn detected_npu_latency() {
    run_latency_smoke(None, Backend::OpenVino);
}

#[test]
#[ignore = "downloads several hundred MB and runs the OpenVINO worker"]
fn openvino_partials() {
    run_partials_smoke("openvino", Backend::OpenVino, None);
}

/// The same partial protocol on the Vulkan worker, which must load on the GPU.
#[test]
#[ignore = "downloads ~250 MB and runs the Vulkan GPU Whisper worker"]
fn vulkan_partials() {
    run_partials_smoke("vulkan", Backend::WhisperVulkan, Some("ready VULKAN"));
}

/// Two partial requests (the first half of the recording, then all of it), then the real partial driver, then a
/// final that races an in-flight partial. `ready` is the worker's required ready line, when one is.
#[allow(
    clippy::panic,
    clippy::print_stdout,
    reason = "ignored manual smoke test panics on setup errors and prints timings"
)]
fn run_partials_smoke(backend_env: &str, expected: Backend, ready: Option<&str>) {
    // SAFETY: the test harness runs this single-threaded (`--test-threads=1`) before anything reads the variable.
    unsafe { std::env::set_var("VNOTCH_SPEECH_BACKEND", backend_env) };
    assert_eq!(backend::detect(), expected, "run this test on its own");
    let small = install_small_model();
    let Some(samples) = sample_recording() else {
        panic!("VNOTCH_SPEECH_WAV must name a readable WAV file");
    };
    let Some(layout) = layout() else {
        panic!("LOCALAPPDATA is not set");
    };
    let options = options(&layout, small, expected);
    let mut pending = transcribe::prepare(&layout, &options);
    let transcribe::Pending::Worker { worker, .. } = &mut pending else {
        panic!("worker did not start");
    };
    let Ok(device) = worker.wait_ready(Duration::from_mins(5)) else {
        panic!("worker not ready");
    };
    println!("device: {device}");
    if let Some(ready) = ready {
        assert_eq!(device, ready);
    }
    let fast = device.ends_with("NPU") || device.ends_with("VULKAN");
    let pcm = vnotch_core::speech::to_mono_16k(&samples, 1, 16_000);
    for (name, audio) in [("first half", &pcm[..pcm.len() / 2]), ("all", &pcm[..])] {
        let begun = Instant::now();
        let Ok(text) = worker.partial_blocking(audio, Duration::from_mins(1)) else {
            panic!("partial {name} failed");
        };
        println!("partial {name}: {}ms text={text:?}", begun.elapsed().as_millis());
    }
    // The non-blocking driver the session uses: asks after a second, answers on a later call. CPU devices get none.
    if fast {
        let begun = Instant::now();
        let driven = loop {
            if let Some(text) = pending.partial(&samples, 16_000) {
                break text;
            }
            assert!(begun.elapsed() < Duration::from_secs(30), "driver never answered");
            thread::sleep(Duration::from_millis(20));
        };
        println!("driver partial after {}ms: {driven:?}", begun.elapsed().as_millis());
        // A partial in flight when the final goes out must not become the final text.
        thread::sleep(Duration::from_millis(1_100));
        assert_eq!(pending.partial(&samples[..16_000], 16_000), None);
    } else {
        assert_eq!(pending.partial(&samples, 16_000), None);
    }
    let finished = Instant::now();
    let Ok(text) = transcribe::finish(&layout, pending, &samples, 16_000, &options) else {
        panic!("engine failed");
    };
    println!("final: {}ms text={text:?}", finished.elapsed().as_millis());
    assert!(text.to_lowercase().contains(JFK), "{text}");
    assert_eq!(install::remove(small, false), Ok(()));
}

#[test]
#[ignore = "downloads ~100 MB and runs the Vulkan GPU Whisper worker"]
fn whisper_vulkan_latency() {
    run_latency_smoke(Some("vulkan"), Backend::WhisperVulkan);
}

#[test]
#[ignore = "downloads ~70 MB and runs the CPU Whisper worker"]
fn whisper_cpu_latency() {
    run_latency_smoke(Some("whisper"), Backend::WhisperCpp);
}

#[allow(
    clippy::panic,
    clippy::print_stdout,
    reason = "ignored manual latency smoke test panics on setup errors and prints timings"
)]
/// Installs `small` and times three dictations. With `backend_env` set the backend is forced; without it, detection
/// must pick `expected`, and an OpenVINO worker must load on the NPU.
fn run_latency_smoke(backend_env: Option<&str>, expected: Backend) {
    if let Some(backend_env) = backend_env {
        // SAFETY: the test harness runs this single-threaded (`--test-threads=1`) before anything reads the variable.
        unsafe { std::env::set_var("VNOTCH_SPEECH_BACKEND", backend_env) };
    }
    assert_eq!(backend::detect(), expected, "run this test on its own");
    let small = install_small_model();
    let Some(samples) = sample_recording() else {
        panic!("VNOTCH_SPEECH_WAV must name a readable WAV file");
    };
    let Some(layout) = layout() else {
        panic!("LOCALAPPDATA is not set");
    };
    let options = options(&layout, small, expected);
    for run in 1..=3 {
        let begun = Instant::now();
        let mut pending = transcribe::prepare(&layout, &options);
        let transcribe::Pending::Worker { worker, .. } = &mut pending else {
            panic!("worker did not start");
        };
        let Ok(device) = worker.wait_ready(Duration::from_mins(5)) else {
            panic!("worker not ready");
        };
        println!("run {run}: {device}");
        if backend_env.is_none() && expected == Backend::OpenVino {
            assert_eq!(device, "ready NPU");
        }
        let ready_ms = begun.elapsed().as_millis();
        let finished = Instant::now();
        let Ok(text) = transcribe::finish(&layout, pending, &samples, 16_000, &options) else {
            panic!("engine failed");
        };
        println!(
            "run {run}: ready_ms={ready_ms} finish_ms={} text={text:?}",
            finished.elapsed().as_millis()
        );
        assert!(text.to_lowercase().contains(JFK), "{text}");
    }
    assert_eq!(install::remove(small, false), Ok(()));
}

#[allow(clippy::panic, reason = "ignored manual latency smoke test helper")]
fn install_small_model() -> &'static vnotch_core::speech::SpeechModel {
    let small = model("small");
    assert_eq!(install::start(install::Target::Model(small)), Ok(()));
    let started = Instant::now();
    while matches!(install::state(small), InstallState::Downloading { .. }) {
        assert!(started.elapsed() < INSTALL_WAIT, "install still running");
        thread::sleep(Duration::from_millis(500));
    }
    assert_eq!(install::state(small), InstallState::Installed);
    small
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

#[test]
#[ignore = "opens the default microphone"]
fn microphone_records() {
    let capture = mic::Capture::open("", 1.0);
    let Ok(capture) = capture else {
        panic!("microphone: {:?}", capture.err());
    };
    let stop = AtomicBool::new(false);
    let (samples, rate) = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(500));
            stop.store(true, Ordering::Release);
        });
        capture.record(&stop, vnotch_core::speech::MAX_RECORDING_SECS, |_, _| {})
    })
    .unwrap_or_default();
    assert!(rate > 0);
    assert!(
        samples.len() > usize::try_from(rate / 4).unwrap_or(0),
        "{} samples",
        samples.len()
    );
}
