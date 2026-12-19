//! System controls behind the Controls page: Wi-Fi, Bluetooth, dark theme, display brightness, VPN, system metrics and
//! power actions.
//!
//! Every call that can block (WinRT radio and device queries, `netsh`, DDC/CI monitor I/O, PDH sampling) runs on the
//! worker thread in [`feed`]. The page reads the last published snapshot and sends commands; it never waits on the OS.

pub mod bluetooth;
pub mod brightness;
pub mod confirm;
pub mod feed;
pub mod keep_awake;
pub mod netsh;
pub mod pin;
pub mod power;
pub mod radio;
pub mod stats;
pub mod theme;
pub mod vpn;
pub mod wlan;

/// Overwrites a secret string in place, then empties it.
pub fn wipe_string(text: &mut String) {
    // SAFETY: writing zero bytes keeps the string valid UTF-8, and `clear` resets its length. Volatile writes
    // prevent the compiler from removing the wipe before the buffer is released.
    for byte in unsafe { text.as_bytes_mut() } {
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    text.clear();
}

/// Overwrites a UTF-16 buffer with zeroes.
pub fn wipe_u16(buffer: &mut [u16]) {
    for unit in buffer {
        // SAFETY: `unit` is a valid writable slot in the slice; writing is volatile so it is not elided.
        unsafe { std::ptr::write_volatile(unit, 0) };
    }
}

/// Overwrites a byte buffer with zeroes.
pub fn wipe_u8(buffer: &mut [u8]) {
    for byte in buffer {
        // SAFETY: `byte` is a valid writable slot in the slice; writing is volatile so it is not elided.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
}
