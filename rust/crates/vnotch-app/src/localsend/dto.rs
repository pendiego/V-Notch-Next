//! The JSON shapes of the LocalSend v2 protocol this app speaks.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

/// Device info as LocalSend sends and expects it (announce, register, prepare-upload `info`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceInfo {
    pub alias: String,
    pub version: String,
    pub device_model: Option<String>,
    pub device_type: Option<String>,
    pub fingerprint: String,
    pub port: u16,
    pub protocol: String,
    pub download: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announce: Option<bool>,
}

/// One file of a `prepare-upload` request.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDto {
    pub id: String,
    pub file_name: String,
    pub size: u64,
    pub file_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// The body of `prepare-upload`.
#[derive(Debug, Serialize)]
pub struct PrepareUpload {
    pub info: DeviceInfo,
    pub files: BTreeMap<String, FileDto>,
}

/// The answer to an accepted `prepare-upload`: the session and one upload token per accepted file id.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareResponse {
    pub session_id: String,
    pub files: HashMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_info_uses_camel_case_and_skips_an_absent_announce() {
        let info = DeviceInfo {
            alias: "PC".to_owned(),
            device_model: Some("Windows".to_owned()),
            device_type: Some("desktop".to_owned()),
            fingerprint: "f".to_owned(),
            ..DeviceInfo::default()
        };
        let value = serde_json::to_value(&info).expect("serialize");
        assert_eq!(value["deviceModel"], "Windows");
        assert_eq!(value["deviceType"], "desktop");
        assert_eq!(value["fingerprint"], "f");
        assert!(value.get("announce").is_none());
    }

    #[test]
    fn prepare_response_reads_session_and_tokens() {
        let r: PrepareResponse =
            serde_json::from_str(r#"{"sessionId":"s","files":{"0":"t"}}"#).expect("parse");
        assert_eq!(r.session_id, "s");
        assert_eq!(r.files.get("0").map(String::as_str), Some("t"));
    }
}
