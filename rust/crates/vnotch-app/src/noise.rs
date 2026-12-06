//! White-noise playback for the Timer page: the FFI noise session and the state it last reported.

use std::cell::Cell;

use vnotch_core::audio::noise::DEFAULT_NOISE_VOLUME;
use vnotch_rust::sys::m07::noise::{
    NoiseCommand, NoiseSnapshot, create_noise_session, destroy_noise_session, handle_noise_command,
};

use crate::{log, settings};

const OP_TOGGLE: u32 = 1;
const OP_SET_VOLUME: u32 = 3;
const OP_SET_MUTED: u32 = 4;
const OP_SET_SYNC: u32 = 5;
const OP_TIMER_COMPLETED: u32 = 6;
const OP_QUERY: u32 = 7;

/// Used when the noise session cannot be created: silent, stopped, default volume.
const UNAVAILABLE: NoiseSnapshot = NoiseSnapshot {
    playing_kind: -1,
    failed_kind: -1,
    volume: DEFAULT_NOISE_VOLUME,
    muted: false,
    sync_with_timer: false,
};

/// Owns the noise session and mirrors its state, so the page can draw without a call per frame.
pub struct NoisePlayer {
    handle: Option<i64>,
    state: Cell<NoiseSnapshot>,
}

/// A session command with its operation code and inputs.
fn command(op: u32, kind: i32, value_f32: f32, flag: bool) -> NoiseCommand {
    NoiseCommand {
        op,
        kind,
        value_f32,
        flag,
    }
}

impl NoisePlayer {
    /// Opens the noise session, restoring the saved volume and sync setting.
    #[must_use]
    pub fn new() -> Self {
        let prefs_dir = settings::local_dir().map(|dir| dir.join("WhiteNoise"));
        let handle = match create_noise_session(prefs_dir, None) {
            Ok(handle) => Some(handle),
            Err(e) => {
                log::error("NOISE", &format!("session unavailable: {e:?}"));
                None
            }
        };
        let player = Self {
            handle,
            state: Cell::new(UNAVAILABLE),
        };
        player.send(command(OP_QUERY, 0, 0.0, false));
        player
    }

    /// The state reported by the last command or [`Self::refresh`].
    #[must_use]
    pub fn state(&self) -> NoiseSnapshot {
        self.state.get()
    }

    /// Re-reads the session, picking up playback that stopped on its own (a device failure).
    pub fn refresh(&self) {
        self.send(command(OP_QUERY, 0, 0.0, false));
    }

    /// Starts noise `kind` (`0..=7`), or stops it when it is already playing.
    pub fn toggle(&self, kind: usize) {
        self.send(command(OP_TOGGLE, kind as i32, 0.0, false));
    }

    /// Sets the volume scalar in `0.0..=1.0`.
    pub fn set_volume(&self, volume: f32) {
        self.send(command(OP_SET_VOLUME, 0, volume, false));
    }

    /// Mutes or unmutes playback without stopping it.
    pub fn set_muted(&self, muted: bool) {
        self.send(command(OP_SET_MUTED, 0, 0.0, muted));
    }

    /// Whether the timer end fades playback out.
    pub fn set_sync_with_timer(&self, sync: bool) {
        self.send(command(OP_SET_SYNC, 0, 0.0, sync));
    }

    /// The countdown finished: fades out the noise when sync is on.
    pub fn timer_completed(&self) {
        self.send(command(OP_TIMER_COMPLETED, 0, 0.0, false));
    }

    fn send(&self, command: NoiseCommand) {
        let Some(handle) = self.handle else {
            return;
        };
        let op = command.op;
        match handle_noise_command(handle, command) {
            Ok(snapshot) => self.state.set(snapshot),
            Err(e) => log::error("NOISE", &format!("command {op} failed: {e:?}")),
        }
    }
}

impl Default for NoisePlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for NoisePlayer {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            destroy_noise_session(handle);
        }
    }
}
