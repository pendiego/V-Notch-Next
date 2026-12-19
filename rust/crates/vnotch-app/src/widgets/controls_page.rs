//! The Controls page: six tiles (Wi-Fi, Bluetooth, dark theme, battery, keep awake, always on top), a system strip (CPU, memory, GPU, network), the
//! brightness of each external monitor, an optional list of Wi-Fi networks or paired devices, and four power buttons.
//!
//! The layout is one pure pass over [`Rect`]s in DIPs from the notch's top-left corner. Drawing, hit tests and the
//! drag targets all read it, so they cannot disagree. Every reading comes from the feed's snapshot; the page never
//! waits on the OS.

use vnotch_core::power::battery::BatterySnapshot;

use crate::controls::feed::{List, Snapshot};
use crate::i18n;

/// Page height in DIPs, read by `shell::page_size`.
pub const PAGE_HEIGHT: f64 = super::notch_chrome::LARGE;

const LIST_ROWS: usize = 4;

/// One of the six tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    /// Wi-Fi: toggles the radio; its list button opens the networks.
    Wifi,
    /// Bluetooth: toggles the radio; its list button opens the paired devices.
    Bluetooth,
    /// Dark theme: toggles the theme.
    Dark,
    /// Battery: shows the charge, takes no clicks.
    Battery,
    /// Keep awake: stops sleep and screen-off while on.
    KeepAwake,
    /// Always on top: pins the focused window, unpins it on the next press.
    AlwaysOnTop,
}

/// One of the four power buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    /// Lock the workstation.
    Lock,
    /// Suspend.
    Sleep,
    /// Restart; needs a confirming click.
    Restart,
    /// Shut down; needs a confirming click.
    Shutdown,
}

/// Rows the open list shows for `snap`.
pub(crate) fn row_count(snap: &Snapshot, list: Option<List>) -> usize {
    let total = match list {
        Some(List::Wifi) => snap.networks.len(),
        Some(List::Bluetooth) => snap.devices.len(),
        None => 0,
    };
    total.min(LIST_ROWS)
}

/// Percent `0..=100` of `offset` along a track of `width` DIPs.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the fraction is clamped to 0..=1 before it is scaled to a percent"
)]

/// The battery as the tile shows it: the percentage and the charge state's i18n key.
#[must_use]
pub fn battery_summary(battery: &BatterySnapshot) -> (String, &'static str) {
    if !battery.has_battery || battery.percentage < 0 {
        return ("—".to_owned(), "controls.noBattery");
    }
    let state = if battery.is_charging {
        "controls.charging"
    } else if battery.is_plugged_in {
        "controls.pluggedIn"
    } else {
        "controls.onBattery"
    };
    (format!("{}%", battery.percentage.min(100)), state)
}

/// The name, the detail (state or signal) and whether the row is the joined network or a connected device.
pub(crate) fn row_text(snap: &Snapshot, list: List, index: usize) -> (&str, String, bool) {
    match list {
        List::Wifi => {
            let network = &snap.networks[index];
            let connected = snap.ssid.as_deref() == Some(network.name.as_str());
            let detail = match (connected, network.signal) {
                (true, _) => i18n::tr("controls.connected"),
                (false, Some(signal)) => format!("{signal}%"),
                (false, None) => String::new(),
            };
            (network.name.as_str(), detail, connected)
        }
        List::Bluetooth => {
            let device = &snap.devices[index];
            let detail = if device.connected {
                i18n::tr("controls.connected")
            } else {
                String::new()
            };
            (device.name.as_str(), detail, device.connected)
        }
    }
}

/// The title key, the state text and whether the tile is on.
pub(crate) fn tile_text(
    tile: Tile,
    snap: &Snapshot,
    battery: &BatterySnapshot,
) -> (&'static str, String, bool) {
    let unavailable = || i18n::tr("controls.unavailable");
    match tile {
        Tile::Wifi if snap.wifi_missing => ("controls.wifi", unavailable(), false),
        Tile::Bluetooth if snap.bluetooth_missing => ("controls.bluetooth", unavailable(), false),
        Tile::Wifi => ("controls.wifi", wifi_text(snap), snap.wifi_on == Some(true)),
        Tile::Bluetooth => (
            "controls.bluetooth",
            on_off(snap.bluetooth_on),
            snap.bluetooth_on == Some(true),
        ),
        Tile::Dark => (
            "controls.darkTheme",
            on_off(snap.dark),
            snap.dark == Some(true),
        ),
        Tile::Battery => (
            "controls.battery",
            battery_text(
                battery,
                snap.battery_presence == crate::power::Presence::Absent,
            ),
            false,
        ),
        Tile::KeepAwake => (
            "controls.keepAwake",
            on_off(Some(snap.keep_awake)),
            snap.keep_awake,
        ),
        Tile::AlwaysOnTop => (
            "controls.alwaysOnTop",
            snap.pinned_title
                .clone()
                .unwrap_or_else(|| i18n::tr("controls.pinNone")),
            snap.pinned_title.is_some(),
        ),
    }
}

