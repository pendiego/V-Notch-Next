//! Wi-Fi networks through the native WLAN API: the scan with security and saved state, and joining a new secured
//! network with a temporary profile (Windows uses a temporary profile; the app keeps no password).

/// How a network authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// No password.
    Open,
    /// WPA2 Personal.
    Wpa2Psk,
    /// WPA3 Personal.
    Wpa3Sae,
    /// A method this app cannot join without a saved profile (enterprise, WPA, WEP).
    Unsupported,
}

/// One visible network from the scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    /// The network name.
    pub name: String,
    /// Signal strength in percent, when the scan reports one.
    pub signal: Option<u8>,
    /// Whether the network requires a password.
    pub secured: bool,
    /// Whether Windows already has a profile for it.
    pub saved: bool,
    /// Authentication type.
    pub auth: Auth,
}

const RSNA_PSK: i32 = 7;
const WPA3_SAE: i32 = 9;

/// Authentication from the scan's security flag and default algorithm.
#[must_use]
pub fn auth_of(secured: bool, algorithm: i32) -> Auth {
    if !secured {
        Auth::Open
    } else {
        match algorithm {
            RSNA_PSK => Auth::Wpa2Psk,
            WPA3_SAE => Auth::Wpa3Sae,
            _ => Auth::Unsupported,
        }
    }
}

/// Escapes text for XML element content.
fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// The WLAN profile XML for `auth`, escaping the SSID and password.
///
/// # Errors
/// Returns `"controls.error.wifiEnterprise"` for an authentication this app cannot join.
pub fn profile_xml(auth: Auth, ssid: &str, password: &str) -> Result<String, &'static str> {
    let (authentication, encryption) = match auth {
        Auth::Open => ("open", "none"),
        Auth::Wpa2Psk => ("WPA2PSK", "AES"),
        Auth::Wpa3Sae => ("WPA3SAE", "AES"),
        Auth::Unsupported => return Err("controls.error.wifiEnterprise"),
    };
    let ssid = escape_xml(ssid);
    let shared_key = if auth == Auth::Open {
        String::new()
    } else {
        format!(
            "<sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
            escape_xml(password)
        )
    };
    Ok(format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{ssid}</name><SSIDConfig><SSID><name>{ssid}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>manual</connectionMode><MSM><security><authEncryption><authentication>{authentication}</authentication><encryption>{encryption}</encryption><useOneX>false</useOneX></authEncryption>{shared_key}</security></MSM></WLANProfile>"
    ))
}

/// Reads a NUL-terminated UTF-16 buffer (a fixed-size WLAN field), lossily.
#[cfg(windows)]
fn wide_field(field: &[u16]) -> String {
    let len = field.iter().position(|&c| c == 0).unwrap_or(field.len());
    String::from_utf16_lossy(&field[..len])
}

/// Decodes the SSID bytes of a scan entry.
#[cfg(windows)]
fn ssid_of(entry: &windows_sys::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK) -> String {
    let len = usize::try_from(entry.dot11Ssid.uSSIDLength)
        .unwrap_or(0)
        .min(entry.dot11Ssid.ucSSID.len());
    String::from_utf8_lossy(&entry.dot11Ssid.ucSSID[..len]).into_owned()
}

