//! The Battery Hub page: this PC's battery, every connected Bluetooth device that reports a level, and the
//! wireless devices `BatteryHub` reads.
//!
//! Display only apart from the wheel. The PC row leads, then the other devices lowest level first. Two columns
//! of `PER_COLUMN` rows fit a page; the wheel turns to the next page and an `n/N` mark shows it.

use std::collections::HashSet;

use vnotch_core::power::battery::{BatterySnapshot, BluetoothBatteryDevice};

use crate::wireless_feed::WirelessDevice;
use crate::draw::Color;
use crate::icon_data;
use crate::{i18n, theme};

/// Expanded page size in DIPs.
pub(crate) const PAGE_SIZE: (f64, f64) = (super::notch_chrome::NARROW, super::notch_chrome::MEDIUM);

const MARGIN_X: f32 = 24.0;
const COLUMN_GAP: f32 = 16.0;
const COLUMN_WIDTH: f32 = 208.0;
const COLUMN_LEFTS: [f32; 2] = [MARGIN_X, MARGIN_X + COLUMN_WIDTH + COLUMN_GAP];
pub(crate) const PER_COLUMN: usize = 3;
pub(crate) const LOW_PERCENT: u8 = 20;

const LOW_RED: Color = Color(255, 59, 48, 255);
const CHARGING_GREEN: Color = Color(48, 209, 88, 255);

/// Where a row's level comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BatteryKind {
    /// This PC's own battery.
    Pc,
    /// A connected Bluetooth device, read by Windows.
    Bluetooth,
    /// A wireless device that `BatteryHub` reads (2.4 GHz receivers and the like).
    Wireless,
}

/// One battery shown on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BatteryRow {
    pub name: String,
    /// Level `0..=100`, or `None` when the device reports none.
    pub percent: Option<u8>,
    pub charging: bool,
    /// Asleep: drawn faint, with the level it last reported.
    pub asleep: bool,
    pub kind: BatteryKind,
}

/// The rows to show: this PC's battery first when one is present, then the `BatteryHub` and Bluetooth devices that
/// report a level, lowest first. A Bluetooth device that `BatteryHub` also lists is shown once, as the `BatteryHub` row.
pub(crate) fn rows(
    pc: &BatterySnapshot,
    bluetooth: &[BluetoothBatteryDevice],
    wireless: &[WirelessDevice],
) -> Vec<BatteryRow> {
    let pc_row = pc.has_battery.then(|| BatteryRow {
        name: i18n::tr("batteryHub.pc"),
        percent: reading(pc.percentage),
        charging: pc.is_charging,
        asleep: false,
        kind: BatteryKind::Pc,
    });
    let from_wireless = wireless_rows(wireless);
    let known: HashSet<String> = from_wireless
        .iter()
        .map(|row| row.name.to_lowercase())
        .collect();
    let mut others = from_wireless;
    others.extend(bluetooth_rows(bluetooth, &known));
    others.sort_by_key(|row| row.percent);
    pc_row.into_iter().chain(others).collect()
}

/// The `BatteryHub` devices that report a level.
fn wireless_rows(wireless: &[WirelessDevice]) -> Vec<BatteryRow> {
    wireless
        .iter()
        .filter_map(|device| {
            device.percent.map(|percent| BatteryRow {
                name: device.name.clone(),
                percent: Some(percent),
                charging: device.charging,
                asleep: device.asleep,
                kind: BatteryKind::Wireless,
            })
        })
        .collect()
}

/// The connected Bluetooth devices that report a level, skipping names already in `known` (lowercase).
fn bluetooth_rows(
    bluetooth: &[BluetoothBatteryDevice],
    known: &HashSet<String>,
) -> Vec<BatteryRow> {
    bluetooth
        .iter()
        .filter(|device| device.is_connected && !known.contains(&device.name.to_lowercase()))
        .filter_map(|device| {
            reading(device.percentage).map(|percent| BatteryRow {
                name: device.name.clone(),
                percent: Some(percent),
                charging: false,
                asleep: false,
                kind: BatteryKind::Bluetooth,
            })
        })
        .collect()
}

/// A level as `0..=100`; `None` for the `-1` that means no reading.
fn reading(percentage: i32) -> Option<u8> {
    u8::try_from(percentage.min(100)).ok()
}

/// Rows per page: two columns of `PER_COLUMN`.
pub(crate) const PER_PAGE: usize = COLUMN_LEFTS.len() * PER_COLUMN;

/// Pages needed for `rows` rows; at least one.
pub(crate) const fn page_count(rows: usize) -> usize {
    if rows == 0 {
        1
    } else {
        rows.div_ceil(PER_PAGE)
    }
}

/// The page after a wheel `delta` (positive = up = previous page), clamped to `0..page_count(rows)`.
pub(crate) fn wheel_page(page: usize, rows: usize, delta: f32) -> usize {
    let last = page_count(rows) - 1;
    if delta > 0.0 {
        page.min(last).saturating_sub(1)
    } else if delta < 0.0 {
        (page + 1).min(last)
    } else {
        page.min(last)
    }
}

