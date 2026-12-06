//! The hook helper: `vnotch.exe --agent-hook <claude|codex> <event>`, run by the agent for each registered event.
//!
//! It reads the hook payload from stdin and forwards it to the running app over loopback. Status events return at once.
//! Permission requests and questions wait for the user's answer in the notch, then print the decision the agent reads.
//! When the app is not running, the file is missing, or the answer times out, it prints nothing and exits 0, so the
//! agent asks in its own terminal. It never fails the agent's hook.

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

use vnotch_core::agents::ask::{Decision, hook_output};
use vnotch_core::agents::endpoint::{self, ENDPOINT_FILE, Endpoint};
use vnotch_core::agents::hook::{Agent, Event, HookCall};

/// Longest a hook payload may be, in bytes.
const MAX_PAYLOAD: u64 = 1024 * 1024;
/// How long connecting to the app may take before the app counts as not running.
const CONNECT: Duration = Duration::from_millis(300);
/// How long a status event may take to be accepted.
const EVENT_IO: Duration = Duration::from_secs(2);
/// How long an ask may wait: longer than the app's own answer window.
const ASK_IO: Duration = Duration::from_secs(130);

/// Runs the helper with the arguments after `--agent-hook`. Always exits 0.
pub fn run(args: &[String]) -> ExitCode {
    let mut raw = String::new();
    if std::io::stdin()
        .take(MAX_PAYLOAD)
        .read_to_string(&mut raw)
        .is_ok()
        && let Some(endpoint) = read_endpoint()
        && let Some(output) = exchange(args, &raw, &endpoint)
    {
        write_stdout(&output);
    }
    ExitCode::SUCCESS
}

/// Forwards one hook call and returns what to print, if anything.
#[must_use]
pub fn exchange(args: &[String], raw: &str, endpoint: &Endpoint) -> Option<String> {
    let agent = Agent::parse(args.first()?)?;
    let event = Event::parse(args.get(1)?)?;
    let call = HookCall::parse(agent, event, raw).ok()?;
    let body = serde_json::to_string(&call.envelope()).ok()?;
    if !call.wants_decision() {
        post(endpoint, "/v1/event", &body, EVENT_IO)?;
        return None;
    }
    let reply = post(endpoint, "/v1/ask", &body, ASK_IO)?;
    let decision: Decision = serde_json::from_str(&reply).ok()?;
    hook_output(&call, &decision)
}

fn read_endpoint() -> Option<Endpoint> {
    let dir = crate::settings::local_dir()?;
    let text = fs::read_to_string(dir.join(ENDPOINT_FILE)).ok()?;
    endpoint::parse(&text).ok()
}

/// Sends one POST and returns the body of a 2xx reply.
fn post(endpoint: &Endpoint, path: &str, body: &str, io: Duration) -> Option<String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT).ok()?;
    stream.set_write_timeout(Some(CONNECT)).ok()?;
    stream.set_read_timeout(Some(io)).ok()?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nX-VNotch-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        endpoint.token,
        body.len()
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).ok()?;
    let (head, rest) = reply.split_once("\r\n\r\n")?;
    let ok = head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.1 204");
    ok.then(|| rest.to_owned())
}

