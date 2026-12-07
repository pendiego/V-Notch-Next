//! Battery state of the machine through the core's power-status mapping.

use vnotch_core::power::battery::BatterySnapshot;
#[cfg(windows)]
use vnotch_core::power::battery::{SystemPowerStatusInput, apply_system_power_status};
#[cfg(windows)]
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

/// Whether the machine has a battery, as far as Windows says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Presence {
    /// The status could not be read, or Windows reports the battery flag as unknown (255).
    #[default]
    Unknown,
    /// Windows confirms there is no battery (flag bit 128).
    Absent,
    /// A battery is present.
    Present,
}

/// The presence a `SYSTEM_POWER_STATUS` battery flag means; `None` is a failed read.
#[must_use]
pub const fn presence_from_flag(flag: Option<u8>) -> Presence {
    match flag {
        None | Some(255) => Presence::Unknown,
        Some(f) if f & 128 != 0 => Presence::Absent,
        Some(_) => Presence::Present,
    }
}

#[cfg(windows)]
/// Reads whether the machine has a battery.
#[must_use]
pub fn battery_presence() -> Presence {
    // SAFETY: SYSTEM_POWER_STATUS is plain data and `GetSystemPowerStatus` fills it on success.
    let flag = unsafe {
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        (GetSystemPowerStatus(&raw mut s) != 0).then_some(s.BatteryFlag)
    };
    presence_from_flag(flag)
}

/// No battery status on this platform: reports `Presence::Unknown`.
#[cfg(not(windows))]
#[must_use]
pub fn battery_presence() -> Presence {
    presence_from_flag(None)
}

#[cfg(windows)]
/// Reads the current battery state; an unreadable status reports "no battery".
#[must_use]
pub fn battery_now() -> BatterySnapshot {
    // SAFETY: SYSTEM_POWER_STATUS is plain data and `GetSystemPowerStatus` fills it on success.
    let status = unsafe {
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&raw mut s) == 0 {
            return BatterySnapshot::default();
        }
        s
    };
    let mut snapshot = BatterySnapshot::default();
    apply_system_power_status(
        SystemPowerStatusInput {
            ac_line_status: status.ACLineStatus,
            battery_flag: status.BatteryFlag,
            battery_life_percent: status.BatteryLifePercent,
            system_status_flag: status.SystemStatusFlag,
            battery_life_time: i32::try_from(status.BatteryLifeTime).unwrap_or(-1),
            battery_full_life_time: i32::try_from(status.BatteryFullLifeTime).unwrap_or(-1),
        },
        &mut snapshot,
    );
    snapshot
}

/// No battery status on this platform: the default snapshot ("no battery").
#[cfg(not(windows))]
#[must_use]
pub fn battery_now() -> BatterySnapshot {
    BatterySnapshot::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_confirmed_flag_means_no_battery() {
        assert_eq!(presence_from_flag(Some(128)), Presence::Absent);
        assert_eq!(presence_from_flag(Some(255)), Presence::Unknown);
        assert_eq!(presence_from_flag(None), Presence::Unknown);
        assert_eq!(presence_from_flag(Some(1)), Presence::Present);
        assert_eq!(presence_from_flag(Some(8 | 4)), Presence::Present);
    }
}
