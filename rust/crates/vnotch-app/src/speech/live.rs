//! What the folded pill shows for a voice-typing dictation: while it runs, the phase, elapsed time, microphone level
//! and, on a fast engine, the live partial transcript; after it ends, the finished transcript with its Copy button.
//! Written by the speech session thread, read by the pill each frame.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivePhase {
    Listening,
    Transcribing,
    /// The transcript is ready and the notch shows its Copy button for a few seconds.
    Done,
}

/// How long the Copy button stays after a dictation ends.
const DONE_FOR: Duration = Duration::from_secs(6);
/// How long the copied check stays after the user copies.
const COPIED_FOR: Duration = Duration::from_millis(1_500);

#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub phase: LivePhase,
    pub elapsed: Duration,
    /// Smoothed microphone level, 0..1: the newest first, then two older steps, for the pill's bars.
    pub levels: [f32; 3],
    /// What was recognised so far; empty when the engine is too slow for partials.
    pub partial: String,
    /// In the `Done` phase: the transcript is already on the clipboard.
    pub copied: bool,
}

struct State {
    phase: LivePhase,
    started: Instant,
    levels: [f32; 3],
    partial: String,
    copied: bool,
    /// When a `Done` state expires.
    until: Option<Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Drops a `Done` state whose time is up, so the pill and strip go away by themselves.
fn prune(state: &mut Option<State>, now: Instant) {
    if state
        .as_ref()
        .is_some_and(|s| s.until.is_some_and(|until| until <= now))
    {
        *state = None;
    }
}

#[must_use]
pub fn live() -> Option<Live> {
    let mut guard = state();
    prune(&mut guard, Instant::now());
    guard.as_ref().map(|s| Live {
        phase: s.phase,
        elapsed: s.started.elapsed(),
        levels: s.levels,
        partial: s.partial.clone(),
        copied: s.copied,
    })
}

#[must_use]
pub fn is_showing() -> bool {
    let mut guard = state();
    prune(&mut guard, Instant::now());
    guard.is_some()
}

/// The finished transcript while the `Done` state is showing.
#[must_use]
pub fn transcript() -> Option<String> {
    let mut guard = state();
    prune(&mut guard, Instant::now());
    guard
        .as_ref()
        .filter(|s| s.phase == LivePhase::Done)
        .map(|s| s.partial.clone())
}

#[cfg(windows)]
pub(super) fn begin() {
    *state() = Some(State {
        phase: LivePhase::Listening,
        started: Instant::now(),
        levels: [0.0; 3],
        partial: String::new(),
        copied: false,
        until: None,
    });
    crate::notch::wake();
}

#[cfg(windows)]
pub(super) fn update(levels: [f32; 3], partial: Option<String>) {
    if let Some(s) = state().as_mut() {
        s.levels = levels;
        if let Some(partial) = partial {
            s.partial = partial;
        }
    }
    crate::notch::wake();
}

/// Marks the recording as over: the final transcription runs.
#[cfg(windows)]
pub(super) fn transcribing() {
    if let Some(s) = state().as_mut() {
        s.phase = LivePhase::Transcribing;
    }
    crate::notch::wake();
}

#[cfg(windows)]
pub(super) fn end() {
    *state() = None;
    crate::notch::wake();
}

/// Shows the finished transcript with its Copy button for a few seconds.
#[cfg(windows)]
pub(super) fn done(text: String, copied: bool) {
    *state() = Some(State {
        phase: LivePhase::Done,
        started: Instant::now(),
        levels: [0.0; 3],
        partial: text,
        copied,
        until: Some(Instant::now() + DONE_FOR),
    });
    crate::notch::wake();
}

/// Turns the Copy button into a check and keeps it up at least [`COPIED_FOR`] longer.
#[cfg(windows)]
pub(super) fn mark_copied() {
    let now = Instant::now();
    if let Some(s) = state().as_mut()
        && s.phase == LivePhase::Done
    {
        s.copied = true;
        let until = s.until.unwrap_or(now).max(now + COPIED_FOR);
        s.until = Some(until);
    }
    crate::notch::wake();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn done_state(until: Instant) -> Option<State> {
        Some(State {
            phase: LivePhase::Done,
            started: Instant::now(),
            levels: [0.0; 3],
            partial: "hello".to_owned(),
            copied: false,
            until: Some(until),
        })
    }

    #[test]
    fn done_state_expires_at_its_until_time() {
        let until = Instant::now() + DONE_FOR;
        let mut early = done_state(until);
        prune(&mut early, Instant::now());
        assert!(early.is_some());
        let mut late = done_state(until);
        prune(&mut late, until + Duration::from_millis(1));
        assert!(late.is_none());
    }
}
