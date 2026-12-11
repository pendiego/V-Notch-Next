//! White-noise playback for the Timer page: the FFI noise session and the state it last reported.

#[cfg(windows)]
use std::cell::Cell;

use vnotch_core::audio::noise::DEFAULT_NOISE_VOLUME;
#[cfg(windows)]
use vnotch_rust::sys::m07::noise::{
    NoiseCommand, NoiseSnapshot, create_noise_session, destroy_noise_session, handle_noise_command,
};

#[cfg(windows)]
use crate::{log, settings};

#[cfg(windows)]
const OP_TOGGLE: u32 = 1;
#[cfg(windows)]
const OP_SET_VOLUME: u32 = 3;
#[cfg(windows)]
const OP_SET_MUTED: u32 = 4;
#[cfg(windows)]
const OP_SET_SYNC: u32 = 5;
#[cfg(windows)]
const OP_TIMER_COMPLETED: u32 = 6;
#[cfg(windows)]
const OP_QUERY: u32 = 7;

/// Used when the noise session cannot be created: silent, stopped, default volume.
const UNAVAILABLE: NoiseSnapshot = NoiseSnapshot {
    playing_kind: -1,
    failed_kind: -1,
    volume: DEFAULT_NOISE_VOLUME,
    muted: false,
    sync_with_timer: false,
};

#[cfg(windows)]
/// Owns the noise session and mirrors its state, so the page can draw without a call per frame.
pub struct NoisePlayer {
    handle: Option<i64>,
    state: Cell<NoiseSnapshot>,
}

#[cfg(windows)]
/// A session command with its operation code and inputs.
fn command(op: u32, kind: i32, value_f32: f32, flag: bool) -> NoiseCommand {
    NoiseCommand {
        op,
        kind,
        value_f32,
        flag,
    }
}

#[cfg(windows)]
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

#[cfg(windows)]
impl Default for NoisePlayer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
impl Drop for NoisePlayer {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            destroy_noise_session(handle);
        }
    }
}

/// Mirror of the noise session state; this platform has no noise engine, so nothing plays.
#[cfg(not(windows))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseSnapshot {
    /// Currently playing voice (`-1` = stopped).
    pub playing_kind: i32,
    /// Last failed voice (`-1` = none).
    pub failed_kind: i32,
    /// Current volume scalar in `[0.0, 1.0]`.
    pub volume: f32,
    /// Whether playback is currently muted.
    pub muted: bool,
    /// Whether the timer end fades playback out.
    pub sync_with_timer: bool,
}

/// Noise playback needs the Windows noise session; on this platform the player stays silent and stopped.
#[cfg(not(windows))]
pub struct NoisePlayer;

#[cfg(not(windows))]
impl NoisePlayer {
    /// Creates the inert player; there is no noise session to open.
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Always the unavailable snapshot.
    #[must_use]
    pub fn state(&self) -> NoiseSnapshot {
        UNAVAILABLE
    }

    /// No session on this platform; nothing to re-read.
    pub fn refresh(&self) {}

    /// No session on this platform; playback cannot start.
    pub fn toggle(&self, _kind: usize) {}

    /// No session on this platform; the volume is not stored.
    pub fn set_volume(&self, _volume: f32) {}

    /// No session on this platform; mute is not stored.
    pub fn set_muted(&self, _muted: bool) {}

    /// No session on this platform; the sync setting is not stored.
    pub fn set_sync_with_timer(&self, _sync: bool) {}

    /// No session on this platform; nothing to fade out.
    pub fn timer_completed(&self) {}
}

#[cfg(not(windows))]
impl Default for NoisePlayer {
    fn default() -> Self {
        Self::new()
    }
}
