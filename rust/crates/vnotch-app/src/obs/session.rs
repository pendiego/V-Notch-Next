//! One session to OBS's WebSocket server on `127.0.0.1`: connect, upgrade to WebSocket, identify, fetch recording,
//! streaming and scene state, follow events and send commands until the hub is switched off or the link drops.
//! The protocol is in `vnotch_core::pill_status::obs`; this file only moves bytes and tracks one session.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use vnotch_core::pill_status::obs::{self, Incoming, Output, OutputState, Recording};
use vnotch_core::pill_status::websocket::{self, Message, Reader};

use super::{Fault, Hub, Live};

/// How long connecting to OBS may take. OBS is local, so this is generous.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(800);
/// Longest wait for the server's handshake answer.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
/// Read slice while the OBS page is open.
const READ_SLICE_SHOWN: Duration = Duration::from_millis(100);
/// Read slice without the OBS page.
const READ_SLICE_HIDDEN: Duration = Duration::from_millis(400);
/// Read slice while waiting for the WebSocket handshake.
const HANDSHAKE_SLICE: Duration = Duration::from_millis(400);
/// Delay before asking again after OBS answers `NotReady`.
const NOT_READY_RETRY: Duration = Duration::from_secs(1);
/// Largest handshake answer accepted.
const HEAD_LIMIT: usize = 8 * 1024;

/// Runs one connection until the hub is switched off, OBS closes the link after identifying, or the link fails.
pub(super) fn session(hub: &Hub, port: u16, password: String) -> Result<(), Fault> {
    let link = connect(port).map_err(Fault::Broken)?;
    let mut open = Open {
        link,
        password,
        identified: false,
        live: Live {
            recording: Recording::Off,
            streaming: false,
            scenes: Vec::new(),
            scene: String::new(),
        },
        got_record: false,
        got_stream: false,
        got_scenes: false,
        retry_at: None,
    };
    loop {
        if !hub.enabled() {
            return Ok(());
        }
        for command in hub.take_commands() {
            open.send(&command.message())?;
        }
        if open.retry_at.is_some_and(|at| Instant::now() >= at) {
            open.retry_at = None;
            if open.identified {
                open.request_statuses()?;
            }
        }
        while let Some(message) = open
            .link
            .reader
            .next_message()
            .map_err(|err| Fault::Broken(format!("OBS sent an invalid frame: {err:?}")))?
        {
            if open.handle(message, hub)? {
                return Ok(());
            }
        }
        let mut slice = if hub.shown() {
            READ_SLICE_SHOWN
        } else {
            READ_SLICE_HIDDEN
        };
        if let Some(at) = open.retry_at {
            let now = Instant::now();
            if now >= at {
                continue;
            }
            slice = slice.min(at - now);
        }
        open.link.set_timeout(slice).map_err(Fault::Broken)?;
        open.link.fill().map_err(Fault::Broken)?;
    }
}

/// The session's own protocol state.
struct Open {
    link: Link,
    password: String,
    identified: bool,
    live: Live,
    got_record: bool,
    got_stream: bool,
    got_scenes: bool,
    retry_at: Option<Instant>,
}

impl Open {
    fn send(&mut self, text: &str) -> Result<(), Fault> {
        self.link.send(0x1, text.as_bytes()).map_err(Fault::Broken)
    }

    fn request_statuses(&mut self) -> Result<(), Fault> {
        for message in [
            obs::request(obs::GET_RECORD_STATUS, "record", None),
            obs::request(obs::GET_STREAM_STATUS, "stream", None),
            obs::request(obs::GET_SCENE_LIST, "scenes", None),
        ] {
            self.send(&message)?;
        }
        Ok(())
    }

    /// Handles one server message. Returns `true` when the connection ended cleanly.
    fn handle(&mut self, message: Message, hub: &Hub) -> Result<bool, Fault> {
        match message {
            Message::Text(text) => self.handle_text(&text, hub),
            Message::Ping(payload) => {
                self.link.send(0xA, &payload).map_err(Fault::Broken)?;
                Ok(false)
            }
            Message::Close => {
                if self.identified {
                    Ok(true)
                } else {
                    Err(Fault::Refused)
                }
            }
            Message::Binary(_) | Message::Pong(_) => Ok(false),
        }
    }

