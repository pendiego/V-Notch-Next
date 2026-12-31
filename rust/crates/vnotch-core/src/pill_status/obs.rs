//! The obs-websocket v5 messages the notch uses: authentication, the identify handshake, output-state events, scene
//! events, status answers and the commands it sends. Also reads and edits the OBS WebSocket server's own config file.
//!
//! Protocol reference: obs-websocket `docs/generated/protocol.md`, "Creating an authentication string" and the
//! Identify, Event and Request message types.

use std::fs;
use std::path::Path;
use std::time::Instant;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::settings::model::DEFAULT_OBS_PORT;

const CONFIG_SUBSCRIPTION: u32 = 1 << 1;
const SCENES_SUBSCRIPTION: u32 = 1 << 2;
/// Event subscription bits: Config, Scenes and Outputs.
pub const SUBSCRIPTIONS: u32 =
    CONFIG_SUBSCRIPTION | SCENES_SUBSCRIPTION | OUTPUTS_SUBSCRIPTION;
/// Event subscription bit for the `Outputs` category, where record and stream state changes live.
pub const OUTPUTS_SUBSCRIPTION: u32 = 1 << 6;
/// The request that reports the recording state and its duration.
pub const GET_RECORD_STATUS: &str = "GetRecordStatus";
/// The request that reports the streaming state and its duration.
pub const GET_STREAM_STATUS: &str = "GetStreamStatus";
/// The request that reports the scene list and the current program scene.
pub const GET_SCENE_LIST: &str = "GetSceneList";
/// The RPC version this client speaks.
const RPC_VERSION: u32 = 1;
/// The port OBS listens on when its config does not say otherwise.
const DEFAULT_PORT: u16 = DEFAULT_OBS_PORT as u16;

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

/// What an output is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputState {
    /// Not running.
    Stopped,
    /// Running.
    Running,
    /// Running but paused.
    Paused,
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
    /// An output changed state.
    OutputChanged {
        /// Which output changed.
        output: Output,
        /// Its state now.
        state: OutputState,
    },
    /// A successful answer to a status request.
    Status {
        /// Which output was asked about.
        output: Output,
        /// Its state now.
        state: OutputState,
        /// How long the output has been running, in milliseconds, when it reports one.
        duration_ms: Option<u64>,
    },
    /// The scene list and the current program scene.
    Scenes {
        /// Scene names, top of the UI list first.
        names: Vec<String>,
        /// The current program scene; empty when OBS reports none.
        current: String,
    },
    /// The current program scene changed.
    SceneChanged(String),
    /// The scene list or its order changed; ask for it again.
    ScenesStale,
    /// The OBS WebSocket server is not ready yet (`requestStatus.code == 207`).
    NotReady,
    /// Anything else, or a message that is not valid JSON of the expected shape.
    Other,
}

/// A command the user asked for; explicit requests only, never `Toggle*`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Start recording.
    StartRecord,
    /// Stop recording.
    StopRecord,
    /// Pause recording.
    PauseRecord,
    /// Resume recording.
    ResumeRecord,
    /// Start streaming.
    StartStream,
    /// Stop streaming.
    StopStream,
    /// Switch the program scene to this name.
    SetScene(String),
}

impl Command {
    /// The request message to send.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::StartRecord => request("StartRecord", "command", None),
            Self::StopRecord => request("StopRecord", "command", None),
            Self::PauseRecord => request("PauseRecord", "command", None),
            Self::ResumeRecord => request("ResumeRecord", "command", None),
            Self::StartStream => request("StartStream", "command", None),
            Self::StopStream => request("StopStream", "command", None),
            Self::SetScene(name) => request(
                "SetCurrentProgramScene",
                "command",
                Some(json!({ "sceneName": name })),
            ),
        }
    }
}

/// How long a recording has been running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Recording {
    /// Not recording.
    #[default]
    Off,
    /// Recording from `base_secs` at `since`.
    Running {
        /// Seconds already elapsed when the timer started.
        base_secs: u64,
        /// When that timer started.
        since: Instant,
    },
    /// Recording paused after `secs` seconds.
    Paused {
        /// Frozen elapsed seconds.
        secs: u64,
    },
}

