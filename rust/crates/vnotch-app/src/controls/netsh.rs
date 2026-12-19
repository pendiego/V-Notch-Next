//! Wi-Fi network state through `netsh wlan`: the connected name, the scan list, and connect or disconnect.
//!
//! The WinRT radio API switches Wi-Fi on and off (see [`super::radio`]); it does not report the connected SSID without
//! location access, so `netsh` covers the SSID and the scan. `netsh` writes the OEM code page, which [`decode`] reads,
//! and the parsers match the `SSID` key and the `%` signal value, which stay the same in every display language.

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use std::process::Command;

#[cfg(windows)]
use windows_sys::Win32::Globalization::{GetOEMCP, MultiByteToWideChar};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// Decodes `netsh` output from the OEM code page, falling back to UTF-8.
#[cfg(windows)]
#[must_use]
pub fn decode(bytes: &[u8]) -> String {
    let lossy = || String::from_utf8_lossy(bytes).into_owned();
    let Ok(len) = i32::try_from(bytes.len()) else {
        return lossy();
    };
    // SAFETY: `GetOEMCP` takes no arguments and only reads process state.
    let code_page = unsafe { GetOEMCP() };
    // SAFETY: a null output buffer asks only for the number of UTF-16 units needed.
    let needed =
        unsafe { MultiByteToWideChar(code_page, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0) };
    let Ok(needed) = usize::try_from(needed) else {
        return lossy();
    };
    let mut wide = vec![0u16; needed];
    let Ok(capacity) = i32::try_from(needed) else {
        return lossy();
    };
    // SAFETY: `wide` holds `capacity` units, as the sizing call reported.
    let written = unsafe {
        MultiByteToWideChar(
            code_page,
            0,
            bytes.as_ptr(),
            len,
            wide.as_mut_ptr(),
            capacity,
        )
    };
    match usize::try_from(written) {
        Ok(count) => String::from_utf16_lossy(&wide[..count]),
        Err(_) => lossy(),
    }
}

/// Linux has no `netsh`, so every Wi-Fi command fails.
///
/// # Errors
/// Always fails on this platform.
#[cfg(not(windows))]
pub fn run(_args: &[&str]) -> Result<String, String> {
    Err("unsupported on this platform".to_owned())
}

/// Runs `netsh wlan` with `args`, returning its output when it succeeds, or the output as the error otherwise.
///
/// # Errors
/// Returns the command's output when it exits unsuccessfully, or the spawn error.
#[cfg(windows)]
pub fn run(args: &[&str]) -> Result<String, String> {
    let output = Command::new("netsh")
        .arg("wlan")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    let text = decode(&output.stdout);
    if output.status.success() {
        Ok(text)
    } else {
        Err(format!("{}{}", text.trim(), decode(&output.stderr).trim()))
    }
}

/// The SSID the Wi-Fi adapter is connected to, from `netsh wlan show interfaces`.
#[must_use]
pub fn connected_ssid() -> Option<String> {
    run(&["show", "interfaces"])
        .ok()
        .and_then(|output| parse_connected_ssid(&output))
}

/// Joins the network `ssid`, which needs a saved profile.
///
/// # Errors
/// Returns the `netsh` output when the join fails, or a message for a name `netsh` cannot take.
pub fn connect(ssid: &str) -> Result<(), String> {
    if ssid.is_empty() || ssid.contains('"') {
        return Err(format!("unusable network name {ssid}"));
    }
    run(&["connect", &format!("name={ssid}")]).map(|_| ())
}

/// Leaves the current Wi-Fi network.
///
/// # Errors
/// Returns the `netsh` output when the disconnect fails.
pub fn disconnect() -> Result<(), String> {
    run(&["disconnect"]).map(|_| ())
}

/// The value of the `SSID` line of `show interfaces`, or `None` when no network is joined.
#[must_use]
pub fn parse_connected_ssid(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let (key, value) = line.trim().split_once(':')?;
        (key.trim() == "SSID")
            .then(|| value.trim().to_owned())
            .filter(|name| !name.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::parse_connected_ssid;

    const INTERFACES: &str = "\
There is 1 interface on the system:

    Name                   : Wi-Fi
    Description            : Intel(R) Wi-Fi 6 AX201
    State                  : connected
    SSID                   : Casa 5G
    BSSID                  : aa:bb:cc:dd:ee:ff
    Signal                 : 84%
";

    #[test]
    fn connected_ssid_reads_the_ssid_line_only() {
        assert_eq!(parse_connected_ssid(INTERFACES).as_deref(), Some("Casa 5G"));
    }

    #[test]
    fn connected_ssid_is_none_when_disconnected() {
        let output = "    State : disconnected\n    BSSID : aa:bb:cc:dd:ee:ff\n";
        assert_eq!(parse_connected_ssid(output), None);
    }

    #[test]
    fn connected_ssid_ignores_empty_name() {
        assert_eq!(parse_connected_ssid("    SSID   :   \n"), None);
    }

}
