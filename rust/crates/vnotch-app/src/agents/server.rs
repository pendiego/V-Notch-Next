//! The loopback server hook helpers talk to: `127.0.0.1` on an ephemeral port, a random per-run token that every request
//! must carry, and bodies capped at [`MAX_BODY`]. It answers two routes:
//! - `POST /v1/event`: a status event. Answered with 204 at once.
//! - `POST /v1/ask`: a permission or question. Answered with the user's decision when the card is answered, or with
//!   `fallback` after [`ASK_TIMEOUT`] or when the answer setting is off.

use std::fs;
use std::io::Write;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::agents::ask::Decision;
use vnotch_core::agents::endpoint::{ENDPOINT_FILE, Endpoint, TOKEN_BYTES, token_hex};
use vnotch_core::agents::hook::Envelope;
use vnotch_core::agents::http::{
    HeadError, parse_head, read_body, read_head, response, token_matches,
};

use super::hub;
use crate::log;

/// How long a request waits for the user's answer before it falls back to the agent's terminal.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a connection may stay idle while its request is read.
const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// Connections served at once; more get 503.
const MAX_CONNECTIONS: usize = 32;

/// Settings the server needs for one run.
pub struct Config {
    /// The token every request must carry.
    pub token: String,
    /// How long an ask waits for the user.
    pub ask_timeout: Duration,
}

static ASK_ENABLED: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicUsize = AtomicUsize::new(0);
static STARTED: LazyLock<Result<(), String>> = LazyLock::new(start_once);

/// Turns the answer-in-notch setting on or off. Asks that arrive while it is off fall back at once.
pub fn set_ask_enabled(on: bool) {
    ASK_ENABLED.store(on, Ordering::Relaxed);
}

/// Starts the server and writes the discovery file, once. Later calls return the first outcome.
///
/// # Errors
/// Returns why the server could not start: no app data directory, a failed bind, or a failed write.
pub fn start() -> Result<(), String> {
    STARTED.clone()
}

fn start_once() -> Result<(), String> {
    let dir = crate::settings::local_dir().ok_or("no local app data directory")?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .map_err(|e| format!("cannot bind loopback: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("loopback address: {e}"))?
        .port();
    let mut bytes = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| format!("cannot draw a token: {e}"))?;
    let token = token_hex(&bytes);
    let endpoint = Endpoint {
        port,
        token: token.clone(),
        pid: std::process::id(),
    };
    write_endpoint(&dir, &endpoint)?;
    let config = Arc::new(Config {
        token,
        ask_timeout: ASK_TIMEOUT,
    });
    spawn_accept(listener, config)
}

/// Runs the accept loop on its own thread.
///
/// # Errors
/// Returns why the thread could not start.
pub fn spawn_accept(listener: TcpListener, config: Arc<Config>) -> Result<(), String> {
    thread::Builder::new()
        .name("vnotch-agents".to_owned())
        .spawn(move || accept_loop(&listener, &config))
        .map(|_| ())
        .map_err(|e| format!("cannot start the agent server: {e}"))
}

fn write_endpoint(dir: &Path, endpoint: &Endpoint) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let text = serde_json::to_string(endpoint).map_err(|e| format!("endpoint: {e}"))?;
    let path = dir.join(ENDPOINT_FILE);
    let tmp = dir.join(format!("{ENDPOINT_FILE}.tmp"));
    fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|e| format!("cannot replace {}: {e}", path.display()))?;
    log::info(
        "AGENTS",
        &format!("listening on 127.0.0.1:{}", endpoint.port),
    );
    Ok(())
}

fn accept_loop(listener: &TcpListener, config: &Arc<Config>) {
    for stream in listener.incoming().flatten() {
        if OPEN.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
            OPEN.fetch_sub(1, Ordering::AcqRel);
            refuse(stream);
            continue;
        }
        let config = Arc::clone(config);
        let spawned = thread::Builder::new()
            .name("vnotch-agent-conn".to_owned())
            .spawn(move || {
                serve(stream, &config);
                OPEN.fetch_sub(1, Ordering::AcqRel);
            });
        if spawned.is_err() {
            OPEN.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

fn refuse(mut stream: TcpStream) {
    let _ = stream.write_all(&response(503, "{}"));
}

fn serve(mut stream: TcpStream, config: &Config) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let reply = handle(&mut stream, config).unwrap_or_else(|code| response(code, "{}"));
    let _ = stream.write_all(&reply);
    let _ = stream.flush();
}

/// Handles one request. `Err` carries the HTTP status to answer with.
fn handle(stream: &mut TcpStream, config: &Config) -> Result<Vec<u8>, u16> {
    let (head_bytes, mut body) = read_head(stream)?;
    let head = parse_head(&head_bytes).map_err(status_of)?;
    if !token_matches(head.token.as_deref(), &config.token) {
        return Err(401);
    }
    if head.method != "POST" {
        return Err(405);
    }
    if !matches!(head.path.as_str(), "/v1/event" | "/v1/ask") {
        return Err(404);
    }
    read_body(stream, &mut body, head.content_length)?;
    let envelope: Envelope = serde_json::from_slice(&body).map_err(|_| 400_u16)?;
    if head.path == "/v1/event" {
        hub::apply_event(&envelope, super::now_ms());
        crate::notch::wake();
        return Ok(response(204, ""));
    }
    Ok(response(200, &ask(stream, envelope, config.ask_timeout)))
}

fn status_of(error: HeadError) -> u16 {
    match error {
        HeadError::Malformed => 400,
        HeadError::LengthRequired => 411,
        HeadError::TooLarge => 413,
    }
}

/// Registers the request, wakes the notch, and waits for the answer or the timeout.
fn ask(stream: &TcpStream, envelope: Envelope, timeout: Duration) -> String {
    let decision = if ASK_ENABLED.load(Ordering::Relaxed) {
        await_decision(stream, envelope, timeout)
    } else {
        Decision::Fallback
    };
    serde_json::to_string(&decision).unwrap_or_else(|_| r#"{"kind":"fallback"}"#.to_owned())
}

fn peer_closed(stream: &TcpStream) -> bool {
    let mut byte = [0u8; 1];
    match stream.peek(&mut byte) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            false
        }
        Err(_) => true,
    }
}