impl Recording {
    /// Advances the timer to `state` observed at `now`.
    #[must_use]
    pub fn after(self, state: OutputState, now: Instant) -> Self {
        match (self, state) {
            (Self::Off, OutputState::Running) => Self::Running {
                base_secs: 0,
                since: now,
            },
            (Self::Off, OutputState::Paused) => Self::Paused { secs: 0 },
            (Self::Off, OutputState::Stopped) => Self::Off,
            (Self::Running { base_secs, since }, OutputState::Running) => {
                Self::Running { base_secs, since }
            }
            (Self::Running { base_secs, since }, OutputState::Paused) => Self::Paused {
                secs: base_secs + now.saturating_duration_since(since).as_secs(),
            },
            (Self::Running { .. }, OutputState::Stopped) => Self::Off,
            (Self::Paused { secs }, OutputState::Running) => Self::Running {
                base_secs: secs,
                since: now,
            },
            (Self::Paused { .. }, OutputState::Paused) => self,
            (Self::Paused { .. }, OutputState::Stopped) => Self::Off,
        }
    }

    /// Starts the timer from a status answer observed at `now`.
    #[must_use]
    pub fn from_status(state: OutputState, duration_ms: Option<u64>, now: Instant) -> Self {
        let secs = duration_ms.unwrap_or(0) / 1000;
        match state {
            OutputState::Stopped => Self::Off,
            OutputState::Running => Self::Running {
                base_secs: secs,
                since: now,
            },
            OutputState::Paused => Self::Paused { secs },
        }
    }

    /// Seconds elapsed at `now`, or `None` when not recording.
    #[must_use]
    pub fn elapsed_secs(self, now: Instant) -> Option<u64> {
        match self {
            Self::Off => None,
            Self::Running { base_secs, since } => {
                Some(base_secs + now.saturating_duration_since(since).as_secs())
            }
            Self::Paused { secs } => Some(secs),
        }
    }
}

/// The OBS WebSocket server settings read from OBS's own `config.json`.
#[derive(Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// Whether the WebSocket server is enabled.
    pub enabled: bool,
    /// Port the server listens on.
    pub port: u16,
    /// The server password; empty when none is set.
    pub password: String,
}

