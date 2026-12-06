//! The obs-websocket v5 messages the notch uses: authentication, the identify handshake, output-state events and the
//! record and stream status requests. The socket is the app's business.
//!
//! Protocol reference: obs-websocket `docs/generated/protocol.md`, "Creating an authentication string" and the
//! Identify, Event and Request message types.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Event subscription bit for the `Outputs` category, where record and stream state changes live (`1 << 6`).
pub const OUTPUTS_SUBSCRIPTION: u32 = 1 << 6;
/// The request that reports the recording state and its duration.
pub const GET_RECORD_STATUS: &str = "GetRecordStatus";
/// The request that reports the streaming state and its duration.
pub const GET_STREAM_STATUS: &str = "GetStreamStatus";
/// The RPC version this client speaks.
const RPC_VERSION: u32 = 1;

/// The authentication string for `password`, the server's `salt` and its `challenge`: the base64 SHA-256 of the
/// base64 SHA-256 of `password + salt`, concatenated with the challenge, hashed and encoded again.
#[must_use]
pub fn auth_string(password: &str, salt: &str, challenge: &str) -> String {
    let secret = STANDARD.encode(Sha256::digest(format!("{password}{salt}").as_bytes()));
    STANDARD.encode(Sha256::digest(format!("{secret}{challenge}").as_bytes()))
}

/// Which output an event or status concerns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// The recorder.
    Record,
    /// The stream.
    Stream,
}

/// A message from the server, reduced to what the notch uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    /// First message. `auth` holds `(salt, challenge)` when the server requires a password.
    Hello {
        /// The authentication challenge, when one is required.
        auth: Option<(String, String)>,
    },
    /// The server accepted the identify request.
    Identified,
    /// An output started or stopped.
    OutputChanged {
        /// Which output changed.
        output: Output,
        /// Whether it is running now.
        active: bool,
    },
    /// The answer to a status request.
    Status {
        /// Which output was asked about.
        output: Output,
        /// Whether the request succeeded.
        ok: bool,
        /// Whether the output is running, when the request succeeded.
        active: bool,
        /// How long the output has been running, in milliseconds, when it reports one.
        duration_ms: Option<u64>,
    },
    /// Anything else, or a message that is not valid JSON of the expected shape.
    Other,
}

/// The identify message, with the authentication string when a password is needed.
#[must_use]
pub fn identify(auth: Option<&str>) -> String {
    let mut data = json!({
        "rpcVersion": RPC_VERSION,
        "eventSubscriptions": OUTPUTS_SUBSCRIPTION,
    });
    if let (Some(auth), Some(map)) = (auth, data.as_object_mut()) {
        map.insert("authentication".to_owned(), Value::String(auth.to_owned()));
    }
    json!({ "op": 1, "d": data }).to_string()
}

