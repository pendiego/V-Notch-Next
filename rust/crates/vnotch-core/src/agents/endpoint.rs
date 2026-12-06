//! The discovery file the running app writes so hook helpers can reach it: the loopback port and the per-run token.

use std::fmt::Write;

use serde::{Deserialize, Serialize};

/// File name of the discovery file, in the app data directory.
pub const ENDPOINT_FILE: &str = "agents-endpoint.json";
/// Bytes of randomness behind the token.
pub const TOKEN_BYTES: usize = 32;

/// Where the running app listens and the token every request must carry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    /// Loopback port of the running app.
    pub port: u16,
    /// Hex token of this run.
    pub token: String,
    /// Process id of the app that wrote the file.
    pub pid: u32,
}

/// Lower-case hex of `bytes`, the token format.
#[must_use]
pub fn token_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Parses and checks the discovery file.
///
/// # Errors
/// Returns why the file is not usable: bad JSON, port 0, or a token that is not a hex string of the expected length.
pub fn parse(text: &str) -> Result<Endpoint, String> {
    let endpoint: Endpoint =
        serde_json::from_str(text).map_err(|e| format!("endpoint file: {e}"))?;
    let expected_len = TOKEN_BYTES * 2;
    if endpoint.port == 0 {
        return Err("endpoint file: port is 0".to_owned());
    }
    if endpoint.token.len() != expected_len
        || !endpoint.token.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("endpoint file: token is malformed".to_owned());
    }
    Ok(endpoint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_hex_is_lowercase_and_padded() {
        assert_eq!(token_hex(&[0x00, 0xAB, 0x0f]), "00ab0f");
    }

    #[test]
    fn parse_accepts_a_well_formed_file() {
        let token = token_hex(&[7u8; TOKEN_BYTES]);
        let text = format!(r#"{{"port":5123,"token":"{token}","pid":42}}"#);
        let ep = parse(&text).expect("valid");
        assert_eq!(ep.port, 5123);
        assert_eq!(ep.pid, 42);
    }

    #[test]
    fn parse_rejects_bad_port_token_and_json() {
        let token = token_hex(&[7u8; TOKEN_BYTES]);
        assert!(parse(&format!(r#"{{"port":0,"token":"{token}","pid":1}}"#)).is_err());
        assert!(parse(r#"{"port":5,"token":"short","pid":1}"#).is_err());
        let not_hex = "z".repeat(TOKEN_BYTES * 2);
        assert!(parse(&format!(r#"{{"port":5,"token":"{not_hex}","pid":1}}"#)).is_err());
        assert!(parse("{").is_err());
    }
}