/// Reads `path` as OBS's obs-websocket `config.json`. `None` when the file is absent or not a JSON object.
#[must_use]
pub fn server_config(path: &Path) -> Option<ServerConfig> {
    let text = fs::read_to_string(path).ok()?;
    let root: Value = serde_json::from_str(&text).ok()?;
    let obj = root.as_object()?;
    let enabled = obj
        .get("server_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let port = obj
        .get("server_port")
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
        .unwrap_or(DEFAULT_PORT);
    let password = obj
        .get("server_password")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Some(ServerConfig {
        enabled,
        port,
        password,
    })
}

/// Turns on the OBS WebSocket server in `path`, requiring authentication and setting `fresh_password` when the file
/// has none. Other keys stay as they are.
///
/// # Errors
/// Returns why the file was left alone: it is not valid JSON, has the wrong shape, or the I/O failed.
pub fn enable_server(path: &Path, fresh_password: &str) -> Result<(), String> {
    let (mut root, _existed) = crate::agents::install::read_root(path)?;
    let obj = root
        .as_object_mut()
        .ok_or_else(|| format!("{} is not a JSON object, left unchanged", path.display()))?;
    obj.insert("server_enabled".to_owned(), Value::Bool(true));
    obj.insert("auth_required".to_owned(), Value::Bool(true));
    let has_password = obj
        .get("server_password")
        .and_then(Value::as_str)
        .is_some_and(|password| !password.is_empty());
    if !has_password {
        obj.insert(
            "server_password".to_owned(),
            Value::String(fresh_password.to_owned()),
        );
    }
    crate::agents::install::write_atomic(path, &root)
}

/// Chooses the port and password separately: a typed value wins, then the one in `own`, then OBS's default port and
/// no password. A typed port of 0 or an empty typed password counts as not typed.
#[must_use]
pub fn endpoint(typed: (u16, &str), own: Option<&ServerConfig>) -> (u16, String) {
    let (typed_port, typed_password) = typed;
    let port = match typed_port {
        0 => own.map_or(DEFAULT_PORT, |config| config.port),
        port => port,
    };
    let password = match own {
        Some(config) if typed_password.is_empty() => config.password.clone(),
        _ => typed_password.to_owned(),
    };
    (port, password)
}

/// The identify message, with the authentication string when a password is needed.
#[must_use]
pub fn identify(auth: Option<&str>) -> String {
    let mut data = json!({
        "rpcVersion": RPC_VERSION,
        "eventSubscriptions": SUBSCRIPTIONS,
    });
    if let (Some(auth), Some(map)) = (auth, data.as_object_mut()) {
        map.insert("authentication".to_owned(), Value::String(auth.to_owned()));
    }
    json!({ "op": 1, "d": data }).to_string()
}

/// A request message. `request_id` is echoed back in the answer.
#[must_use]
pub fn request(request_type: &str, request_id: &str, data: Option<Value>) -> String {
    let mut body = json!({
        "requestType": request_type,
        "requestId": request_id,
    });
    if let Some(data) = data
        && let Some(map) = body.as_object_mut()
    {
        map.insert("requestData".to_owned(), data);
    }
    json!({ "op": 6, "d": body }).to_string()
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
    let Some(event_type) = text(data, "eventType") else {
        return Incoming::Other;
    };
    let event_data = data.get("eventData").unwrap_or(&Value::Null);
    match event_type {
        "RecordStateChanged" | "StreamStateChanged" => {
            let output = if event_type == "RecordStateChanged" {
                Output::Record
            } else {
                Output::Stream
            };
            let Some(state) = event_state(event_data) else {
                return Incoming::Other;
            };
            Incoming::OutputChanged { output, state }
        }
        "CurrentProgramSceneChanged" => match text(event_data, "sceneName") {
            Some(name) => Incoming::SceneChanged(name.to_owned()),
            None => Incoming::Other,
        },
        "SceneListChanged" | "SceneNameChanged" | "CurrentSceneCollectionChanged" => {
            Incoming::ScenesStale
        }
        _ => Incoming::Other,
    }
}

fn event_state(event_data: &Value) -> Option<OutputState> {
    let state = text(event_data, "outputState")?;
    if state.ends_with("_STARTED")
        || state.ends_with("_RESUMED")
        || state.ends_with("_RECONNECTED")
    {
        Some(OutputState::Running)
    } else if state.ends_with("_PAUSED") {
        Some(OutputState::Paused)
    } else if state.ends_with("_STOPPED") {
        Some(OutputState::Stopped)
    } else {
        None
    }
}

fn status_result(data: &Value) -> (bool, Option<u64>) {
    let status = data.get("requestStatus");
    let ok = status
        .and_then(|s| s.get("result"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let code = status
        .and_then(|s| s.get("code"))
        .and_then(Value::as_u64);
    (ok, code)
}

fn parse_status(data: &Value) -> Incoming {
    let Some(request_type) = text(data, "requestType") else {
        return Incoming::Other;
    };
    if request_type == GET_SCENE_LIST {
        return parse_scene_list(data);
    }
    let output = match request_type {
        GET_RECORD_STATUS => Output::Record,
        GET_STREAM_STATUS => Output::Stream,
        _ => return Incoming::Other,
    };
    let (ok, code) = status_result(data);
    if code == Some(207) {
        return Incoming::NotReady;
    }
    if !ok {
        return Incoming::Other;
    }
    let response = data.get("responseData");
    let active = response
        .and_then(|r| r.get("outputActive"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let paused = response
        .and_then(|r| r.get("outputPaused"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let state = if !active {
        OutputState::Stopped
    } else if paused {
        OutputState::Paused
    } else {
        OutputState::Running
    };
    let duration_ms = response
        .and_then(|r| r.get("outputDuration"))
        .and_then(Value::as_u64);
    Incoming::Status {
        output,
        state,
        duration_ms,
    }
}

fn parse_scene_list(data: &Value) -> Incoming {
    let (ok, code) = status_result(data);
    if code == Some(207) {
        return Incoming::NotReady;
    }
    if !ok {
        return Incoming::Other;
    }
    let response = data.get("responseData").unwrap_or(&Value::Null);
    let mut scenes: Vec<(i64, String)> = response
        .get("scenes")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|scene| {
                    let name = text(scene, "sceneName")?.to_owned();
                    let index = scene.get("sceneIndex").and_then(Value::as_i64).unwrap_or(0);
                    Some((index, name))
                })
                .collect()
        })
        .unwrap_or_default();
    scenes.sort_by(|a, b| b.0.cmp(&a.0));
    let names = scenes.into_iter().map(|(_, name)| name).collect();
    let current = text(response, "currentProgramSceneName")
        .unwrap_or_default()
        .to_owned();
    Incoming::Scenes { names, current }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use super::*;

    /// The inputs are the protocol document's worked example. The expected string was computed with an independent
    /// SHA-256 and base64 implementation (Python's `hashlib`) from the documented steps; the document gives the inputs
    /// and steps but not the result.
    const PASSWORD: &str = "supersecretpassword";
    const SALT: &str = "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=";
    const CHALLENGE: &str = "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=";

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vnotch-obs-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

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
    fn identify_carries_the_auth_string_and_the_subscriptions() {
        let with: Value = serde_json::from_str(&identify(Some("abc"))).unwrap();
        assert_eq!(with["op"], 1);
        assert_eq!(with["d"]["authentication"], "abc");
        assert_eq!(with["d"]["eventSubscriptions"], 70);
        assert_eq!(with["d"]["rpcVersion"], 1);
        let without: Value = serde_json::from_str(&identify(None)).unwrap();
        assert!(without["d"].get("authentication").is_none());
    }

    #[test]
    fn request_names_the_type_and_the_id() {
        let msg: Value = serde_json::from_str(&request(GET_RECORD_STATUS, "r1", None)).unwrap();
        assert_eq!(msg["op"], 6);
        assert_eq!(msg["d"]["requestType"], "GetRecordStatus");
        assert_eq!(msg["d"]["requestId"], "r1");
        assert!(msg["d"].get("requestData").is_none());
        let with_data: Value =
            serde_json::from_str(&request("SetCurrentProgramScene", "c1", Some(json!({"sceneName":"X"}))))
                .unwrap();
        assert_eq!(with_data["d"]["requestData"]["sceneName"], "X");
    }

    #[test]
    fn command_messages_are_explicit_requests() {
        let start: Value = serde_json::from_str(&Command::StartRecord.message()).unwrap();
        assert_eq!(start["d"]["requestType"], "StartRecord");
        assert_eq!(start["d"]["requestId"], "command");
        let scene: Value = serde_json::from_str(&Command::SetScene("Chat".into()).message()).unwrap();
        assert_eq!(scene["d"]["requestType"], "SetCurrentProgramScene");
        assert_eq!(scene["d"]["requestData"]["sceneName"], "Chat");
        let stop: Value = serde_json::from_str(&Command::StopStream.message()).unwrap();
        assert_eq!(stop["d"]["requestType"], "StopStream");
    }

    #[test]
    fn output_events_are_read() {
        let rec = r#"{"op":5,"d":{"eventType":"RecordStateChanged","eventIntent":64,
            "eventData":{"outputActive":true,"outputState":"OBS_WEBSOCKET_OUTPUT_STARTED"}}}"#;
        assert_eq!(
            parse(rec),
            Incoming::OutputChanged {
                output: Output::Record,
                state: OutputState::Running
            }
        );
        let stream = r#"{"op":5,"d":{"eventType":"StreamStateChanged","eventIntent":64,
            "eventData":{"outputActive":false,"outputState":"OBS_WEBSOCKET_OUTPUT_STOPPED"}}}"#;
        assert_eq!(
            parse(stream),
            Incoming::OutputChanged {
                output: Output::Stream,
                state: OutputState::Stopped
            }
        );
        let paused = r#"{"op":5,"d":{"eventType":"RecordStateChanged","eventIntent":64,
            "eventData":{"outputActive":false,"outputState":"OBS_WEBSOCKET_OUTPUT_PAUSED"}}}"#;
        assert_eq!(
            parse(paused),
            Incoming::OutputChanged {
                output: Output::Record,
                state: OutputState::Paused
            }
        );
        let stopping = r#"{"op":5,"d":{"eventType":"RecordStateChanged","eventIntent":64,
            "eventData":{"outputActive":true,"outputState":"OBS_WEBSOCKET_OUTPUT_STOPPING"}}}"#;
        assert_eq!(parse(stopping), Incoming::Other);
        let other = r#"{"op":5,"d":{"eventType":"SomeOtherEvent","eventData":{}}}"#;
        assert_eq!(parse(other), Incoming::Other);
    }

    #[test]
    fn scene_events_are_read() {
        let changed = r#"{"op":5,"d":{"eventType":"CurrentProgramSceneChanged",
            "eventData":{"sceneName":"Chat"}}}"#;
        assert_eq!(parse(changed), Incoming::SceneChanged("Chat".to_owned()));
        for event_type in [
            "SceneListChanged",
            "SceneNameChanged",
            "CurrentSceneCollectionChanged",
        ] {
            let message = format!(r#"{{"op":5,"d":{{"eventType":"{event_type}","eventData":{{}}}}}}"#);
            assert_eq!(parse(&message), Incoming::ScenesStale);
        }
    }

    #[test]
    fn status_answers_carry_the_duration_only_when_successful() {
        let ok = r#"{"op":7,"d":{"requestType":"GetRecordStatus","requestId":"r1",
            "requestStatus":{"result":true,"code":100},
            "responseData":{"outputActive":true,"outputPaused":false,"outputDuration":61000}}}"#;
        assert_eq!(
            parse(ok),
            Incoming::Status {
                output: Output::Record,
                state: OutputState::Running,
                duration_ms: Some(61_000)
            }
        );
        let paused = r#"{"op":7,"d":{"requestType":"GetRecordStatus","requestId":"r1",
            "requestStatus":{"result":true,"code":100},
            "responseData":{"outputActive":true,"outputPaused":true,"outputDuration":5000}}}"#;
        assert_eq!(
            parse(paused),
            Incoming::Status {
                output: Output::Record,
                state: OutputState::Paused,
                duration_ms: Some(5_000)
            }
        );
        let failed = r#"{"op":7,"d":{"requestType":"GetStreamStatus","requestId":"s1",
            "requestStatus":{"result":false,"code":500}}}"#;
        assert_eq!(parse(failed), Incoming::Other);
        let not_ready = r#"{"op":7,"d":{"requestType":"GetRecordStatus","requestId":"r1",
            "requestStatus":{"result":false,"code":207}}}"#;
        assert_eq!(parse(not_ready), Incoming::NotReady);
    }

    #[test]
    fn scene_list_is_ordered_by_descending_index() {
        let answer = r#"{"op":7,"d":{"requestType":"GetSceneList","requestId":"scenes",
            "requestStatus":{"result":true,"code":100},
            "responseData":{
                "currentProgramSceneName":"B",
                "scenes":[
                    {"sceneIndex":0,"sceneName":"A"},
                    {"sceneIndex":2,"sceneName":"C"},
                    {"sceneIndex":1,"sceneName":"B"}
                ]}}}"#;
        assert_eq!(
            parse(answer),
            Incoming::Scenes {
                names: vec!["C".to_owned(), "B".to_owned(), "A".to_owned()],
                current: "B".to_owned()
            }
        );
        let not_ready = r#"{"op":7,"d":{"requestType":"GetSceneList","requestId":"scenes",
            "requestStatus":{"result":false,"code":207}}}"#;
        assert_eq!(parse(not_ready), Incoming::NotReady);
        let no_current = r#"{"op":7,"d":{"requestType":"GetSceneList","requestId":"scenes",
            "requestStatus":{"result":true,"code":100},
            "responseData":{"currentProgramSceneName":null,"scenes":[]}}}"#;
        assert_eq!(
            parse(no_current),
            Incoming::Scenes {
                names: Vec::new(),
                current: String::new()
            }
        );
    }

    #[test]
    fn recording_timeline_pauses_and_resumes() {
        let start = Instant::now();
        let rec = Recording::from_status(OutputState::Running, Some(42_000), start);
        assert_eq!(rec.elapsed_secs(start), Some(42));

        let running_10 = rec.after(OutputState::Running, start + Duration::from_secs(10));
        assert_eq!(running_10.elapsed_secs(start + Duration::from_secs(10)), Some(52));

        let paused = running_10.after(OutputState::Paused, start + Duration::from_secs(10));
        assert_eq!(paused.elapsed_secs(start + Duration::from_secs(70)), Some(52));

        let resumed = paused.after(OutputState::Running, start + Duration::from_secs(70));
        let after_5 = resumed.after(OutputState::Running, start + Duration::from_secs(70));
        assert_eq!(after_5.elapsed_secs(start + Duration::from_secs(75)), Some(57));

        assert_eq!(Recording::Off.after(OutputState::Paused, start), Recording::Paused { secs: 0 });
        assert_eq!(after_5.after(OutputState::Stopped, start), Recording::Off);
        assert_eq!(Recording::Off.elapsed_secs(start), None);
    }

    #[test]
    fn enable_server_sets_the_required_keys() {
        let dir = temp_dir("fresh");
        let path = dir.join("obs-websocket").join("config.json");
        enable_server(&path, "fresh-pass").expect("enable");
        let root: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["server_enabled"], true);
        assert_eq!(root["auth_required"], true);
        assert_eq!(root["server_password"], "fresh-pass");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enable_server_keeps_existing_password_port_and_unknown_keys() {
        let dir = temp_dir("existing");
        let path = dir.join("config.json");
        fs::write(
            &path,
            r#"{"server_enabled":false,"server_port":4456,"auth_required":false,
                "server_password":"keep-me","alerts_enabled":true,"custom":42}"#,
        )
        .unwrap();
        enable_server(&path, "fresh-pass").expect("enable");
        let root: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["server_enabled"], true);
        assert_eq!(root["auth_required"], true);
        assert_eq!(root["server_password"], "keep-me");
        assert_eq!(root["server_port"], 4456);
        assert_eq!(root["alerts_enabled"], true);
        assert_eq!(root["custom"], 42);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enable_server_refuses_invalid_json_without_changing_it() {
        let dir = temp_dir("invalid");
        let path = dir.join("config.json");
        fs::write(&path, "{ not json").unwrap();
        assert!(enable_server(&path, "fresh-pass").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ not json");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn endpoint_prefers_what_was_typed_over_obs_config() {
        let own = ServerConfig {
            enabled: true,
            port: 4456,
            password: "saved".to_owned(),
        };
        let cases = [
            ((4455, "typed"), Some(&own), (4455, "typed")),
            ((0, "typed"), Some(&own), (4456, "typed")),
            ((4455, ""), Some(&own), (4455, "saved")),
            ((0, ""), Some(&own), (4456, "saved")),
            ((0, ""), None, (4455, "")),
            ((4566, ""), None, (4566, "")),
        ];
        for (typed, own, (port, password)) in cases {
            assert_eq!(
                endpoint(typed, own),
                (port, password.to_owned()),
                "{typed:?}"
            );
        }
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