/// Two devices for the snapshot tool (`--sample batteryfew`): the short list that gets one wide column.
pub(crate) fn sample_few() -> Vec<BatteryRow> {
    let row = |name: &str, percent: u8| BatteryRow {
        name: name.to_owned(),
        percent: Some(percent),
        charging: false,
        asleep: false,
        kind: BatteryKind::Wireless,
    };
    vec![
        row("Logitech Signature M650", 95),
        BatteryRow {
            charging: true,
            ..row("AULA wireless keyboard", 100)
        },
    ]
}

/// Labeled rows for the offscreen snapshot tool (`--sample battery`); the app never uses them.
pub(crate) fn sample_rows() -> Vec<BatteryRow> {
    let row = |name: &str, percent: u8, kind| BatteryRow {
        name: name.to_owned(),
        percent: Some(percent),
        charging: false,
        asleep: false,
        kind,
    };
    let pc = BatteryRow {
        charging: true,
        ..row("This PC", 64, BatteryKind::Pc)
    };
    let pen = BatteryRow {
        asleep: true,
        ..row("Pen", 65, BatteryKind::Wireless)
    };
    vec![
        pc,
        row("Mouse", 15, BatteryKind::Bluetooth),
        row("Keyboard", 25, BatteryKind::Wireless),
        row("Headset", 35, BatteryKind::Bluetooth),
        row("Earbuds", 45, BatteryKind::Bluetooth),
        row("Gamepad", 55, BatteryKind::Bluetooth),
        pen,
        row("Remote", 75, BatteryKind::Bluetooth),
        row("Last device", 85, BatteryKind::Bluetooth),
    ]
}

/// The state word and its ink: charging green, low red, asleep faint, nothing otherwise.
pub(crate) fn status(row: &BatteryRow) -> Option<(&'static str, Color)> {
    if row.charging {
        Some(("batteryHub.charging", CHARGING_GREEN))
    } else if row.percent.is_some_and(|p| p <= LOW_PERCENT) {
        Some(("batteryHub.low", LOW_RED))
    } else if row.asleep {
        Some(("batteryHub.asleep", theme::ink_faint()))
    } else {
        None
    }
}

/// Device kinds by the words their names carry, first match wins.
const KINDS: [(&[&str], &str); 8] = [
    (
        &[
            "mouse",
            "mice",
            "rato",
            "signature m",
            "mx master",
            "mx anywhere",
            "pebble",
        ],
        icon_data::DEV_MOUSE,
    ),
    (&["keyboard", "teclado", "keypad"], icon_data::DEV_KEYBOARD),
    (
        &[
            "headset",
            "headphone",
            "earbud",
            "buds",
            "airpods",
            "fone",
            "wh-1000",
            "wf-1000",
        ],
        icon_data::DEV_HEADPHONES,
    ),
    (
        &[
            "gamepad",
            "controller",
            "controle",
            "xbox",
            "dualsense",
            "dualshock",
            "joy-con",
        ],
        icon_data::DEV_GAMEPAD,
    ),
    (&["stylus", "pencil", "caneta"], icon_data::DEV_PEN),
    (&["watch"], icon_data::DEV_WATCH),
    (&["microphone"], icon_data::DEV_MIC),
    // Last: "phone" is inside "microphone" and "headphones", and "galaxy" and "pixel" also name watches and buds.
    (&["phone", "galaxy", "pixel"], icon_data::DEV_PHONE),
];

/// The icon of a row's device: its kind guessed from the name, the laptop for this PC.
pub(crate) fn device_icon(row: &BatteryRow) -> &'static str {
    if row.kind == BatteryKind::Pc {
        return icon_data::DEV_LAPTOP;
    }
    let name = row.name.to_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|key| name.contains(key));
    // "pen" alone would match "open", so it only counts as a whole word.
    let pen_word = name.split_whitespace().any(|word| word == "pen");
    KINDS
        .iter()
        .find(|(keys, icon)| has(keys) || (pen_word && *icon == icon_data::DEV_PEN))
        .map_or(icon_data::DEV_BLUETOOTH, |(_, icon)| icon)
}

/// The battery glyph for a row's level: charging, empty to full, or a warning when there is no reading.
pub(crate) fn level_icon(row: &BatteryRow) -> &'static str {
    match (row.charging, row.percent) {
        (true, _) => icon_data::BAT_CHARGING,
        (false, None) => icon_data::BAT_WARNING,
        (false, Some(p)) if p <= 10 => icon_data::BAT_EMPTY,
        (false, Some(p)) if p <= 35 => icon_data::BAT_LOW,
        (false, Some(p)) if p <= 65 => icon_data::BAT_MEDIUM,
        (false, Some(p)) if p <= 90 => icon_data::BAT_HIGH,
        (false, Some(_)) => icon_data::BAT_FULL,
    }
}

#[cfg(test)]
mod tests {
    use super::{BatteryKind, BatteryRow, device_icon, page_count, rows, sample_rows, wheel_page};
    use crate::wireless_feed::WirelessDevice;
    use vnotch_core::power::battery::{BatterySnapshot, BluetoothBatteryDevice};

