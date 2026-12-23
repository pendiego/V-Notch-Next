//! OBS recording and streaming state over obs-websocket v5 on `127.0.0.1`.
//!
//! One session at a time: connect, upgrade to a WebSocket, identify (with the password when OBS asks for one), ask
//! for both output states, then follow the output events until the source is switched off or the link drops. The
//! protocol is in `vnotch_core::pill_status`; this file only moves the bytes.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::pill_status::obs::{self, Incoming, Output};
use vnotch_core::pill_status::websocket::{self, Message, Reader};

use super::{CHECK_EVERY, Snapshot, Wanted};
use crate::log;

/// How long connecting to OBS may take. OBS is local, so this is generous.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(800);
/// Longest wait for the server's handshake answer.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
/// Read slice, so a session notices that its source was switched off.
const READ_SLICE: Duration = Duration::from_millis(400);
/// Pause before connecting again after a session ends.
const RETRY_EVERY: Duration = Duration::from_secs(4);
/// Largest handshake answer accepted.
const HEAD_LIMIT: usize = 8 * 1024;

/// Where a session reports what it sees: the shared snapshot, and the flag the shell checks to redraw.
struct Sink<'a> {
    shared: &'a Mutex<Snapshot>,
    changed: &'a AtomicBool,
}

impl Sink<'_> {
    /// Records one output's state. A recording keeps the time it was first seen running, unless a status answer gives
    /// the duration.
    fn update(&self, output: Output, active: bool, duration_ms: Option<u64>) {
        if let Ok(mut snap) = self.shared.lock() {
            match output {
                Output::Record if active => {
                    let base = duration_ms.map_or(0, |ms| ms / 1000);
                    let keep = snap.recording.filter(|_| duration_ms.is_none());
                    snap.recording = Some(keep.unwrap_or((Instant::now(), base)));
                }
                Output::Record => snap.recording = None,
                Output::Stream => snap.streaming = active,
            }
        }
        self.changed.store(true, Ordering::Relaxed);
    }

    /// Forgets both outputs, when the session ends.
    fn clear(&self) {
        if let Ok(mut snap) = self.shared.lock() {
            snap.recording = None;
            snap.streaming = false;
        }
        self.changed.store(true, Ordering::Relaxed);
    }
}

/// Keeps a session to OBS open while the OBS source is switched on.
pub(super) fn worker(wanted: &Mutex<Wanted>, shared: &Mutex<Snapshot>, changed: &AtomicBool) {
    let sink = Sink { shared, changed };
    let mut last_error = String::new();
    loop {
        if !wanted.lock().is_ok_and(|w| w.obs) {
            thread::sleep(CHECK_EVERY);
            continue;
        }
        let outcome = session(wanted, &sink);
        sink.clear();
        if let Err(reason) = outcome
            && reason != last_error
        {
            log::error("OBS", &reason);
            last_error = reason;
        }
        thread::sleep(RETRY_EVERY);
    }
}

/// One connection, from connect to the end of the link. `Ok` when the source was switched off or OBS closed the link
/// after a clean close.
fn session(wanted: &Mutex<Wanted>, sink: &Sink<'_>) -> Result<(), String> {
    let (port, password) = wanted
        .lock()
        .map_or((0, String::new()), |w| (w.port, w.password.clone()));
    let mut link = connect(port)?;
    loop {
        if !wanted.lock().is_ok_and(|w| w.obs) {
            return Ok(());
        }
        while let Some(message) = link
            .reader
            .next_message()
            .map_err(|err| format!("OBS sent an invalid frame: {err:?}"))?
        {
            match message {
                Message::Text(text) => {
                    for reply in handle(&text, &password, sink)? {
                        link.send(0x1, reply.as_bytes())?;
                    }
                }
                Message::Ping(payload) => link.send(0xA, &payload)?,
                Message::Close => return Ok(()),
                Message::Binary(_) | Message::Pong(_) => {}
            }
        }
        link.fill()?;
    }
}

/// Opens the socket to OBS on `port` and completes the WebSocket handshake.
fn connect(port: u16) -> Result<Link, String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
        .map_err(|err| format!("OBS is not listening on port {port}: {err}"))?;
    stream
        .set_read_timeout(Some(READ_SLICE))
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

