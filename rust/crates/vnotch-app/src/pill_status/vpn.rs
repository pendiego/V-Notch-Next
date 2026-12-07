//! Windows VPN connections, as the built-in client reports them through `RasEnumConnections`.
//!
//! Third-party VPN clients that do not register a RAS connection (`OpenVPN`, `WireGuard`) are not seen.

#[cfg(windows)]
use std::mem::size_of;

#[cfg(windows)]
use windows_sys::Win32::NetworkManagement::Rras::{RASCONNW, RasEnumConnectionsW};

#[cfg(windows)]
/// `ERROR_BUFFER_TOO_SMALL`: the call wants a bigger array; its byte count says how big.
const ERROR_BUFFER_TOO_SMALL: u32 = 603;

#[cfg(not(windows))]
/// No RAS connections are listed on this platform yet.
#[must_use]
pub fn active_connection() -> Option<String> {
    None
}

#[cfg(windows)]
/// The name of the first active RAS connection, if any.
#[must_use]
pub fn active_connection() -> Option<String> {
    connection_names().into_iter().next()
}

#[cfg(windows)]
fn connection_names() -> Vec<String> {
    let entry = u32::try_from(size_of::<RASCONNW>()).unwrap_or(u32::MAX);
    let mut capacity = 8usize;
    for _ in 0..3 {
        let mut conns: Vec<RASCONNW> = (0..capacity).map(|_| blank(entry)).collect();
        let mut bytes = entry.saturating_mul(u32::try_from(capacity).unwrap_or(u32::MAX));
        let mut count = 0u32;
        // SAFETY: `conns` holds `capacity` entries whose total size is `bytes`, and each entry carries its own size
        // as RAS requires; `count` and `bytes` are valid out-pointers for the duration of the call.
        let status =
            unsafe { RasEnumConnectionsW(conns.as_mut_ptr(), &raw mut bytes, &raw mut count) };
        if status == ERROR_BUFFER_TOO_SMALL {
            capacity = usize::try_from(bytes / entry.max(1)).unwrap_or(capacity) + 1;
            continue;
        }
        if status != 0 {
            return Vec::new();
        }
        let shown = usize::try_from(count).unwrap_or(0).min(conns.len());
        return conns[..shown]
            .iter()
            .map(|conn| wide_name(&conn.szEntryName))
            .collect();
    }
    Vec::new()
}

#[cfg(windows)]
/// An all-zero RAS entry with its size set, the form the enumeration expects.
fn blank(size: u32) -> RASCONNW {
    // SAFETY: RASCONNW is a plain C struct of integers, wide-character arrays and a GUID, for which all-zero bytes
    // are a valid value.
    let mut entry: RASCONNW = unsafe { std::mem::zeroed() };
    entry.dwSize = size;
    entry
}

#[cfg(windows)]
/// The NUL-terminated wide string in `units`, as text.
fn wide_name(units: &[u16]) -> String {
    let len = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..len])
}
