//! Battery state of the machine through the core's power-status mapping.
//!
//! For testing battery behavior on a PC without one, two environment variables replace the real
//! readings in debug builds (never in release). `VNOTCH_FAKE_BATTERY=ac:80` (or `dc:35`) is this
//! PC's battery, plugged in or not, at that percent. `VNOTCH_FAKE_BT=Mouse:60:5` is a Bluetooth
//! battery at 60% that connects and drops every 5 seconds; the name may contain `:`.

use std::sync::LazyLock;

use vnotch_core::power::battery::{
    BatterySnapshot, BluetoothBatteryDevice, SystemPowerStatusInput, apply_system_power_status,
};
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

/// Reads whether the machine has a battery.
#[must_use]
pub fn battery_presence() -> Presence {
    if fake_system().is_some() {
        return Presence::Present;
    }
    os_battery_presence()
}

/// Reads the current battery state; an unreadable status reports "no battery".
#[must_use]
pub fn battery_now() -> BatterySnapshot {
    fake_system().cloned().unwrap_or_else(os_battery_now)
}

/// The Bluetooth batteries `VNOTCH_FAKE_BT` makes up at `now_unix_sec`, or `None` with no fake.
#[must_use]
pub fn fake_bluetooth_devices(now_unix_sec: i64) -> Option<Vec<BluetoothBatteryDevice>> {
    static FAKE: LazyLock<Option<FakeBluetooth>> =
        LazyLock::new(|| fake_env("VNOTCH_FAKE_BT", parse_fake_bluetooth));
    FAKE.as_ref().map(|fake| vec![fake.device(now_unix_sec)])
}

fn fake_system() -> Option<&'static BatterySnapshot> {
    static FAKE: LazyLock<Option<BatterySnapshot>> =
        LazyLock::new(|| fake_env("VNOTCH_FAKE_BATTERY", parse_fake_system));
    FAKE.as_ref()
}

fn fake_env<T>(name: &str, parse: fn(&str) -> Option<T>) -> Option<T> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let spec = std::env::var(name).ok()?;
    let fake = parse(&spec);
    match fake {
        Some(_) => crate::log::info("POWER", &format!("{name}={spec}: using a made-up battery")),
        None => crate::log::error("POWER", &format!("{name}={spec}: not understood, ignored")),
    }
    fake
}

fn parse_fake_system(spec: &str) -> Option<BatterySnapshot> {
    let (line, percent) = spec.split_once(':')?;
    let plugged = match line {
        "ac" => true,
        "dc" => false,
        _ => return None,
    };
    let percent = percent.parse::<u8>().ok().filter(|p| *p <= 100)?;
    let mut snapshot = BatterySnapshot::default();
    apply_system_power_status(
        SystemPowerStatusInput {
            ac_line_status: u8::from(plugged),
            battery_flag: if plugged && percent < 100 { 8 } else { 0 },
            battery_life_percent: percent,
            system_status_flag: 0,
            battery_life_time: -1,
            battery_full_life_time: -1,
        },
        &mut snapshot,
    );
    Some(snapshot)
}

struct FakeBluetooth {
    name: String,
    percent: i32,
    period_sec: i64,
}

impl FakeBluetooth {
    fn device(&self, now_unix_sec: i64) -> BluetoothBatteryDevice {
        BluetoothBatteryDevice {
            id: format!("fake-bt-{}", self.name),
            name: self.name.clone(),
            percentage: self.percent,
            is_connected: (now_unix_sec / self.period_sec) % 2 == 0,
        }
    }
}

fn parse_fake_bluetooth(spec: &str) -> Option<FakeBluetooth> {
    let mut parts = spec.rsplitn(3, ':');
    let period_sec = parts.next()?.parse::<i64>().ok().filter(|s| *s > 0)?;
    let percent = parts
        .next()?
        .parse::<i32>()
        .ok()
        .filter(|p| (0..=100).contains(p))?;
    let name = parts.next().filter(|n| !n.is_empty())?.to_owned();
    Some(FakeBluetooth {
        name,
        percent,
        period_sec,
    })
}

#[cfg(windows)]
fn os_battery_presence() -> Presence {
    // SAFETY: SYSTEM_POWER_STATUS is plain data and `GetSystemPowerStatus` fills it on success.
    let flag = unsafe {
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        (GetSystemPowerStatus(&raw mut s) != 0).then_some(s.BatteryFlag)
    };
    presence_from_flag(flag)
}

#[cfg(not(windows))]
fn os_battery_presence() -> Presence {
    presence_from_flag(None)
}

#[cfg(windows)]
fn os_battery_now() -> BatterySnapshot {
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

#[cfg(not(windows))]
fn os_battery_now() -> BatterySnapshot {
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

    #[test]
    fn fake_pc_battery_reads_plugged_or_not() {
        let charging = parse_fake_system("ac:80").unwrap();
        assert!(charging.is_power_connected() && charging.is_charging);
        assert_eq!(charging.percentage, 80);
        assert!(parse_fake_system("ac:100").unwrap().is_fully_charged());
        let on_battery = parse_fake_system("dc:35").unwrap();
        assert!(on_battery.has_battery && !on_battery.is_power_connected());
        for bad in ["ac", "ac:101", "usb:50", "dc:-1"] {
            assert!(parse_fake_system(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn fake_bluetooth_drops_every_period() {
        let fake = parse_fake_bluetooth("MX: Master:60:5").unwrap();
        assert_eq!(fake.name, "MX: Master");
        assert!(fake.device(0).has_reading() && fake.device(4).has_reading());
        assert!(!fake.device(5).is_connected && fake.device(10).is_connected);
        for bad in ["Mouse:60", "Mouse:60:0", ":60:5", "Mouse:101:5"] {
            assert!(parse_fake_bluetooth(bad).is_none(), "{bad}");
        }
    }
}
