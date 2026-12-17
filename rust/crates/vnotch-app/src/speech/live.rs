//! What the folded pill shows while voice typing runs: the phase, the elapsed time, the microphone level and, on a
//! fast engine, the live partial transcript. Written by the speech session thread, read by the pill each frame.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivePhase {
    Listening,
    Transcribing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub phase: LivePhase,
    pub elapsed: Duration,
    /// Smoothed microphone level, 0..1: the newest first, then two older steps, for the pill's bars.
    pub levels: [f32; 3],
    /// What was recognised so far; empty when the engine is too slow for partials.
    pub partial: String,
}

struct State {
    phase: LivePhase,
    started: Instant,
    levels: [f32; 3],
    partial: String,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[must_use]
pub fn live() -> Option<Live> {
    state().as_ref().map(|s| Live {
        phase: s.phase,
        elapsed: s.started.elapsed(),
        levels: s.levels,
        partial: s.partial.clone(),
    })
}

/// Whether a dictation runs (cheaper than [`live`]).
#[must_use]
pub fn is_live() -> bool {
    state().is_some()
}

#[cfg(windows)]
pub(super) fn begin() {
    *state() = Some(State {
        phase: LivePhase::Listening,
        started: Instant::now(),
        levels: [0.0; 3],
        partial: String::new(),
    });
}

#[cfg(windows)]
pub(super) fn update(levels: [f32; 3], partial: Option<String>) {
    if let Some(s) = state().as_mut() {
        s.levels = levels;
        if let Some(partial) = partial {
            s.partial = partial;
        }
    }
}

/// Marks the recording as over: the final transcription runs.
#[cfg(windows)]
pub(super) fn transcribing() {
    if let Some(s) = state().as_mut() {
        s.phase = LivePhase::Transcribing;
    }
}

#[cfg(windows)]
pub(super) fn end() {
    *state() = None;
}

/// Each update a level keeps at least this fraction of the previous one, so the bars sink smoothly.
#[cfg(windows)]
pub(super) const DECAY: f32 = 0.92;

/// Root mean square of `chunk`, `0` when it is empty.
#[cfg(windows)]
pub(super) fn rms(chunk: &[f32]) -> f32 {
    if chunk.is_empty() {
        0.0
    } else {
        (chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32).sqrt()
    }
}

/// Bar height `0..=1` for an RMS. Speech sits around 0.02-0.1 RMS; the square root lifts quiet voices into view.
#[cfg(windows)]
pub(super) fn bar_level(rms: f32) -> f32 {
    (rms * 12.0).sqrt().min(1.0)
}

#[cfg(windows)]
pub(super) struct Meter {
    level: f32,
    history: [f32; 2],
    pushed: Instant,
}

#[cfg(windows)]
impl Meter {
    /// The history advances this often.
    const STEP: Duration = Duration::from_millis(70);

    pub(super) fn new() -> Self {
        Self {
            level: 0.0,
            history: [0.0; 2],
            pushed: Instant::now(),
        }
    }

    /// Takes the samples captured since the last call (possibly none) and returns the bars' levels.
    pub(super) fn feed(&mut self, chunk: &[f32]) -> [f32; 3] {
        self.level = bar_level(rms(chunk)).max(self.level * DECAY);
        if self.pushed.elapsed() >= Self::STEP {
            self.history = [self.level, self.history[0]];
            self.pushed = Instant::now();
        }
        [self.level, self.history[0], self.history[1]]
    }
}