fn write_stdout(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::Arc;
    use std::time::Duration;

    use serde_json::{Value, json};
    use vnotch_core::agents::ask::Answer;
    use vnotch_core::agents::endpoint::token_hex;

    use super::*;
    use crate::agents::hub;
    use crate::agents::server::{self, Config};

    /// A permission request on `session`, with the payload the agent sends.
    fn permission(session: &str) -> String {
        json!({
            "session_id": session,
            "cwd": "C:\\proj\\e2e",
            "tool_name": "Bash",
            "tool_input": {"command": "git status"}
        })
        .to_string()
    }

    /// A question on `session`, with one single-select question.
    fn question(session: &str) -> String {
        json!({
            "session_id": session,
            "cwd": "C:\\proj\\e2e",
            "tool_name": "AskUserQuestion",
            "tool_input": {"questions": [{
                "question": "Which framework?",
                "header": "F",
                "options": [{"label": "React"}, {"label": "Vue"}],
                "multiSelect": false
            }]}
        })
        .to_string()
    }

    fn endpoint_for(port: u16, token: &str) -> Endpoint {
        Endpoint {
            port,
            token: token.to_owned(),
            pid: 0,
        }
    }

    fn args(agent: &str, event: &str) -> Vec<String> {
        vec![agent.to_owned(), event.to_owned()]
    }

    fn start(token: &str, timeout: Duration) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let config = Arc::new(Config {
            token: token.to_owned(),
            ask_timeout: timeout,
        });
        server::spawn_accept(listener, config).expect("spawn");
        port
    }

    /// Waits until the request of `session` is queued and returns its id.
    fn wait_for_request(session: &str) -> u64 {
        for _ in 0..500 {
            if let Some(id) = hub::id_of_session(session) {
                return id;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("request for {session} never reached the queue");
    }

    #[test]
    fn helper_exits_quietly_when_the_app_is_not_running() {
        let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = closed.local_addr().expect("addr").port();
        drop(closed);
        let token = token_hex(&[1u8; 32]);
        let out = exchange(
            &args("claude", "PermissionRequest"),
            &permission("hook-closed"),
            &endpoint_for(port, &token),
        );
        assert_eq!(out, None);
    }

    #[test]
    fn helper_rejects_unknown_arguments_and_bad_payloads() {
        let token = token_hex(&[2u8; 32]);
        let port = start(&token, Duration::from_secs(1));
        let ep = endpoint_for(port, &token);
        assert_eq!(exchange(&args("vim", "Stop"), &permission("x"), &ep), None);
        assert_eq!(
            exchange(&args("claude", "Nope"), &permission("x"), &ep),
            None
        );
        assert_eq!(exchange(&args("claude", "Stop"), "{broken", &ep), None);
    }

    #[test]
    fn wrong_token_gets_no_decision() {
        let port = start("server-token", Duration::from_secs(1));
        let ep = endpoint_for(port, &token_hex(&[3u8; 32]));
        assert_eq!(
            exchange(
                &args("claude", "PermissionRequest"),
                &permission("hook-wrong-token"),
                &ep
            ),
            None
        );
    }

    #[test]
    fn unanswered_permission_times_out_to_no_output() {
        server::set_ask_enabled(true);
        let token = token_hex(&[4u8; 32]);
        let port = start(&token, Duration::from_millis(200));
        let ep = endpoint_for(port, &token);
        let started = std::time::Instant::now();
        assert_eq!(
            exchange(
                &args("codex", "PermissionRequest"),
                &permission("hook-timeout"),
                &ep
            ),
            None
        );
        assert!(started.elapsed() >= Duration::from_millis(150));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    /// End to end: the helper blocks on its input, the app answers the card, and the printed JSON is the decision.
    #[test]
    fn permission_round_trip_prints_the_allow_decision() {
        server::set_ask_enabled(true);
        let token = token_hex(&[5u8; 32]);
        let port = start(&token, Duration::from_secs(30));
        let ep = endpoint_for(port, &token);
        let helper = std::thread::spawn(move || {
            exchange(
                &args("claude", "PermissionRequest"),
                &permission("hook-e2e-perm"),
                &ep,
            )
        });
        let id = wait_for_request("hook-e2e-perm");
        assert!(hub::answer(id, Decision::Allow));
        let out = helper.join().expect("helper").expect("decision printed");
        let parsed: Value = serde_json::from_str(&out).expect("json");
        assert_eq!(
            parsed,
            json!({"hookSpecificOutput": {
                "hookEventName": "PermissionRequest",
                "decision": {"behavior": "allow"}
            }})
        );
    }

    /// End to end: a question is answered with the chosen label, echoed with the answer map.
    #[test]
    fn question_round_trip_prints_the_answers() {
        server::set_ask_enabled(true);
        let token = token_hex(&[6u8; 32]);
        let port = start(&token, Duration::from_secs(30));
        let ep = endpoint_for(port, &token);
        let helper = std::thread::spawn(move || {
            exchange(
                &args("claude", "PreToolUse"),
                &question("hook-e2e-ask"),
                &ep,
            )
        });
        let id = wait_for_request("hook-e2e-ask");
        assert!(hub::answer(
            id,
            Decision::Answers {
                answers: vec![Answer {
                    question: "Which framework?".to_owned(),
                    labels: vec!["Vue".to_owned()],
                }],
            }
        ));
        let out: Value =
            serde_json::from_str(&helper.join().expect("helper").expect("decision printed"))
                .expect("json");
        let hso = &out["hookSpecificOutput"];
        assert_eq!(hso["permissionDecision"], "allow");
        assert_eq!(hso["updatedInput"]["answers"]["Which framework?"], "Vue");
    }

    #[test]
    fn raw_socket_post_is_accepted_with_the_token() {
        let token = token_hex(&[7u8; 32]);
        let port = start(&token, Duration::from_secs(1));
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        let body = r#"{"agent":"codex","event":"Stop","session_id":"raw","cwd":"C:/x/raw"}"#;
        let request = format!(
            "POST /v1/event HTTP/1.1\r\nX-VNotch-Token: {token}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).expect("write");
        let mut out = String::new();
        stream.read_to_string(&mut out).expect("read");
        assert!(out.starts_with("HTTP/1.1 204"), "{out}");
    }
}