/// The on/off word of a radio or setting; unknown when it cannot be read.
fn on_off(state: Option<bool>) -> String {
    match state {
        Some(true) => i18n::tr("controls.on"),
        Some(false) => i18n::tr("controls.off"),
        None => i18n::tr("controls.unknown"),
    }
}

/// The Wi-Fi tile's text: the network name when connected, otherwise on or off.
fn wifi_text(snap: &Snapshot) -> String {
    match (snap.wifi_on, &snap.ssid) {
        (Some(true), Some(name)) => name.clone(),
        (Some(true), None) => i18n::tr("controls.on"),
        (other, _) => on_off(other),
    }
}

/// The battery tile's text: the charge with its state, the state alone when there is no battery but the
/// status is known, or unknown when the status could not be read.
fn battery_text(battery: &BatterySnapshot, absent: bool) -> String {
    let (percent, state) = battery_summary(battery);
    if battery.has_battery {
        format!("{percent} · {}", i18n::tr(state))
    } else if absent {
        i18n::tr(state)
    } else {
        // Do not claim there is no battery when the status is unknown.
        i18n::tr("controls.unknown")
    }
}

#[cfg(test)]
mod tests {
    use super::{Power, Tile, battery_summary, row_count};
    use crate::controls::feed::{List, Snapshot};
    use crate::controls::wlan::{Auth, Network};
    use vnotch_core::power::battery::BatterySnapshot;

    #[test]
    fn battery_tile_says_no_battery_only_when_windows_confirms_it() {
        use crate::power::Presence;
        let battery = BatterySnapshot::default();
        let tile = |presence| {
            let snap = Snapshot {
                battery_presence: presence,
                ..Snapshot::default()
            };
            super::tile_text(Tile::Battery, &snap, &battery).1
        };
        assert_eq!(
            tile(Presence::Absent),
            crate::i18n::tr("controls.noBattery")
        );
        // A failed read and the unknown flag (255) both map to `Unknown`.
        assert_eq!(tile(Presence::Unknown), crate::i18n::tr("controls.unknown"));
        // A battery that Windows reports but the selected source has no reading for is not "no battery" either.
        assert_eq!(tile(Presence::Present), crate::i18n::tr("controls.unknown"));
    }

    #[test]
    fn keep_awake_and_pin_tiles_follow_the_snapshot() {
        let battery = BatterySnapshot::default();
        let off = Snapshot::default();
        let awake = super::tile_text(Tile::KeepAwake, &off, &battery);
        assert_eq!(awake, ("controls.keepAwake", crate::i18n::tr("controls.off"), false));
        let pin_off = super::tile_text(Tile::AlwaysOnTop, &off, &battery);
        assert_eq!(pin_off.1, crate::i18n::tr("controls.pinNone"));
        assert!(!pin_off.2);
        let on = Snapshot {
            keep_awake: true,
            pinned_title: Some("Notepad".to_owned()),
            ..Snapshot::default()
        };
        assert!(super::tile_text(Tile::KeepAwake, &on, &battery).2);
        let pin_on = super::tile_text(Tile::AlwaysOnTop, &on, &battery);
        assert_eq!(pin_on.1, "Notepad");
        assert!(pin_on.2);
    }

    #[test]
    fn row_count_is_capped_and_follows_the_list() {
        let snap = Snapshot {
            networks: (0..9)
                .map(|i| Network {
                    name: format!("n{i}"),
                    signal: None,
                    secured: false,
                    saved: false,
                    auth: Auth::Open,
                })
                .collect(),
            ..Snapshot::default()
        };
        assert_eq!(row_count(&snap, Some(List::Wifi)), 4);
        assert_eq!(row_count(&snap, Some(List::Bluetooth)), 0);
        assert_eq!(row_count(&snap, None), 0);
    }

    #[test]
    fn battery_summary_reports_charge_and_state() {
        let mut battery = BatterySnapshot {
            percentage: 85,
            has_battery: true,
            ..BatterySnapshot::default()
        };
        assert_eq!(
            battery_summary(&battery),
            ("85%".to_owned(), "controls.onBattery")
        );
        battery.is_plugged_in = true;
        assert_eq!(battery_summary(&battery).1, "controls.pluggedIn");
        battery.is_charging = true;
        assert_eq!(battery_summary(&battery).1, "controls.charging");
        let none = BatterySnapshot::default();
        assert_eq!(battery_summary(&none).1, "controls.noBattery");
    }
}
