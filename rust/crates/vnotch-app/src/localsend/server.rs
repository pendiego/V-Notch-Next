//! The server LocalSend devices `register` with after hearing our announcement or being given this PC's address. One
//! connection at a time on the server's own thread: the requests are small. Phones with encryption on (the default)
//! speak HTTPS and phones with it off plain HTTP, so both are served on the one port.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use native_tls::{Identity, TlsAcceptor};
use vnotch_core::agents::http::{HeadError, parse_head, read_body, read_head, response};

use super::{DeviceInfo, Store, cert, lock, scan};
use crate::i18n::tr;
use crate::log;

/// How long an idle accept loop sleeps before it checks whether to stop.
const ACCEPT_PAUSE: Duration = Duration::from_millis(200);
/// How long a connection may stay idle while its request is read or its answer written.
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const TLS_HANDSHAKE: u8 = 0x16;

/// Serves `listener` (non-blocking) until `stop`.
pub(super) fn run(
    listener: &TcpListener,
    me: &DeviceInfo,
    store: &Mutex<Store>,
    stop: &AtomicBool,
) {
    let json = serde_json::to_string(me).unwrap_or_else(|_| "{}".to_owned());
    let me = Me { info: me, json: &json };
    let mut tls = None;
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, peer)) => serve(stream, peer, &me, store, &mut tls),
            Err(e) => {
                if e.kind() != std::io::ErrorKind::WouldBlock {
                    log::info("LOCALSEND", &format!("accept failed: {e}"));
                }
                thread::sleep(ACCEPT_PAUSE);
            }
        }
    }
}

fn serve(
    mut stream: TcpStream,
    peer: SocketAddr,
    me: &Me<'_>,
    store: &Mutex<Store>,
    tls: &mut Option<TlsAcceptor>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let mut first = [0u8; 1];
    if !matches!(stream.peek(&mut first), Ok(1) if first[0] == TLS_HANDSHAKE) {
        answer(&mut stream, peer, me, store);
        return;
    }
    let Some(acceptor) = acceptor(tls) else {
        return;
    };
    match acceptor.accept(stream) {
        Ok(mut stream) => answer(&mut stream, peer, me, store),
        Err(e) => log::info("LOCALSEND", &format!("tls handshake failed: {e}")),
    }
}

fn acceptor(tls: &mut Option<TlsAcceptor>) -> Option<&TlsAcceptor> {
    if tls.is_none() {
        let cert = cert::load_or_create()?;
        let made = Identity::from_pkcs12(&cert.pfx, cert::password()).and_then(TlsAcceptor::new);
        match made {
            Ok(acceptor) => *tls = Some(acceptor),
            Err(e) => log::info("LOCALSEND", &format!("tls identity failed: {e}")),
        }
    }
    tls.as_ref()
}

fn answer<S: Read + Write>(stream: &mut S, peer: SocketAddr, me: &Me<'_>, store: &Mutex<Store>) {
    let reply = handle(stream, peer, me, store).unwrap_or_else(|code| response(code, "{}"));
    let _ = stream.write_all(&reply);
    let _ = stream.flush();
}

/// Answers one request. `Err` carries the status to answer with.
fn handle<S: Read>(
    stream: &mut S,
    peer: SocketAddr,
    me: &Me<'_>,
    store: &Mutex<Store>,
) -> Result<Vec<u8>, u16> {
    let (head_bytes, mut body) = read_head(stream)?;
    let head = parse_head(&head_bytes).map_err(status_of)?;
    // Read the whole body first, so a refusal does not reset the connection under the sender.
    read_body(stream, &mut body, head.content_length)?;
    let path = head.path.split('?').next().unwrap_or_default();
    match (head.method.as_str(), path) {
        ("POST", "/api/localsend/v2/register") => {
            let info: DeviceInfo = serde_json::from_slice(&body).map_err(|_| 400_u16)?;
            let SocketAddr::V4(peer) = peer else {
                return Err(400);
            };
            if !info.fingerprint.is_empty() {
                lock(store).upsert(&info, *peer.ip());
            }
            Ok(response(200, me.json))
        }
        ("GET", "/") => Ok(pair(peer, me, store)),
        ("GET", "/api/localsend/v2/info") => Ok(response(200, me.json)),
        // This PC does not receive yet: the phone shows the send as declined.
        ("POST", "/api/localsend/v2/prepare-upload") => Err(403),
        _ => Err(404),
    }
}