    fn handle_text(&mut self, text: &str, hub: &Hub) -> Result<bool, Fault> {
        match obs::parse(text) {
            Incoming::Hello { auth } => {
                let reply = identify_for(auth, &self.password)?;
                self.send(&reply)?;
            }
            Incoming::Identified => {
                self.identified = true;
                self.request_statuses()?;
            }
            Incoming::NotReady => {
                if self.identified {
                    self.retry_at = Some(Instant::now() + NOT_READY_RETRY);
                }
            }
            Incoming::OutputChanged { output, state } => {
                let now = Instant::now();
                match output {
                    Output::Record => self.live.recording = self.live.recording.after(state, now),
                    Output::Stream => self.live.streaming = state != OutputState::Stopped,
                }
                self.publish_if_ready(hub);
            }
            Incoming::Status {
                output,
                state,
                duration_ms,
            } => {
                let now = Instant::now();
                match output {
                    Output::Record => {
                        self.live.recording =
                            Recording::from_status(state, duration_ms, now);
                        self.got_record = true;
                    }
                    Output::Stream => {
                        self.live.streaming = state != OutputState::Stopped;
                        self.got_stream = true;
                    }
                }
                self.publish_if_ready(hub);
            }
            Incoming::Scenes { names, current } => {
                self.live.scenes = names;
                self.live.scene = current;
                self.got_scenes = true;
                self.publish_if_ready(hub);
            }
            Incoming::SceneChanged(name) => {
                self.live.scene = name;
                self.publish_if_ready(hub);
            }
            Incoming::ScenesStale => {
                if self.identified {
                    let request = obs::request(obs::GET_SCENE_LIST, "scenes", None);
                    self.send(&request)?;
                }
            }
            Incoming::Other => {}
        }
        Ok(false)
    }

    fn publish_if_ready(&self, hub: &Hub) {
        if self.got_record && self.got_stream && self.got_scenes && hub.enabled() {
            hub.publish(&self.live);
        }
    }
}

/// The Identify answer to a Hello. The authentication string is included when the server asks for a password.
fn identify_for(auth: Option<(String, String)>, password: &str) -> Result<String, Fault> {
    let Some((salt, challenge)) = auth else {
        return Ok(obs::identify(None));
    };
    if password.is_empty() {
        return Err(Fault::Refused);
    }
    Ok(obs::identify(Some(&obs::auth_string(
        password, &salt, &challenge,
    ))))
}

/// Opens the socket to OBS on `port` and completes the WebSocket handshake.
fn connect(port: u16) -> Result<Link, String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
        .map_err(|err| format!("OBS is not listening on port {port}: {err}"))?;
    stream
        .set_read_timeout(Some(HANDSHAKE_SLICE))
        .and_then(|()| stream.set_write_timeout(Some(CONNECT_TIMEOUT)))
        .map_err(|err| format!("OBS socket setup failed: {err}"))?;
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|err| format!("random key unavailable: {err}"))?;
    let key = websocket::client_key(random);
    let request = websocket::handshake_request(&format!("127.0.0.1:{port}"), &key);
    stream
        .write_all(request.as_bytes())
        .map_err(|err| format!("OBS handshake write failed: {err}"))?;
    let (head, rest) = read_head(&mut stream)?;
    if !websocket::handshake_accepted(&head, &key) {
        return Err("the server on that port is not obs-websocket".to_owned());
    }
    let mut reader = Reader::default();
    reader.push(&rest);
    Ok(Link { stream, reader })
}

/// Reads the handshake answer. Returns its head and any bytes that followed it.
fn read_head(stream: &mut TcpStream) -> Result<(String, Vec<u8>), String> {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let mut data = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..end]).into_owned();
            return Ok((head, data[end + 4..].to_vec()));
        }
        if data.len() > HEAD_LIMIT {
            return Err("OBS handshake answer is too long".to_owned());
        }
        if Instant::now() >= deadline {
            return Err("OBS did not answer the websocket handshake in time".to_owned());
        }
        match stream.read(&mut buf) {
            Ok(0) => return Err("OBS closed the connection during the handshake".to_owned()),
            Ok(n) => data.extend_from_slice(&buf[..n]),
            Err(err) if is_retry(&err) => {}
            Err(err) => return Err(format!("OBS handshake read failed: {err}")),
        }
    }
}

