//! What the folded pill shows while voice typing runs: the phase, the elapsed time, the microphone level and, on a
//! fast engine, the live partial transcript. Written by the speech session thread, read by the pill each frame.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Where the dictation stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivePhase {
    Listening,
    Transcribing,
}

/// A snapshot of the running dictation.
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

/// The running dictation, or `None` when none runs.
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

/// Publishes a new dictation, listening.
#[cfg(windows)]
pub(super) fn begin() {
    *state() = Some(State {
        phase: LivePhase::Listening,
        started: Instant::now(),
        levels: [0.0; 3],
        partial: String::new(),
    });
}

/// Updates the running dictation's meter and, when given, its partial transcript.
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

/// Ends the dictation.
#[cfg(windows)]
pub(super) fn end() {
    *state() = None;
}

/// The microphone level meter behind the pill's bars.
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
        let rms = if chunk.is_empty() {
            0.0
        } else {
            (chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32).sqrt()
        };
        // Speech sits around 0.02-0.1 RMS; the square root lifts quiet voices into view.
        self.level = (rms * 12.0).sqrt().min(1.0).max(self.level * 0.92);
        if self.pushed.elapsed() >= Self::STEP {
            self.history = [self.level, self.history[0]];
            self.pushed = Instant::now();
        }
        [self.level, self.history[0], self.history[1]]
    }
}
