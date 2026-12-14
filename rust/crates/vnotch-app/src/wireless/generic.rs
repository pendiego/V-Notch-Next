//! Standard HID battery reporting.
//!
//! Written from the public USB-IF HID Usage Tables (Generic Device Controls 0x06 / Battery Strength 0x20; Battery
//! System 0x85 / Absolute State of Charge 0x65, Remaining Capacity 0x66, Full Charge Capacity 0x67) and the
//! Microsoft HID documentation, see the `generic.rs` section of `docs/wireless-protocol-sources.md`. No vendor
//! protocol is involved and nothing is ever written to a device.

use std::collections::HashSet;
use std::time::Duration;

use super::hid_io::{self, HidHandle, HidInfo, ReportKind, ValueCap};
use super::{Claimed, DeviceStatus};

const PAGE_GENERIC_CONTROLS: u16 = 0x06;
const USAGE_BATTERY_STRENGTH: u16 = 0x20;
const PAGE_BATTERY_SYSTEM: u16 = 0x85;
const USAGE_ABSOLUTE_CHARGE: u16 = 0x65;
const USAGE_REMAINING_CAPACITY: u16 = 0x66;
const USAGE_FULL_CHARGE_CAPACITY: u16 = 0x67;
/// Power Device page: UPS and similar mains-backed equipment.
const PAGE_POWER_DEVICE: u16 = 0x84;
/// Digitizers: touch screens and pens.
const PAGE_DIGITIZER: u16 = 0x0D;

/// Input reports only arrive when the device sends them, so wait briefly and only a few times.
const INPUT_WAIT: Duration = Duration::from_millis(150);
const INPUT_TRIES: usize = 3;

/// Collections that must not be probed: UPS-class and digitizers, or a device a driver already handled.
fn skipped(info: &HidInfo, claimed: &Claimed) -> bool {
    matches!(info.usage_page, PAGE_POWER_DEVICE | PAGE_DIGITIZER)
        || claimed.contains(&(info.vendor_id, info.product_id))
}

/// Identity of a physical device for the "read once" rule.
fn device_id(info: &HidInfo) -> (u16, u16, Option<u8>) {
    (info.vendor_id, info.product_id, info.interface)
}

/// Stable key shared by every collection of one product.
fn key(info: &HidInfo) -> String {
    format!("hid:{:04X}:{:04X}", info.vendor_id, info.product_id)
}

fn status(info: &HidInfo, percent: u8) -> DeviceStatus {
    let name = info.product.trim();
    DeviceStatus {
        key: key(info),
        name: if name.is_empty() {
            "Wireless device".to_owned()
        } else {
            name.to_owned()
        },
        percent: Some(percent),
        ..DeviceStatus::default()
    }
}

/// Remaining over full-charge capacity as a percentage; `None` when the full capacity is zero.
fn capacity_percent(remaining: u32, full: u32) -> Option<u8> {
    if full == 0 {
        return None;
    }
    u8::try_from((u64::from(remaining) * 100 / u64::from(full)).min(100)).ok()
}

/// Raw value of `cap` from the device, `None` when it does not answer.
fn read_raw(h: &mut HidHandle, info: &HidInfo, kind: ReportKind, cap: &ValueCap) -> Option<u32> {
    match kind {
        ReportKind::Feature => {
            let report = h.get_feature(cap.report_id)?;
            h.parse_value(kind, &report, cap)
        }
        ReportKind::Input => {
            let mut full = HidHandle::open(info)?;
            (0..INPUT_TRIES).find_map(|_| {
                let report = full.read(INPUT_WAIT)?;
                full.parse_value(kind, &report, cap)
            })
        }
    }
}

/// The battery level one collection reports in `kind` reports, if any.
fn read_percent(h: &mut HidHandle, info: &HidInfo, kind: ReportKind) -> Option<u8> {
    for (page, usage) in [
        (PAGE_GENERIC_CONTROLS, USAGE_BATTERY_STRENGTH),
        (PAGE_BATTERY_SYSTEM, USAGE_ABSOLUTE_CHARGE),
    ] {
        if let Some(cap) = h.find_value(kind, page, usage)
            && let Some(raw) = read_raw(h, info, kind, &cap)
            && let Some(p) = cap.percent(raw)
        {
            return Some(p);
        }
    }
    let rem = h.find_value(kind, PAGE_BATTERY_SYSTEM, USAGE_REMAINING_CAPACITY)?;
    let full = h.find_value(kind, PAGE_BATTERY_SYSTEM, USAGE_FULL_CHARGE_CAPACITY)?;
    let rem = read_raw(h, info, kind, &rem)?;
    let full = read_raw(h, info, kind, &full)?;
    capacity_percent(rem, full)
}

/// Devices that report a level through the standard HID battery usages.
#[must_use]
pub fn poll(claimed: &Claimed) -> Vec<DeviceStatus> {
    let mut done = HashSet::new();
    let mut reported = HashSet::new();
    let mut out = Vec::new();
    for info in hid_io::enumerate() {
        if skipped(&info, claimed)
            || done.contains(&device_id(&info))
            || reported.contains(&key(&info))
        {
            continue;
        }
        let Some(mut h) = HidHandle::open_query_only(&info) else {
            continue;
        };
        let found = [ReportKind::Feature, ReportKind::Input]
            .into_iter()
            .find_map(|kind| read_percent(&mut h, &info, kind));
        if let Some(percent) = found {
            done.insert(device_id(&info));
            reported.insert(key(&info));
            out.push(status(&info, percent));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(page: u16, vid: u16, pid: u16, product: &str) -> HidInfo {
        HidInfo {
            path: String::new(),
            vendor_id: vid,
            product_id: pid,
            interface: Some(1),
            usage_page: page,
            usage: 1,
            input_len: 0,
            output_len: 0,
            feature_len: 0,
            product: product.to_owned(),
        }
    }

    #[test]
    fn skips_ups_digitizers_and_claimed() {
        let mut claimed = Claimed::new();
        claimed.insert((0x1234, 0x0002));
        assert!(skipped(&info(0x84, 1, 1, ""), &claimed));
        assert!(skipped(&info(0x0D, 1, 1, ""), &claimed));
        assert!(skipped(&info(0x01, 0x1234, 0x0002, ""), &claimed));
        assert!(!skipped(&info(0x01, 0x1234, 0x0003, ""), &claimed));
    }

    #[test]
    fn names_and_keys() {
        let s = status(&info(1, 0x046D, 0xB01A, " Pad "), 42);
        assert_eq!((s.key.as_str(), s.name.as_str()), ("hid:046D:B01A", "Pad"));
        assert_eq!((s.percent, s.grace_sec, s.connected), (Some(42), 0, true));
        assert_eq!(status(&info(1, 1, 2, "  "), 1).name, "Wireless device");
    }

    #[test]
    fn capacity_scaling() {
        assert_eq!(capacity_percent(1500, 3000), Some(50));
        assert_eq!(capacity_percent(4000, 3000), Some(100));
        assert_eq!(capacity_percent(1, 0), None);
    }

    #[test]
    fn device_identity_includes_interface() {
        let mut a = info(1, 1, 2, "");
        let b = a.clone();
        a.interface = Some(2);
        assert_ne!(device_id(&a), device_id(&b));
        assert_eq!(key(&a), key(&b));
    }

    #[test]
    #[ignore = "needs the receiver"]
    #[allow(
        clippy::print_stdout,
        reason = "prints what the receiver returned for a manual check"
    )]
    fn hardware_generic_poll() {
        println!("{:?}", poll(&Claimed::new()));
    }
}