fn is_retry(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

/// An open WebSocket: the socket and the reassembly of what it delivers.
struct Link {
    stream: TcpStream,
    reader: Reader,
}

impl Link {
    fn set_timeout(&mut self, timeout: Duration) -> Result<(), String> {
        self.stream
            .set_read_timeout(Some(timeout))
            .map_err(|err| format!("OBS socket timeout setup failed: {err}"))
    }

    /// Reads whatever arrived within one read slice.
    fn fill(&mut self) -> Result<(), String> {
        let mut buf = [0u8; 4096];
        match self.stream.read(&mut buf) {
            Ok(0) => Err("OBS closed the connection".to_owned()),
            Ok(n) => {
                self.reader.push(&buf[..n]);
                Ok(())
            }
            Err(err) if is_retry(&err) => Ok(()),
            Err(err) => Err(format!("OBS connection lost: {err}")),
        }
    }

    /// Sends one masked frame.
    fn send(&mut self, opcode: u8, payload: &[u8]) -> Result<(), String> {
        let mut mask = [0u8; 4];
        getrandom::fill(&mut mask).map_err(|err| format!("mask unavailable: {err}"))?;
        let frame = websocket::encode_frame(opcode, payload, mask);
        self.stream
            .write_all(&frame)
            .map_err(|err| format!("OBS write failed: {err}"))
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;

    use serde_json::{Value, json};
    use vnotch_core::settings::model::NotchSettings;

    use super::*;
    use crate::obs::{Fault, Hub, Phase};

    /// The worked example of the obs-websocket protocol document.
    const PASSWORD: &str = "supersecretpassword";
    const SALT: &str = "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=";
    const CHALLENGE: &str = "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=";

    /// Disables the local hub when the fake server ends or panics, so the session cannot hang the test.
    struct StopOnDrop<'a>(&'a Hub);

    impl Drop for StopOnDrop<'_> {
        fn drop(&mut self) {
            let mut cfg = NotchSettings::default();
            cfg.pill_status_obs = false;
            self.0.configure(&cfg);
        }
    }

    fn hub_for(port: u16) -> Hub {
        let hub = Hub::new();
        let cfg = NotchSettings {
            pill_status_obs: true,
            obs_websocket_port: i32::from(port),
            obs_websocket_password: Some(PASSWORD.to_owned()),
            ..NotchSettings::default()
        };
        hub.configure(&cfg);
        hub.watch(true);
        hub
    }

    /// Reads the client's HTTP upgrade request and returns its `Sec-WebSocket-Key`.
    fn read_handshake(stream: &mut TcpStream) -> String {
        let mut data = Vec::new();
        let mut byte = [0u8; 1];
        while !data.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            data.push(byte[0]);
        }
        let head = String::from_utf8(data).unwrap();
        head.lines()
            .find_map(|line| line.strip_prefix("Sec-WebSocket-Key: "))
            .expect("the client sends a key")
            .to_owned()
    }

    /// Reads one client text frame. Clients always mask their frames.
    fn read_client_text(stream: &mut TcpStream) -> Value {
        let mut head = [0u8; 2];
        stream.read_exact(&mut head).unwrap();
        assert_eq!(head[1] & 0x80, 0x80, "client frames are masked");
        let len = match head[1] & 0x7f {
            126 => {
                let mut ext = [0u8; 2];
                stream.read_exact(&mut ext).unwrap();
                usize::from(u16::from_be_bytes(ext))
            }
            short => usize::from(short),
        };
        let mut mask = [0u8; 4];
        stream.read_exact(&mut mask).unwrap();
        let mut payload = vec![0u8; len];
        stream.read_exact(&mut payload).unwrap();
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[i % 4];
        }
        serde_json::from_slice(&payload).unwrap()
    }

    /// One unmasked server frame `opcode` carrying `payload`.
    fn server_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
        let mut frame = vec![0x80 | opcode];
        match u8::try_from(payload.len()) {
            Ok(len) if len < 126 => frame.push(len),
            _ => {
                frame.push(126);
                let len = u16::try_from(payload.len()).expect("a test message under 64 KiB");
                frame.extend_from_slice(&len.to_be_bytes());
            }
        }
        frame.extend_from_slice(payload);
        frame
    }

    fn server_text(message: &Value) -> Vec<u8> {
        server_frame(0x1, message.to_string().as_bytes())
    }

    fn server_close() -> Vec<u8> {
        server_frame(0x8, &[])
    }

    /// Answers the upgrade request and sends a Hello that asks for the password.
    fn answer_handshake(stream: &mut TcpStream) {
        let accept = websocket::accept_key(&read_handshake(stream));
        let upgrade = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        stream.write_all(upgrade.as_bytes()).unwrap();
        let hello = json!({
            "op": 0,
            "d": {
                "obsWebSocketVersion": "5.7.4",
                "rpcVersion": 1,
                "authentication": { "challenge": CHALLENGE, "salt": SALT }
            }
        });
        stream.write_all(&server_text(&hello)).unwrap();
    }

    /// Checks the Identify's authentication string, then accepts it.
    fn answer_identify(stream: &mut TcpStream) {
        let identify = read_client_text(stream);
        assert_eq!(identify["op"], 1);
        assert_eq!(
            identify["d"]["authentication"],
            obs::auth_string(PASSWORD, SALT, CHALLENGE)
        );
        let identified = json!({ "op": 2, "d": { "negotiatedRpcVersion": 1 } });
        stream.write_all(&server_text(&identified)).unwrap();
    }

    fn read_three_requests(stream: &mut TcpStream) {
        let mut kinds = Vec::new();
        for _ in 0..3 {
            let request = read_client_text(stream);
            kinds.push(request["d"]["requestType"].as_str().unwrap().to_owned());
        }
        kinds.sort();
        assert_eq!(
            kinds,
            ["GetRecordStatus", "GetSceneList", "GetStreamStatus"]
        );
    }

    fn status_response(request_type: &str, request_id: &str, data: Value) -> Value {
        json!({
            "op": 7,
            "d": {
                "requestType": request_type,
                "requestId": request_id,
                "requestStatus": { "result": true, "code": 100 },
                "responseData": data
            }
        })
    }

    fn scenes_response() -> Value {
        status_response(
            "GetSceneList",
            "scenes",
            json!({
                "currentProgramSceneName": "B",
                "scenes": [
                    {"sceneIndex": 0, "sceneName": "A"},
                    {"sceneIndex": 2, "sceneName": "C"},
                    {"sceneIndex": 1, "sceneName": "B"}
                ]
            }),
        )
    }

    fn answer_valid_statuses(stream: &mut TcpStream, out_of_order: bool) {
        let record = status_response(
            "GetRecordStatus",
            "record",
            json!({"outputActive": true, "outputPaused": false, "outputDuration": 42_000}),
        );
        let stream_answer = status_response(
            "GetStreamStatus",
            "stream",
            json!({"outputActive": false}),
        );
        let scenes = scenes_response();
        let answers: Vec<Value> = if out_of_order {
            vec![scenes, stream_answer, record]
        } else {
            vec![record, stream_answer, scenes]
        };
        for answer in answers {
            stream.write_all(&server_text(&answer)).unwrap();
        }
    }

    /// Waits until `check` holds or `timeout` expires.
    fn wait_until(timeout: Duration, mut check: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if check() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        check()
    }

    #[test]
    fn not_ready_then_connected_keeps_the_duration_and_scene_order() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hub = hub_for(port);
        let outcome = thread::scope(|scope| {
            let fake = scope.spawn(|| {
                let _stop = StopOnDrop(&hub);
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                answer_handshake(&mut stream);
                answer_identify(&mut stream);
                read_three_requests(&mut stream);
                let not_ready = json!({
                    "op": 7,
                    "d": {
                        "requestType": "GetRecordStatus",
                        "requestId": "record",
                        "requestStatus": { "result": false, "code": 207 }
                    }
                });
                stream.write_all(&server_text(&not_ready)).unwrap();
                thread::sleep(Duration::from_millis(1100));
                read_three_requests(&mut stream);
                answer_valid_statuses(&mut stream, true);
                assert!(
                    wait_until(Duration::from_secs(2), || {
                        matches!(
                            hub.phase(),
                            Phase::Connected(Live {
                                recording: Recording::Running { base_secs: 42, .. },
                                streaming: false,
                                ref scenes,
                                ref scene,
                                ..
                            }) if scenes == &["C", "B", "A"] && scene == "B"
                        )
                    }),
                    "phase was {:?}",
                    hub.phase()
                );
                thread::sleep(Duration::from_millis(100));
                stream.write_all(&server_close()).unwrap();
            });
            let result = session(&hub, port, PASSWORD.to_owned());
            fake.join().unwrap();
            result
        });
        assert_eq!(outcome, Ok(()));
    }

    #[test]
    fn scene_command_reaches_the_server_once_connected() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hub = hub_for(port);
        let outcome = thread::scope(|scope| {
            let fake = scope.spawn(|| {
                let _stop = StopOnDrop(&hub);
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                answer_handshake(&mut stream);
                answer_identify(&mut stream);
                read_three_requests(&mut stream);
                answer_valid_statuses(&mut stream, false);
                assert!(wait_until(Duration::from_secs(2), || {
                    matches!(hub.phase(), Phase::Connected(_))
                }));
                hub.send(obs::Command::SetScene("Chat".to_owned()));
                let command = read_client_text(&mut stream);
                assert_eq!(command["d"]["requestType"], "SetCurrentProgramScene");
                assert_eq!(command["d"]["requestData"]["sceneName"], "Chat");
                stream.write_all(&server_close()).unwrap();
            });
            let result = session(&hub, port, PASSWORD.to_owned());
            fake.join().unwrap();
            result
        });
        assert_eq!(outcome, Ok(()));
    }

    #[test]
    fn paused_event_keeps_the_recording_paused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hub = hub_for(port);
        let outcome = thread::scope(|scope| {
            let fake = scope.spawn(|| {
                let _stop = StopOnDrop(&hub);
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                answer_handshake(&mut stream);
                answer_identify(&mut stream);
                read_three_requests(&mut stream);
                answer_valid_statuses(&mut stream, false);
                assert!(wait_until(Duration::from_secs(2), || {
                    matches!(hub.phase(), Phase::Connected(_))
                }));
                let paused = json!({
                    "op": 5,
                    "d": {
                        "eventType": "RecordStateChanged",
                        "eventIntent": 64,
                        "eventData": {
                            "outputActive": false,
                            "outputState": "OBS_WEBSOCKET_OUTPUT_PAUSED"
                        }
                    }
                });
                stream.write_all(&server_text(&paused)).unwrap();
                assert!(wait_until(Duration::from_secs(2), || {
                    matches!(
                        hub.phase(),
                        Phase::Connected(Live {
                            recording: Recording::Paused { .. },
                            ..
                        })
                    )
                }));
                match hub.phase() {
                    Phase::Connected(live) => {
                        assert!(matches!(live.recording, Recording::Paused { .. }));
                        assert_ne!(live.recording, Recording::Off);
                    }
                    other => panic!("expected Connected, got {other:?}"),
                }
                stream.write_all(&server_close()).unwrap();
            });
            let result = session(&hub, port, PASSWORD.to_owned());
            fake.join().unwrap();
            result
        });
        assert_eq!(outcome, Ok(()));
    }

    #[test]
    fn close_after_identify_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hub = hub_for(port);
        let outcome = thread::scope(|scope| {
            let fake = scope.spawn(|| {
                let _stop = StopOnDrop(&hub);
                let (mut stream, _) = listener.accept().unwrap();
                answer_handshake(&mut stream);
                let identify = read_client_text(&mut stream);
                assert_eq!(identify["op"], 1);
                stream.write_all(&server_close()).unwrap();
            });
            let result = session(&hub, port, PASSWORD.to_owned());
            fake.join().unwrap();
            result
        });
        assert_eq!(outcome, Err(Fault::Refused));
    }

    #[test]
    fn command_outside_connected_never_reaches_the_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hub = hub_for(port);
        let outcome = thread::scope(|scope| {
            let fake = scope.spawn(|| {
                let _stop = StopOnDrop(&hub);
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                answer_handshake(&mut stream);
                answer_identify(&mut stream);
                read_three_requests(&mut stream);
                assert!(!matches!(hub.phase(), Phase::Connected(_)));
                hub.send(obs::Command::StartRecord);
                answer_valid_statuses(&mut stream, false);
                assert!(wait_until(Duration::from_secs(2), || {
                    matches!(hub.phase(), Phase::Connected(_))
                }));
                stream
                    .set_read_timeout(Some(Duration::from_millis(300)))
                    .unwrap();
                let mut byte = [0u8; 1];
                match stream.read(&mut byte) {
                    Err(err) if is_retry(&err) => {}
                    other => panic!("expected no command, got {other:?}"),
                }
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                stream.write_all(&server_close()).unwrap();
            });
            let result = session(&hub, port, PASSWORD.to_owned());
            fake.join().unwrap();
            result
        });
        assert_eq!(outcome, Ok(()));
    }
}
