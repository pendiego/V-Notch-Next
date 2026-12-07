//! Whether a VPN (or any remote-access) connection is up, through `RasEnumConnectionsW`.

#[cfg(windows)]
use std::mem::size_of;

#[cfg(windows)]
use windows_sys::Win32::NetworkManagement::Rras::{
    ERROR_BUFFER_TOO_SMALL, RASCONNW, RasEnumConnectionsW,
};

/// The phonebook name of the first active connection, or `None` when none is up or the query fails.
#[cfg(windows)]
#[must_use]
pub fn active_connection() -> Option<String> {
    let entry = size_of::<RASCONNW>();
    let mut bytes = u32::try_from(entry).ok()?;
    let mut count = 0u32;
    let mut buffer = connections(1);
    // SAFETY: `buffer` holds `bytes` bytes of `RASCONNW` entries, each with its `dwSize` set below.
    let mut status =
        unsafe { RasEnumConnectionsW(buffer.as_mut_ptr(), &raw mut bytes, &raw mut count) };
    if status == ERROR_BUFFER_TOO_SMALL {
        buffer = connections(usize::try_from(bytes).ok()?.div_ceil(entry).max(1));
        // SAFETY: as above, with the buffer now sized to the byte count Windows asked for.
        status =
            unsafe { RasEnumConnectionsW(buffer.as_mut_ptr(), &raw mut bytes, &raw mut count) };
    }
    if status != 0 || count == 0 {
        return None;
    }
    let first = buffer.first()?;
    let name: Vec<u16> = first
        .szEntryName
        .iter()
        .take_while(|&&unit| unit != 0)
        .copied()
        .collect();
    let name = String::from_utf16_lossy(&name);
    (!name.is_empty()).then_some(name)
}

/// Linux has no RAS connection query, so no VPN is reported.
#[cfg(not(windows))]
#[must_use]
pub fn active_connection() -> Option<String> {
    None
}

/// `n` zeroed connection entries, each with `dwSize` set to the entry size as the API requires.
#[cfg(windows)]
fn connections(n: usize) -> Vec<RASCONNW> {
    let size = u32::try_from(size_of::<RASCONNW>()).unwrap_or(0);
    (0..n)
        .map(|_| {
            // SAFETY: an all-zero `RASCONNW` is a valid starting value; the API overwrites the fields it fills.
            let mut entry: RASCONNW = unsafe { std::mem::zeroed() };
            entry.dwSize = size;
            entry
        })
        .collect()
}
