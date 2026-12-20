//! Paired Bluetooth devices through `Windows.Devices.Enumeration`. The query blocks on a WinRT async operation, so it runs
//! on the feed's worker thread. The Bluetooth radio itself is switched through [`super::radio`].

#[cfg(windows)]
use windows::Devices::Enumeration::DeviceInformation;
#[cfg(windows)]
use windows::Foundation::IPropertyValue;
#[cfg(windows)]
use windows::core::{HSTRING, Interface};

/// Devices of the Bluetooth protocol that Windows has paired with this PC.
#[cfg(windows)]
const PAIRED: &str = "System.Devices.Aep.ProtocolId:=\"{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}\" AND \
                      System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#True";
/// Whether the device is connected right now.
#[cfg(windows)]
const CONNECTED: &str = "System.Devices.Aep.IsConnected";
#[cfg(windows)]
const NAME: &str = "System.ItemNameDisplay";

/// A paired device as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// The device name.
    pub name: String,
    /// Whether the device is connected right now.
    pub connected: bool,
}

/// Sorts `devices` for display: connected first, then by name without case, and drops unnamed entries.
#[must_use]
pub fn ordered(mut devices: Vec<Device>) -> Vec<Device> {
    devices.retain(|d| !d.name.trim().is_empty());
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    devices
}

/// The paired Bluetooth devices, connected ones first. Empty when the query fails.
#[must_use]
pub fn paired_devices() -> Vec<Device> {
    query().map_or_else(|_| Vec::new(), ordered)
}

/// Runs the paired-device query.
///
/// # Errors
/// Returns the WinRT error when the query or a device read fails.
#[cfg(windows)]
pub fn query() -> windows::core::Result<Vec<Device>> {
    let filter = HSTRING::from(PAIRED);
    let properties: windows_collections::IIterable<HSTRING> = [CONNECTED, NAME]
        .into_iter()
        .map(HSTRING::from)
        .collect::<Vec<_>>()
        .into();
    let found =
        DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&filter, &properties)?
            .join()?;
    let mut devices = Vec::new();
    for index in 0..found.Size()? {
        let info = found.GetAt(index)?;
        devices.push(Device {
            name: info.Name()?.to_string(),
            connected: connected(&info),
        });
    }
    Ok(devices)
}

/// Linux has no paired-device query, so the list stays empty.
///
/// # Errors
/// Always fails on this platform.
#[cfg(not(windows))]
pub fn query() -> Result<Vec<Device>, String> {
    Err("unsupported on this platform".to_owned())
}

/// Whether `info` reports itself connected; `false` when the property is missing.
#[cfg(windows)]
fn connected(info: &DeviceInformation) -> bool {
    let read = || -> windows::core::Result<bool> {
        let properties = info.Properties()?;
        let value = properties.Lookup(&HSTRING::from(CONNECTED))?;
        value.cast::<IPropertyValue>()?.GetBoolean()
    };
    read().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::{Device, ordered};

    fn device(name: &str, connected: bool) -> Device {
        Device {
            name: name.to_owned(),
            connected,
        }
    }

    #[test]
    fn connected_devices_come_first_then_by_name() {
        let sorted = ordered(vec![
            device("zeta", false),
            device("Beta", true),
            device("alpha", false),
            device("Gamma", true),
        ]);
        let names: Vec<&str> = sorted.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Beta", "Gamma", "alpha", "zeta"]);
    }

    #[test]
    fn unnamed_devices_are_dropped() {
        let sorted = ordered(vec![device("  ", true), device("Mouse", false)]);
        assert_eq!(sorted, vec![device("Mouse", false)]);
    }
}