/// The visible networks, strongest first, one per SSID.
#[cfg(windows)]
#[must_use]
pub fn networks() -> Vec<Network> {
    use windows_sys::Win32::NetworkManagement::WiFi::{
        WLAN_AVAILABLE_NETWORK_HAS_PROFILE, WlanCloseHandle, WlanEnumInterfaces,
        WlanFreeMemory, WlanGetAvailableNetworkList, WlanOpenHandle,
    };
    let mut handle = std::ptr::null_mut();
    let mut negotiated = 0u32;
    // SAFETY: the call writes the handle and the negotiated version into valid locals.
    if unsafe { WlanOpenHandle(2, std::ptr::null(), &raw mut negotiated, &raw mut handle) } != 0 {
        return Vec::new();
    }
    let mut interfaces: *mut windows_sys::Win32::NetworkManagement::WiFi::WLAN_INTERFACE_INFO_LIST =
        std::ptr::null_mut();
    // SAFETY: `handle` is an open WLAN client handle and `interfaces` receives the list.
    let enum_result = unsafe { WlanEnumInterfaces(handle, std::ptr::null(), &raw mut interfaces) };
    if enum_result != 0 || interfaces.is_null() {
        // SAFETY: closes the handle opened above.
        unsafe { WlanCloseHandle(handle, std::ptr::null()) };
        return Vec::new();
    }
    let mut out: Vec<Network> = Vec::new();
    // SAFETY: the list pointer is non-null and `InterfaceInfo` has `dwNumberOfItems` entries.
    let has_interface = unsafe { (*interfaces).dwNumberOfItems > 0 };
    let guid = if has_interface {
        // SAFETY: the count is at least one, so entry 0 is inside the list.
        unsafe { (*interfaces).InterfaceInfo[0].InterfaceGuid }
    } else {
        // SAFETY: the interface list was allocated by WLAN and is no longer used.
        unsafe { WlanFreeMemory(interfaces.cast()) };
        // SAFETY: closes the handle opened above.
        unsafe { WlanCloseHandle(handle, std::ptr::null()) };
        return Vec::new();
    };
    let mut list: *mut windows_sys::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK_LIST =
        std::ptr::null_mut();
    // SAFETY: `guid` belongs to the interface list and `list` receives the network list.
    if unsafe {
        WlanGetAvailableNetworkList(handle, &raw const guid, 0, std::ptr::null(), &raw mut list)
    } == 0
        && !list.is_null()
    {
        // SAFETY: `list` is the allocated list with `dwNumberOfItems` entries.
        let entries = unsafe {
            std::slice::from_raw_parts(
                (*list).Network.as_ptr(),
                usize::try_from((*list).dwNumberOfItems).unwrap_or(0),
            )
        };
        for entry in entries {
            let name = ssid_of(entry);
            if name.is_empty() {
                continue;
            }
            let secured = entry.bSecurityEnabled != 0;
            let network = Network {
                name,
                signal: u8::try_from(entry.wlanSignalQuality.min(100)).ok(),
                secured,
                saved: entry.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0,
                auth: auth_of(secured, entry.dot11DefaultAuthAlgorithm),
            };
            match out.iter_mut().find(|n| n.name == network.name) {
                Some(existing) => {
                    if network.signal > existing.signal {
                        existing.signal = network.signal;
                    }
                    existing.saved |= network.saved;
                }
                None => out.push(network),
            }
        }
        // SAFETY: the list was allocated by WLAN and is no longer used.
        unsafe { WlanFreeMemory(list.cast()) };
    }
    // SAFETY: the interface list was allocated by WLAN and is no longer used.
    unsafe { WlanFreeMemory(interfaces.cast()) };
    // SAFETY: closes the handle opened above.
    unsafe { WlanCloseHandle(handle, std::ptr::null()) };
    out.sort_by(|a, b| b.signal.cmp(&a.signal).then_with(|| a.name.cmp(&b.name)));
    out
}

/// Linux has no WLAN backend, so no network is listed.
#[cfg(not(windows))]
#[must_use]
pub fn networks() -> Vec<Network> {
    Vec::new()
}

