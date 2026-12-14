//! Wireless device batteries read straight from the HID interfaces of 2.4 GHz receivers and cabled devices.
//!
//! Each driver talks to the devices it recognises over HID and reports what it finds as [`DeviceStatus`] values. A
//! driver claims the `(vendor, product)` ids it handled, so the generic HID check, which runs last, does not report
//! them a second time. Bluetooth devices are not read here: `bluetooth_feed` already lists them.
//!
//! Every driver is read-only: it asks for a battery level and never writes settings to a device. The protocol
//! sources each driver rests on are listed in `docs/wireless-protocol-sources.md`.

use std::collections::HashSet;

pub mod aula;
pub mod generic;
pub mod hid_io;
pub mod logitech;

/// One battery-powered device as seen during a single poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceStatus {
    /// Stable identity across polls and USB ports.
    pub key: String,
    /// Human readable name.
    pub name: String,
    /// Level `0..=100`, or `None` when unknown right now.
    pub percent: Option<u8>,
    /// Charging right now.
    pub charging: bool,
    /// The receiver answered but the device sleeps: keep the last value.
    pub asleep: bool,
    /// `false`: receiver present, device switched off (hidden).
    pub connected: bool,
    /// Keep showing the last value this many seconds when the device stops answering.
    pub grace_sec: u32,
}

impl Default for DeviceStatus {
    fn default() -> Self {
        Self {
            key: String::new(),
            name: String::new(),
            percent: None,
            charging: false,
            asleep: false,
            connected: true,
            grace_sec: 0,
        }
    }
}

/// The `(vendor, product)` ids drivers already handled in one poll.
pub type Claimed = HashSet<(u16, u16)>;

/// Queries every supported device. Blocking (up to about ten seconds when a keyboard dozes): call it from a worker
/// thread. Drivers run fastest first and `emit` gets each batch as soon as its driver finishes, so a quick device
/// is not held back by a slow one. The generic check runs last, after every claim.
pub fn poll_all(mut emit: impl FnMut(&[DeviceStatus])) -> Vec<DeviceStatus> {
    let mut claimed = Claimed::new();
    let mut out = logitech::poll(&mut claimed);
    emit(&out);
    let aula = aula::poll(&mut claimed);
    emit(&aula);
    out.extend(aula);
    out.extend(generic::poll(&claimed));
    out
}

#[cfg(all(test, windows))]
mod tests {
    use std::time::Instant;

    /// Prints when each driver's batch arrives: a quick device must not wait for a dozing keyboard.
    #[test]
    #[ignore = "needs the receivers"]
    #[allow(clippy::print_stdout, reason = "prints timings for a manual check")]
    fn batches_arrive_as_each_driver_finishes() {
        let start = Instant::now();
        let all = super::poll_all(|batch| {
            let names: Vec<_> = batch
                .iter()
                .map(|d| (&d.name, d.percent, d.asleep))
                .collect();
            println!("+{:?} batch {names:?}", start.elapsed());
        });
        println!("+{:?} done: {} devices", start.elapsed(), all.len());
    }
}
