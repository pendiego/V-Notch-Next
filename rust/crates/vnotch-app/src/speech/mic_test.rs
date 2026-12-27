//! The settings page's microphone test: opens the chosen microphone for a few seconds and publishes its input level,
//! so the user can tune the gain without dictating.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::live::{DECAY, bar_level, rms};
use super::mic::Capture;

/// A test ends by itself after this long.
const MAX_TEST: Duration = Duration::from_secs(15);
/// How often the settings window is asked to redraw the level bar.
const REPAINT_EVERY: Duration = Duration::from_millis(70);

/// One test run; a replaced run keeps its own state, so its thread cannot touch the new run's level.
struct Run {
    stop: AtomicBool,
    /// Smoothed raw RMS, as `f32` bits.
    rms: AtomicU32,
}

static CURRENT: Mutex<Option<Arc<Run>>> = Mutex::new(None);

fn current() -> Option<Arc<Run>> {
    CURRENT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Starts testing microphone `device_id` (empty or unavailable = the default one) at gain 1, replacing a running test.
///
/// # Errors
/// Returns the i18n key of the reason: the microphone could not be opened.
pub fn start(device_id: &str) -> Result<(), &'static str> {
    stop();
    let run = Arc::new(Run {
        stop: AtomicBool::new(false),
        rms: AtomicU32::new(0),
    });
    let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);
    let (thread_run, id) = (Arc::clone(&run), device_id.to_owned());
    thread::Builder::new()
        .name("mic-test".to_owned())
        .spawn(move || test(&thread_run, &id, &ready_tx))
        .map_err(|_| "speech.error.mic")?;
    if !ready_rx.recv().unwrap_or(false) {
        return Err("speech.error.mic");
    }
    *CURRENT.lock().unwrap_or_else(PoisonError::into_inner) = Some(run);
    Ok(())
}

/// Ends a running test.
pub fn stop() {
    if let Some(run) = current() {
        run.stop.store(true, Ordering::Release);
    }
}

#[must_use]
pub fn is_running() -> bool {
    current().is_some_and(|run| !run.stop.load(Ordering::Acquire))
}

/// The input level to show, 0..=1, with `gain` applied; `None` when no test runs.
#[must_use]
pub fn level(gain: f64) -> Option<f32> {
    let run = current().filter(|run| !run.stop.load(Ordering::Acquire))?;
    let smoothed = f32::from_bits(run.rms.load(Ordering::Relaxed));
    Some(bar_level(smoothed * gain as f32))
}

fn test(run: &Arc<Run>, device_id: &str, ready: &mpsc::SyncSender<bool>) {
    let capture = match Capture::open(device_id, 1.0) {
        Ok(capture) => capture,
        Err(e) => {
            crate::log::error("SPEECH", &format!("microphone test not started: {e}"));
            let _ = ready.send(false);
            return;
        }
    };
    let _ = ready.send(true);
    let (began, mut painted) = (Instant::now(), Instant::now());
    let _ = capture.record(&run.stop, vnotch_core::speech::MAX_RECORDING_SECS, |samples, from| {
        let old = f32::from_bits(run.rms.load(Ordering::Relaxed));
        let smoothed = rms(&samples[from..]).max(old * DECAY);
        run.rms.store(smoothed.to_bits(), Ordering::Relaxed);
        if began.elapsed() >= MAX_TEST {
            run.stop.store(true, Ordering::Release);
        }
        if painted.elapsed() >= REPAINT_EVERY {
            painted = Instant::now();
            crate::settings_ui::request_repaint();
        }
    });
    run.stop.store(true, Ordering::Release);
    crate::settings_ui::request_repaint();
}