/// Joins `ssid` with `password` using a temporary profile (`auth` decides the security element). The temporary
/// XML buffers are overwritten after the call.
///
/// # Errors
/// Returns `"controls.error.wifiEnterprise"` for unsupported authentication, or a message when Windows refuses the
/// join.
#[cfg(windows)]
pub fn connect_new(ssid: &str, password: &str, auth: Auth) -> Result<(), String> {
    use windows_sys::Win32::NetworkManagement::WiFi::{
        WlanCloseHandle, WlanConnect, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle,
    };

    if ssid.is_empty() || ssid.len() > 32 {
        return Err("unusable network name".to_owned());
    }
    if matches!(auth, Auth::Wpa2Psk | Auth::Wpa3Sae) && !(8..=63).contains(&password.len()) {
        return Err("the password must be 8 to 63 characters".to_owned());
    }
    let xml = profile_xml(auth, ssid, password)?;
    let mut xml_bytes = xml.into_bytes();
    let mut xml_wide: Vec<u16> = std::str::from_utf8(&xml_bytes)
        .unwrap_or_default()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut handle = std::ptr::null_mut();
    let mut negotiated = 0u32;
    // SAFETY: the call writes the handle and the negotiated version into valid locals.
    if unsafe { WlanOpenHandle(2, std::ptr::null(), &raw mut negotiated, &raw mut handle) } != 0 {
        super::wipe_u16(&mut xml_wide);
        return Err("WLAN is unavailable".to_owned());
    }
    let mut interfaces: *mut windows_sys::Win32::NetworkManagement::WiFi::WLAN_INTERFACE_INFO_LIST =
        std::ptr::null_mut();
    // SAFETY: `handle` is open and `interfaces` receives the list.
    if unsafe { WlanEnumInterfaces(handle, std::ptr::null(), &raw mut interfaces) } != 0
        || interfaces.is_null()
    {
        // SAFETY: closes the handle.
        unsafe { WlanCloseHandle(handle, std::ptr::null()) };
        super::wipe_u16(&mut xml_wide);
        super::wipe_u8(&mut xml_bytes);
        return Err("no WLAN interface".to_owned());
    }
    // SAFETY: the list pointer is non-null and `InterfaceInfo` has `dwNumberOfItems` entries.
    let has_interface = unsafe { (*interfaces).dwNumberOfItems > 0 };
    let guid = if has_interface {
        // SAFETY: the count is at least one, so entry 0 is inside the list.
        unsafe { (*interfaces).InterfaceInfo[0].InterfaceGuid }
    } else {
        // SAFETY: the interface list is no longer used.
        unsafe { WlanFreeMemory(interfaces.cast()) };
        // SAFETY: closes the handle opened above.
        unsafe { WlanCloseHandle(handle, std::ptr::null()) };
        super::wipe_u16(&mut xml_wide);
        super::wipe_u8(&mut xml_bytes);
        return Err("no WLAN interface".to_owned());
    };
    // SAFETY: the interface list is no longer used.
    unsafe { WlanFreeMemory(interfaces.cast()) };
    let params = windows_sys::Win32::NetworkManagement::WiFi::WLAN_CONNECTION_PARAMETERS {
        wlanConnectionMode:
            windows_sys::Win32::NetworkManagement::WiFi::wlan_connection_mode_temporary_profile,
        strProfile: xml_wide.as_ptr(),
        pDot11Ssid: std::ptr::null_mut(),
        pDesiredBssidList: std::ptr::null_mut(),
        dot11BssType: 1,
        dwFlags: 0,
    };
    // SAFETY: `guid` belongs to the open interface and `params` points at the profile XML for this call.
    let result = unsafe { WlanConnect(handle, &raw const guid, &raw const params, std::ptr::null()) };
    // SAFETY: closes the handle opened above.
    unsafe { WlanCloseHandle(handle, std::ptr::null()) };
    super::wipe_u16(&mut xml_wide);
    super::wipe_u8(&mut xml_bytes);
    if result == 0 {
        Ok(())
    } else {
        Err(format!("WlanConnect failed: {result}"))
    }
}

/// Linux has no WLAN backend.
///
/// # Errors
/// Always fails on this platform.
#[cfg(not(windows))]
pub fn connect_new(_ssid: &str, _password: &str, _auth: Auth) -> Result<(), String> {
    Err("unsupported on this platform".to_owned())
}

#[cfg(test)]
mod tests {
    use super::{Auth, auth_of, profile_xml};

    #[test]
    fn profile_xml_picks_the_security_element() {
        let wpa2 = profile_xml(Auth::Wpa2Psk, "Casa", "secret123").unwrap();
        assert!(wpa2.contains("<authentication>WPA2PSK</authentication>"));
        assert!(wpa2.contains("<encryption>AES</encryption>"));
        assert!(wpa2.contains("<keyMaterial>secret123</keyMaterial>"));
        let wpa3 = profile_xml(Auth::Wpa3Sae, "Casa", "secret123").unwrap();
        assert!(wpa3.contains("<authentication>WPA3SAE</authentication>"));
        let open = profile_xml(Auth::Open, "Cafe", "").unwrap();
        assert!(open.contains("<authentication>open</authentication>"));
        assert!(open.contains("<encryption>none</encryption>"));
        assert!(!open.contains("<sharedKey>"));
        assert_eq!(
            profile_xml(Auth::Unsupported, "Work", "x"),
            Err("controls.error.wifiEnterprise")
        );
    }

    #[test]
    fn profile_xml_escapes_ssid_and_password() {
        let xml = profile_xml(Auth::Wpa2Psk, "A&B<C>", "p\"a'ss&<>").unwrap();
        assert!(xml.contains("<name>A&amp;B&lt;C&gt;</name>"));
        assert!(xml.contains("<keyMaterial>p&quot;a&apos;ss&amp;&lt;&gt;</keyMaterial>"));
    }

    #[test]
    fn auth_maps_known_algorithms() {
        assert_eq!(auth_of(false, 1), Auth::Open);
        assert_eq!(auth_of(true, 7), Auth::Wpa2Psk);
        assert_eq!(auth_of(true, 9), Auth::Wpa3Sae);
        assert_eq!(auth_of(true, 6), Auth::Unsupported);
    }
}
