//! System controls behind the Controls page: Wi-Fi, Bluetooth, dark theme, display brightness, VPN, system metrics and
//! power actions.
//!
//! Every call that can block (WinRT radio and device queries, `netsh`, DDC/CI monitor I/O, PDH sampling) runs on the
//! worker thread in [`feed`]. The page reads the last published snapshot and sends commands; it never waits on the OS.

pub mod bluetooth;
pub mod brightness;
pub mod confirm;
pub mod feed;
pub mod netsh;
pub mod power;
pub mod radio;
pub mod stats;
pub mod theme;
pub mod vpn;