/// A request message. `request_id` is echoed back in the answer.
#[must_use]
pub fn request(request_type: &str, request_id: &str) -> String {
    json!({
        "op": 6,
        "d": { "requestType": request_type, "requestId": request_id }
    })
    .to_string()
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

/// Reads one server message.
#[must_use]
pub fn parse(message: &str) -> Incoming {
    let Ok(value) = serde_json::from_str::<Value>(message) else {
        return Incoming::Other;
    };
    let Some(op) = value.get("op").and_then(Value::as_u64) else {
        return Incoming::Other;
    };
    let data = value.get("d").unwrap_or(&Value::Null);
    match op {
        0 => Incoming::Hello {
            auth: parse_auth(data),
        },
        2 => Incoming::Identified,
        5 => parse_event(data),
        7 => parse_status(data),
        _ => Incoming::Other,
    }
}

fn parse_auth(data: &Value) -> Option<(String, String)> {
    let auth = data.get("authentication")?;
    Some((
        text(auth, "salt")?.to_owned(),
        text(auth, "challenge")?.to_owned(),
    ))
}

fn parse_event(data: &Value) -> Incoming {
    let output = match text(data, "eventType") {
        Some("RecordStateChanged") => Output::Record,
        Some("StreamStateChanged") => Output::Stream,
        _ => return Incoming::Other,
    };
    match data
        .get("eventData")
        .and_then(|d| d.get("outputActive"))
        .and_then(Value::as_bool)
    {
        Some(active) => Incoming::OutputChanged { output, active },
        None => Incoming::Other,
    }
}

fn parse_status(data: &Value) -> Incoming {
    let output = match text(data, "requestType") {
        Some(GET_RECORD_STATUS) => Output::Record,
        Some(GET_STREAM_STATUS) => Output::Stream,
        _ => return Incoming::Other,
    };
    let ok = data
        .get("requestStatus")
        .and_then(|s| s.get("result"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let response = data.get("responseData");
    let active = response
        .and_then(|r| r.get("outputActive"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let duration_ms = response
        .and_then(|r| r.get("outputDuration"))
        .and_then(Value::as_u64);
    Incoming::Status {
        output,
        ok,
        active: ok && active,
        duration_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The inputs are the protocol document's worked example. The expected string was computed with an independent
    /// SHA-256 and base64 implementation (Python's `hashlib`) from the documented steps; the document gives the inputs
    /// and steps but not the result.
    const PASSWORD: &str = "supersecretpassword";
    const SALT: &str = "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=";
    const CHALLENGE: &str = "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=";

    #[test]
    fn auth_string_follows_the_documented_steps() {
        assert_eq!(
            auth_string(PASSWORD, SALT, CHALLENGE),
            "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4="
        );
    }

    #[test]
    fn a_wrong_password_gives_a_different_string() {
        assert_ne!(
            auth_string("nope", SALT, CHALLENGE),
            auth_string(PASSWORD, SALT, CHALLENGE)
        );
    }

    #[test]
    fn hello_with_and_without_authentication() {
        let with = format!(
            r#"{{"op":0,"d":{{"obsWebSocketVersion":"5.5.2","rpcVersion":1,
            "authentication":{{"challenge":"{CHALLENGE}","salt":"{SALT}"}}}}}}"#
        );
        assert_eq!(
            parse(&with),
            Incoming::Hello {
                auth: Some((SALT.to_owned(), CHALLENGE.to_owned()))
            }
        );
        assert_eq!(
            parse(r#"{"op":0,"d":{"rpcVersion":1}}"#),
            Incoming::Hello { auth: None }
        );
    }

    #[test]
    fn identify_carries_the_auth_string_and_the_outputs_subscription() {
        let with: Value = serde_json::from_str(&identify(Some("abc"))).unwrap();
        assert_eq!(with["op"], 1);
        assert_eq!(with["d"]["authentication"], "abc");
        assert_eq!(with["d"]["eventSubscriptions"], 64);
        assert_eq!(with["d"]["rpcVersion"], 1);
        let without: Value = serde_json::from_str(&identify(None)).unwrap();
        assert!(without["d"].get("authentication").is_none());
    }

    #[test]
    fn request_names_the_type_and_the_id() {
        let msg: Value = serde_json::from_str(&request(GET_RECORD_STATUS, "r1")).unwrap();
        assert_eq!(msg["op"], 6);
        assert_eq!(msg["d"]["requestType"], "GetRecordStatus");
        assert_eq!(msg["d"]["requestId"], "r1");
    }

    #[test]
    fn output_events_are_read() {
        let rec = r#"{"op":5,"d":{"eventType":"RecordStateChanged","eventIntent":64,
            "eventData":{"outputActive":true,"outputState":"OBS_WEBSOCKET_OUTPUT_STARTED"}}}"#;
        assert_eq!(
            parse(rec),
            Incoming::OutputChanged {
                output: Output::Record,
                active: true
            }
        );
        let stream = r#"{"op":5,"d":{"eventType":"StreamStateChanged","eventIntent":64,
            "eventData":{"outputActive":false}}}"#;
        assert_eq!(
            parse(stream),
            Incoming::OutputChanged {
                output: Output::Stream,
                active: false
            }
        );
        let other = r#"{"op":5,"d":{"eventType":"CurrentProgramSceneChanged","eventData":{}}}"#;
        assert_eq!(parse(other), Incoming::Other);
    }

    #[test]
    fn status_answers_carry_the_duration_only_when_successful() {
        let ok = r#"{"op":7,"d":{"requestType":"GetRecordStatus","requestId":"r1",
            "requestStatus":{"result":true,"code":100},
            "responseData":{"outputActive":true,"outputDuration":61000}}}"#;
        assert_eq!(
            parse(ok),
            Incoming::Status {
                output: Output::Record,
                ok: true,
                active: true,
                duration_ms: Some(61_000)
            }
        );
        let failed = r#"{"op":7,"d":{"requestType":"GetStreamStatus","requestId":"s1",
            "requestStatus":{"result":false,"code":500}}}"#;
        assert_eq!(
            parse(failed),
            Incoming::Status {
                output: Output::Stream,
                ok: false,
                active: false,
                duration_ms: None
            }
        );
    }

    #[test]
    fn identified_and_garbage() {
        assert_eq!(
            parse(r#"{"op":2,"d":{"negotiatedRpcVersion":1}}"#),
            Incoming::Identified
        );
        assert_eq!(parse("not json"), Incoming::Other);
        assert_eq!(parse(r#"{"d":{}}"#), Incoming::Other);
    }
}