/// This PC as the server knows it: the struct to register with a phone and its JSON for answers.
struct Me<'a> {
    info: &'a DeviceInfo,
    json: &'a str,
}

/// The page a phone opens from the QR code. Its request teaches this PC the phone's hardware address, which a campus
/// access point that drops broadcasts keeps it from learning, so registering back now works where a scan does not.
fn pair(peer: SocketAddr, me: &Me<'_>, store: &Mutex<Store>) -> Vec<u8> {
    let ok = match peer {
        SocketAddr::V4(peer) => scan::register_with(*peer.ip(), me.info, store),
        SocketAddr::V6(_) => false,
    };
    log::info(
        "LOCALSEND",
        &format!("pair from {}: {}", peer.ip(), if ok { "ok" } else { "failed" }),
    );
    let alias = me.info.alias.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (title, hint) = if ok {
        (tr("localsend.pairOk").replace("{0}", &alias), tr("localsend.pairOkHint"))
    } else {
        (alias, tr("localsend.pairFailed"))
    };
    let body = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\"><title>{title}</title><body style=\"font:18px system-ui,sans-serif;text-align:center;margin:20vh 1.5em 0\"><h1>{title}</h1><p>{hint}</p>"
    );
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn status_of(error: HeadError) -> u16 {
    match error {
        HeadError::Malformed => 400,
        HeadError::LengthRequired => 411,
        HeadError::TooLarge => 413,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::net::Ipv4Addr;
    use std::sync::Arc;

    use super::*;

    fn request(port: u16, raw: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        stream.write_all(raw.as_bytes()).expect("write");
        let mut out = String::new();
        stream.read_to_string(&mut out).expect("read");
        out
    }

    type Running = (
        u16,
        Arc<Mutex<Store>>,
        Arc<AtomicBool>,
        thread::JoinHandle<()>,
    );

    /// A server for "My PC" on a loopback port: the port, the store, the stop flag and the thread.
    fn serve_loopback() -> Running {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let me = DeviceInfo {
            alias: "My PC".to_owned(),
            fingerprint: "me".to_owned(),
            ..DeviceInfo::default()
        };
        let store = Arc::new(Mutex::new(Store::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (store, stop) = (Arc::clone(&store), Arc::clone(&stop));
            thread::spawn(move || run(&listener, &me, &store, &stop))
        };
        (port, store, stop, worker)
    }

    #[test]
    fn register_records_the_device_and_answers_with_our_info() {
        let (port, store, stop, worker) = serve_loopback();
        let body = r#"{"alias":"Pixel","fingerprint":"p","port":53317,"protocol":"https"}"#;
        let reply = request(
            port,
            &format!(
                "POST /api/localsend/v2/register HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        assert!(reply.contains(r#""alias":"My PC""#), "{reply}");
        let phones = lock(&store).recent();
        assert_eq!(phones.len(), 1);
        assert_eq!(phones[0].ip, Ipv4Addr::LOCALHOST);
        assert_eq!(phones[0].alias, "Pixel");

        let declined = request(
            port,
            "POST /api/localsend/v2/prepare-upload HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}",
        );
        assert!(declined.starts_with("HTTP/1.1 403"), "{declined}");
        let page = request(port, "GET /?x=1 HTTP/1.1\r\n\r\n");
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert!(page.contains("text/html"), "{page}");
        let missing = request(port, "GET /x HTTP/1.1\r\n\r\n");
        assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");

        stop.store(true, Ordering::Release);
        worker.join().expect("server thread ends");
    }

    #[cfg(windows)]
    #[test]
    fn register_over_https_records_the_device() {
        let (port, store, stop, worker) = serve_loopback();
        let connector = native_tls::TlsConnector::builder()
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .build()
            .expect("connector");
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        let mut tls = connector.connect("localhost", tcp).expect("handshake");
        let body = r#"{"alias":"Pixel","fingerprint":"p","port":53317,"protocol":"https"}"#;
        let raw = format!(
            "POST /api/localsend/v2/register HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        tls.write_all(raw.as_bytes()).expect("write");
        let mut reply = String::new();
        let _ = tls.read_to_string(&mut reply);
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        assert!(reply.contains(r#""alias":"My PC""#), "{reply}");
        assert_eq!(lock(&store).recent()[0].alias, "Pixel");

        stop.store(true, Ordering::Release);
        worker.join().expect("server thread ends");
    }
}
