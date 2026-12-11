//! Wi-Fi and Bluetooth radios through `Windows.Devices.Radios`. The calls block on WinRT async operations, so they run on
//! the feed's worker thread.

#[cfg(windows)]
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
#[cfg(windows)]
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

/// The radio kinds the page switches. Linux has no WinRT radio list, so these only name the request.
#[cfg(not(windows))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadioKind {
    /// The Wi-Fi adapter.
    WiFi,
    /// The Bluetooth adapter.
    Bluetooth,
}

/// Linux has no WinRT apartment to join, so this does nothing.
#[cfg(not(windows))]
pub fn init_thread() {}

/// Joins the calling thread to the multithreaded WinRT apartment. Called once per worker thread.
#[cfg(windows)]
pub fn init_thread() {
    // SAFETY: `RoInitialize` only joins the calling thread to an apartment; a failure (already initialised) is ignored.
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
}

/// The on/off reading of a radio state. `Disabled` and `Unknown` read as `None`: the radio exists but cannot be
/// switched by this app right now.
#[cfg(windows)]
#[must_use]
pub fn on_from_state(state: RadioState) -> Option<bool> {
    if state == RadioState::On {
        Some(true)
    } else if state == RadioState::Off {
        Some(false)
    } else {
        None
    }
}

/// What Windows says about the first radio of a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    /// The radio list was read and has no radio of this kind: the machine has no such adapter.
    Missing,
    /// The radio list or its state could not be read, or the radio is disabled for this app.
    Unreadable,
    /// The radio is on.
    On,
    /// The radio is off.
    Off,
}

impl Reading {
    /// The on/off value, when there is one.
    #[must_use]
    pub const fn on(self) -> Option<bool> {
        match self {
            Self::On => Some(true),
            Self::Off => Some(false),
            Self::Missing | Self::Unreadable => None,
        }
    }
}

/// Reads the first radio of `kind`.
#[cfg(windows)]
#[must_use]
pub fn radio_reading(kind: RadioKind) -> Reading {
    let Some(radios) = Radio::GetRadiosAsync().ok().and_then(|op| op.join().ok()) else {
        return Reading::Unreadable;
    };
    for radio in radios {
        if radio.Kind().ok() == Some(kind) {
            return match radio.State().ok().and_then(on_from_state) {
                Some(true) => Reading::On,
                Some(false) => Reading::Off,
                None => Reading::Unreadable,
            };
        }
    }
    Reading::Missing
}

/// Switches the first radio of `kind` on or off.
///
/// # Errors
/// Returns a message when there is no such radio, or Windows refuses the change.
#[cfg(windows)]
pub fn set_radio(kind: RadioKind, on: bool) -> Result<(), String> {
    let radios = Radio::GetRadiosAsync()
        .and_then(|op| op.join())
        .map_err(|e| e.to_string())?;
    for radio in radios {
        if radio.Kind().map_err(|e| e.to_string())? != kind {
            continue;
        }
        let state = if on { RadioState::On } else { RadioState::Off };
        let status = radio
            .SetStateAsync(state)
            .and_then(|op| op.join())
            .map_err(|e| e.to_string())?;
        return if status == RadioAccessStatus::Allowed {
            Ok(())
        } else {
            Err(format!("radio change refused: {}", status.0))
        };
    }
    Err("no such radio".to_owned())
}

/// Linux has no radio list, so the radio cannot be read.
#[cfg(not(windows))]
#[must_use]
pub fn radio_reading(_kind: RadioKind) -> Reading {
    Reading::Unreadable
}

/// Linux has no radio list, so the radio cannot be switched.
///
/// # Errors
/// Always fails on this platform.
#[cfg(not(windows))]
pub fn set_radio(_kind: RadioKind, _on: bool) -> Result<(), String> {
    Err("unsupported on this platform".to_owned())
}

#[cfg(all(test, windows))]
mod tests {
    use windows::Devices::Radios::RadioState;

    use super::on_from_state;

    #[test]
    fn on_and_off_map_to_booleans() {
        assert_eq!(on_from_state(RadioState::On), Some(true));
        assert_eq!(on_from_state(RadioState::Off), Some(false));
    }

    #[test]
    fn disabled_and_unknown_are_unknown() {
        assert_eq!(on_from_state(RadioState::Disabled), None);
        assert_eq!(on_from_state(RadioState::Unknown), None);
    }
}