fn await_decision(stream: &TcpStream, envelope: Envelope, timeout: Duration) -> Decision {
    let (id, rx) = hub::open_ask(envelope, super::now_ms());
    crate::notch::wake();
    let step = Duration::from_millis(50);
    let _ = stream.set_read_timeout(Some(step));
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining.min(step)) {
            Ok(decision) => return decision,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) if Instant::now() >= deadline => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if peer_closed(stream) {
            break;
        }
    }
    hub::close_ask(id);
    crate::notch::wake();
    Decision::Fallback
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use vnotch_core::agents::http::{MAX_BODY, TOKEN_HEADER};

    use super::*;

    /// Starts a server with a known token on an ephemeral port; returns the port.
    pub(crate) fn test_server(token: &str, timeout: Duration) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let config = Arc::new(Config {
            token: token.to_owned(),
            ask_timeout: timeout,
        });
        spawn_accept(listener, config).expect("spawn");
        port
    }

    fn post(port: u16, path: &str, token: &str, body: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        let request = format!(
            "POST {path} HTTP/1.1\r\n{TOKEN_HEADER}: {token}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).expect("write");
        let mut out = String::new();
        stream.read_to_string(&mut out).expect("read");
        out
    }

    #[test]
    fn requests_without_the_token_are_rejected() {
        let port = test_server("right-token", Duration::from_secs(1));
        let reply = post(port, "/v1/event", "wrong", "{}");
        assert!(reply.starts_with("HTTP/1.1 401"), "{reply}");
    }

    #[test]
    fn oversized_bodies_are_refused_before_they_are_read() {
        let port = test_server("t", Duration::from_secs(1));
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        let request = format!(
            "POST /v1/event HTTP/1.1\r\n{TOKEN_HEADER}: t\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY + 1
        );
        stream.write_all(request.as_bytes()).expect("write");
        let mut out = String::new();
        stream.read_to_string(&mut out).expect("read");
        assert!(out.starts_with("HTTP/1.1 413"), "{out}");
    }

    #[test]
    fn bad_json_and_unknown_routes_are_answered() {
        let port = test_server("t", Duration::from_secs(1));
        assert!(post(port, "/v1/event", "t", "{nope").starts_with("HTTP/1.1 400"));
        assert!(post(port, "/v1/unknown", "t", "{}").starts_with("HTTP/1.1 404"));
    }

    #[test]
    fn an_unanswered_ask_falls_back_after_the_timeout() {
        set_ask_enabled(true);
        let port = test_server("t", Duration::from_millis(150));
        let body = r#"{"agent":"codex","event":"PermissionRequest","session_id":"srv-timeout","cwd":"C:/p/x","tool":"Bash","detail":"ls"}"#;
        let started = std::time::Instant::now();
        let reply = post(port, "/v1/ask", "t", body);
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        assert!(reply.ends_with(r#"{"kind":"fallback"}"#), "{reply}");
        assert!(started.elapsed() >= Duration::from_millis(150));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_closed_hook_connection_falls_back_before_the_timeout() {
        set_ask_enabled(true);
        let port = test_server("t", Duration::from_secs(10));
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        let body = r#"{"agent":"codex","event":"PermissionRequest","session_id":"srv-eof","cwd":"C:/p/x","tool":"Bash","detail":"ls"}"#;
        let request = format!(
            "POST /v1/ask HTTP/1.1\r\n{TOKEN_HEADER}: t\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).expect("write");
        let started = std::time::Instant::now();
        while hub::id_of_session("srv-eof").is_none() {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "ask not registered"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        stream.shutdown(std::net::Shutdown::Both).expect("shutdown");
        let dropped = std::time::Instant::now();
        while hub::id_of_session("srv-eof").is_some() {
            assert!(
                dropped.elapsed() < Duration::from_secs(5),
                "ask stayed after disconnect"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