    fn device(name: &str, percentage: i32, is_connected: bool) -> BluetoothBatteryDevice {
        BluetoothBatteryDevice {
            id: name.to_owned(),
            name: name.to_owned(),
            percentage,
            is_connected,
        }
    }

    fn wireless_device(name: &str, percent: Option<u8>) -> WirelessDevice {
        WirelessDevice {
            key: String::new(),
            grace_sec: 0,
            name: name.to_owned(),
            percent,
            charging: false,
            asleep: false,
        }
    }

    fn pc(percentage: i32) -> BatterySnapshot {
        BatterySnapshot {
            percentage,
            has_battery: true,
            ..BatterySnapshot::default()
        }
    }

    #[test]
    fn pc_row_leads_then_bluetooth_lowest_first() {
        let devices = [
            device("Mouse", 70, true),
            device("Earbuds", 20, true),
            device("Keyboard", 45, true),
        ];
        let got: Vec<_> = rows(&pc(80), &devices, &[])
            .iter()
            .map(|row| (row.kind, row.percent))
            .collect();
        assert_eq!(
            got,
            [
                (BatteryKind::Pc, Some(80)),
                (BatteryKind::Bluetooth, Some(20)),
                (BatteryKind::Bluetooth, Some(45)),
                (BatteryKind::Bluetooth, Some(70)),
            ]
        );
    }

    #[test]
    fn wireless_devices_sit_with_bluetooth_and_win_duplicate_names() {
        let bluetooth = [device("Mouse", 40, true), device("Pen", 90, true)];
        let wireless = [
            wireless_device("mouse", Some(70)),
            wireless_device("Keyboard", Some(55)),
        ];
        let rows = rows(&BatterySnapshot::default(), &bluetooth, &wireless);
        let got: Vec<_> = rows
            .iter()
            .map(|row| (row.kind, row.name.as_str(), row.percent))
            .collect();
        assert_eq!(
            got,
            [
                (BatteryKind::Wireless, "Keyboard", Some(55)),
                (BatteryKind::Wireless, "mouse", Some(70)),
                (BatteryKind::Bluetooth, "Pen", Some(90)),
            ]
        );
    }

    #[test]
    fn wireless_without_level_is_hidden_and_asleep_is_kept() {
        let mut dozing = wireless_device("Mouse", Some(30));
        dozing.asleep = true;
        let wireless = [wireless_device("Ghost", None), dozing];
        let rows = rows(&BatterySnapshot::default(), &[], &wireless);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].asleep);
        assert_eq!(rows[0].kind, BatteryKind::Wireless);
    }

    #[test]
    fn absent_pc_battery_is_hidden() {
        let rows = rows(
            &BatterySnapshot::default(),
            &[device("Mouse", 70, true)],
            &[],
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, BatteryKind::Bluetooth);
        assert_eq!(rows[0].name, "Mouse");
    }

    #[test]
    fn disconnected_and_unreadable_devices_are_hidden() {
        let devices = [
            device("Old", 60, false),
            device("Silent", -1, true),
            device("Mouse", 33, true),
        ];
        let rows = rows(&BatterySnapshot::default(), &devices, &[]);
        let names: Vec<_> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["Mouse"]);
    }

    #[test]
    fn wheel_reaches_the_last_row_and_stops_at_both_ends() {
        let n = sample_rows().len();
        assert_eq!(
            (page_count(n), page_count(6), page_count(7), page_count(0)),
            (2, 1, 2, 1)
        );
        assert_eq!(wheel_page(0, n, -120.0), 1);
        assert_eq!(wheel_page(1, n, -120.0), 1);
        assert_eq!(wheel_page(1, n, 120.0), 0);
        assert_eq!(wheel_page(0, n, 120.0), 0);
        assert_eq!(wheel_page(5, n, 0.0), 1);
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one assertion per device-name case")]
    fn device_icons_follow_the_name_not_a_substring() {
        let icon = |name: &str, kind| {
            device_icon(&BatteryRow {
                name: name.to_owned(),
                percent: Some(50),
                charging: false,
                asleep: false,
                kind,
            })
        };
        let wireless = BatteryKind::Wireless;
        assert_eq!(
            icon("Logitech Signature M650", wireless),
            crate::icon_data::DEV_MOUSE
        );
        assert_eq!(
            icon("AULA wireless keyboard", wireless),
            crate::icon_data::DEV_KEYBOARD
        );
        assert_eq!(icon("Pen", wireless), crate::icon_data::DEV_PEN);
        assert_eq!(icon("USB Microphone", wireless), crate::icon_data::DEV_MIC);
        assert_eq!(
            icon("Galaxy Watch 6", wireless),
            crate::icon_data::DEV_WATCH
        );
        assert_eq!(
            icon("Pixel Buds Pro", wireless),
            crate::icon_data::DEV_HEADPHONES
        );
        assert_eq!(icon("Galaxy S24", wireless), crate::icon_data::DEV_PHONE);
        assert_eq!(
            icon("Open Receiver", wireless),
            crate::icon_data::DEV_BLUETOOTH
        );
        assert_eq!(
            icon("Anything", BatteryKind::Pc),
            crate::icon_data::DEV_LAPTOP
        );
    }
}