/// Acts on one server message. Returns the messages to send back.
fn handle(text: &str, password: &str, sink: &Sink<'_>) -> Result<Vec<String>, String> {
    match obs::parse(text) {
        Incoming::Hello { auth } => Ok(vec![identify_for(auth, password)?]),
        Incoming::Identified => Ok(vec![
            obs::request(obs::GET_RECORD_STATUS, "record"),
            obs::request(obs::GET_STREAM_STATUS, "stream"),
        ]),
        Incoming::OutputChanged { output, active } => {
            sink.update(output, active, None);
            Ok(Vec::new())
        }
        Incoming::Status {
            output,
            ok,
            active,
            duration_ms,
        } => {
            if ok {
                sink.update(output, active, duration_ms);
            }
            Ok(Vec::new())
        }
        Incoming::Other => Ok(Vec::new()),
    }
}

/// The Identify answer to a Hello. The authentication string is included when the server asks for a password.
fn identify_for(auth: Option<(String, String)>, password: &str) -> Result<String, String> {
    let Some((salt, challenge)) = auth else {
        return Ok(obs::identify(None));
    };
    if password.is_empty() {
        return Err(format!(
            "OBS asks for a websocket password, and none is set in the {} settings",
            vnotch_core::branding::DISPLAY_NAME
        ));
    }
    Ok(obs::identify(Some(&obs::auth_string(
        password, &salt, &challenge,
    ))))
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

    use serde_json::{Value, json};

    use super::*;

    /// The worked example of the obs-websocket protocol document.
    const PASSWORD: &str = "supersecretpassword";
    const SALT: &str = "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=";
    const CHALLENGE: &str = "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=";

    /// Ends the session when the fake server returns, also when one of its checks panics, so the test cannot hang.
    struct StopOnDrop<'a>(&'a Mutex<Wanted>);

    impl Drop for StopOnDrop<'_> {
        fn drop(&mut self) {
            if let Ok(mut wanted) = self.0.lock() {
                wanted.obs = false;
            }
        }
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

    /// One unmasked server text frame carrying `message` (up to 64 KiB).
    fn server_text(message: &Value) -> Vec<u8> {
        let payload = message.to_string();
        let mut frame = vec![0x81];
        match u8::try_from(payload.len()) {
            Ok(len) if len < 126 => frame.push(len),
            _ => {
                frame.push(126);
                let len = u16::try_from(payload.len()).expect("a test message under 64 KiB");
                frame.extend_from_slice(&len.to_be_bytes());
            }
        }
        frame.extend_from_slice(payload.as_bytes());
        frame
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

    /// Answers the two status requests: a recording running for 42 seconds and an idle stream.
    fn answer_status(stream: &mut TcpStream) {
        for (request_type, request_id, active, duration) in [
            ("GetRecordStatus", "record", true, Some(42_000)),
            ("GetStreamStatus", "stream", false, None),
        ] {
            let request = read_client_text(stream);
            assert_eq!(request["d"]["requestType"], request_type);
            assert_eq!(request["d"]["requestId"], request_id);
            let mut response = json!({
                "op": 7,
                "d": {
                    "requestType": request_type,
                    "requestId": request_id,
                    "requestStatus": { "result": true, "code": 100 },
                    "responseData": { "outputActive": active }
                }
            });
            if let Some(ms) = duration {
                response["d"]["responseData"]["outputDuration"] = json!(ms);
            }
            stream.write_all(&server_text(&response)).unwrap();
        }
    }

    /// Plays OBS through one whole session.
    fn fake_obs(listener: &TcpListener, wanted: &Mutex<Wanted>) {
        let _stop = StopOnDrop(wanted);
        let (mut stream, _) = listener.accept().unwrap();
        answer_handshake(&mut stream);
        answer_identify(&mut stream);
        answer_status(&mut stream);
        // Give the session time to read the answers, then tell it to stop while the socket is still open.
        thread::sleep(Duration::from_millis(500));
        if let Ok(mut wanted) = wanted.lock() {
            wanted.obs = false;
        }
        thread::sleep(READ_SLICE * 3);
    }

    #[test]
    fn a_session_authenticates_and_reads_the_recording_state() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let wanted = Mutex::new(Wanted {
            obs: true,
            port,
            password: PASSWORD.to_owned(),
            ..Wanted::default()
        });
        let shared = Mutex::new(Snapshot::default());
        let changed = AtomicBool::new(false);
        let sink = Sink {
            shared: &shared,
            changed: &changed,
        };
        let outcome = thread::scope(|scope| {
            scope.spawn(|| fake_obs(&listener, &wanted));
            session(&wanted, &sink)
        });
        assert_eq!(outcome, Ok(()));
        let snap = shared.lock().unwrap();
        let (_, base_secs) = snap.recording.expect("the fake OBS is recording");
        assert_eq!(
            base_secs, 42,
            "the status answer's duration is the base time"
        );
        assert!(!snap.streaming, "the stream answer says idle");
        assert!(changed.load(Ordering::Relaxed));
    }
}
