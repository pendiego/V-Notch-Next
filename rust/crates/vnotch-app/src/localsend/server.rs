//! The server LocalSend devices talk to on this PC: `register` after hearing our announcement or being given this
//! PC's address, `info`, the QR pairing page, and the transfers of [`vnotch_core::localsend`] (one thread per
//! connection, so a long upload does not hold up a `cancel`). Phones with encryption on (the default) speak HTTPS and
//! phones with it off plain HTTP, so both are served on the one port; transfers need HTTPS while this PC announces it.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use native_tls::{Identity, TlsAcceptor, TlsStream};
use vnotch_core::localsend::{
    Conn, Deadline, End, Gate, Host, IDLE, OfferView, Pass, Peer, Receiver, Refused, Request,
    Settings, Stopped, read_request, response,
};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::UI::Shell::FOLDERID_Downloads;

use super::hub::{Answer, hub};
use super::{DeviceInfo, Store, cert, lock, scan, send};
use crate::i18n::tr;
use crate::log;

/// How long an idle accept loop sleeps before it checks whether to stop.
const ACCEPT_PAUSE: Duration = Duration::from_millis(200);
/// How long the TLS handshake of a connection may take in all.
const HANDSHAKE_FOR: Duration = Duration::from_secs(10);
/// How long a request head may take to arrive in all.
const HEAD_FOR: Duration = Duration::from_secs(10);
/// How long a small body (`register`) may take to arrive in all.
const SMALL_BODY_FOR: Duration = Duration::from_secs(30);
/// Connections served at once; more are answered 503 and closed.
const MAX_CONNECTIONS: usize = 32;
/// Connections one address may hold at once; more are closed unanswered (an answer would be plain text on what may
/// be a TLS connection).
const MAX_PER_PEER: usize = 8;
/// Largest `register` body.
const SMALL_BODY: usize = 64 * 1024;
/// How long telling a sender that the user stopped its transfer may take.
const TELL_TIMEOUT: Duration = Duration::from_secs(5);
const TLS_HANDSHAKE: u8 = 0x16;

/// The receive engine of the process; it outlives any one server.
static RECEIVER: LazyLock<Receiver<AppHost>> = LazyLock::new(|| Receiver::new(AppHost));
/// Connections being served.
static GATE: Gate = Gate::new(MAX_CONNECTIONS, MAX_PER_PEER);
/// Whether the running server announces HTTPS.
static HTTPS_ONLY: AtomicBool = AtomicBool::new(false);
/// Set once the log says a server started without a certificate.
static NO_TLS_LOGGED: AtomicBool = AtomicBool::new(false);

/// What every connection of one server shares.
pub(super) struct Server {
    me: DeviceInfo,
    json: String,
    store: Arc<Mutex<Store>>,
    tls: Mutex<Option<TlsAcceptor>>,
}

impl Server {
    /// A server answering as `me`, recording devices in `store`, speaking TLS with `tls` (made on first use when
    /// `None`).
    pub(super) fn new(
        me: DeviceInfo,
        store: Arc<Mutex<Store>>,
        tls: Option<TlsAcceptor>,
    ) -> Arc<Self> {
        let https = me.protocol == "https";
        HTTPS_ONLY.store(https, Ordering::Release);
        if !https && !NO_TLS_LOGGED.swap(true, Ordering::AcqRel) {
            log::error(
                "LOCALSEND",
                "no usable certificate: receiving stays off (transfers need HTTPS); sending still works",
            );
        }
        Arc::new(Self {
            json: serde_json::to_string(&me).unwrap_or_else(|_| "{}".to_owned()),
            me,
            store,
            tls: Mutex::new(tls),
        })
    }

    fn acceptor(&self) -> Option<TlsAcceptor> {
        let mut tls = self.tls.lock().unwrap_or_else(PoisonError::into_inner);
        if tls.is_none() {
            *tls = acceptor(&cert::load_or_create()?);
        }
        tls.clone()
    }
}

/// The TLS acceptor serving `cert`, or `None` (logged) when the certificate is unusable.
pub(super) fn acceptor(cert: &cert::Cert) -> Option<TlsAcceptor> {
    Identity::from_pkcs12(&cert.pfx, cert::password())
        .and_then(TlsAcceptor::new)
        .map_err(|e| log::info("LOCALSEND", &format!("tls identity failed: {e}")))
        .ok()
}

/// Serves `listener` (non-blocking) until `stop`.
pub(super) fn run(listener: &TcpListener, server: &Arc<Server>, stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, peer)) => spawn(stream, peer, server),
            Err(e) => {
                if e.kind() != io::ErrorKind::WouldBlock {
                    log::info("LOCALSEND", &format!("accept failed: {e}"));
                }
                thread::sleep(ACCEPT_PAUSE);
            }
        }
    }
}

/// Serves one connection on its own thread; one over the caps is closed (503 when the server is full).
fn spawn(mut stream: TcpStream, peer: SocketAddr, server: &Arc<Server>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(IDLE));
    let _ = stream.set_write_timeout(Some(IDLE));
    let pass = match GATE.enter(peer.ip()) {
        Ok(pass) => pass,
        Err(Refused::Full) => {
            let _ = stream.write_all(&response(503, "{}"));
            return;
        }
        Err(Refused::PeerFull) => return,
    };
    let server = Arc::clone(server);
    let spawned = thread::Builder::new()
        .name("vnotch-localsend-conn".to_owned())
        .spawn(move || serve(stream, peer, &server, pass));
    if let Err(e) = spawned {
        log::info("LOCALSEND", &format!("connection thread failed: {e}"));
    }
}

/// Serves `stream` while `_pass` holds its place.
fn serve(stream: TcpStream, peer: SocketAddr, server: &Server, _pass: Pass<'static>) {
    let mut first = [0u8; 1];
    if !matches!(stream.peek(&mut first), Ok(1) if first[0] == TLS_HANDSHAKE) {
        answer_on(&mut { stream }, peer, false, server);
        return;
    }
    let Some(acceptor) = server.acceptor() else {
        return;
    };
    let socket = Socket {
        tcp: stream,
        until: Some(Instant::now() + HANDSHAKE_FOR),
    };
    match acceptor.accept(socket) {
        Ok(mut stream) => {
            stream.get_mut().until = None;
            let _ = stream.get_ref().tcp.set_read_timeout(Some(IDLE));
            answer_on(&mut Tls(stream), peer, true, server);
        }
        Err(e) => log::info("LOCALSEND", &format!("tls handshake failed: {e}")),
    }
}

/// The socket under a TLS connection: until the handshake is done, every read ends by `until`.
#[derive(Debug)]
struct Socket {
    tcp: TcpStream,
    until: Option<Instant>,
}

impl Read for Socket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(until) = self.until {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.tcp
                .set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        }
        self.tcp.read(buf)
    }
}

impl Write for Socket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.tcp.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

/// A TLS connection as the receive engine reads it.
struct Tls(TlsStream<Socket>);

impl Read for Tls {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Tls {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Conn for Tls {
    fn idle(&mut self, timeout: Duration) {
        let _ = self.0.get_ref().tcp.set_read_timeout(Some(timeout));
    }

    // Read through TLS without blocking, so a close alert counts as an end; a peek at the socket would see the
    // alert as data. Any byte it takes comes after the request, which nothing else reads.
    fn closed(&mut self) -> bool {
        if self.0.get_ref().tcp.set_nonblocking(true).is_err() {
            return false;
        }
        let mut past = [0u8; 64];
        let gone = match self.0.read(&mut past) {
            Ok(n) => n == 0,
            Err(e) => !matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ),
        };
        let _ = self.0.get_ref().tcp.set_nonblocking(false);
        gone
    }
}

/// Answers the one request on `conn`.
fn answer_on<S: Conn>(conn: &mut S, peer: SocketAddr, tls: bool, server: &Server) {
    let head = read_request(&mut Deadline::new(conn, HEAD_FOR));
    let req = match head {
        Ok(req) => req,
        Err(code) => return send_all(conn, &response(code, "{}")),
    };
    let Some(mut req) = RECEIVER.serve(conn, Peer { ip: peer.ip(), tls }, req) else {
        return;
    };
    let reply = route(conn, &mut req, peer, server).unwrap_or_else(|code| response(code, "{}"));
    send_all(conn, &reply);
}

fn send_all<S: Write>(conn: &mut S, bytes: &[u8]) {
    let _ = conn.write_all(bytes);
    let _ = conn.flush();
}

/// Answers a request that is not a transfer. `Err` carries the status to answer with.
fn route<S: Conn>(
    conn: &mut S,
    req: &mut Request,
    peer: SocketAddr,
    server: &Server,
) -> Result<Vec<u8>, u16> {
    match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/api/localsend/v2/register") => {
            let body = req
                .body(&mut Deadline::new(conn, SMALL_BODY_FOR))
                .read_all(SMALL_BODY)?;
            let info: DeviceInfo = serde_json::from_slice(&body).map_err(|_| 400_u16)?;
            let SocketAddr::V4(peer) = peer else {
                return Err(400);
            };
            if !info.fingerprint.is_empty() {
                lock(&server.store).upsert(&info, *peer.ip());
            }
            Ok(response(200, &server.json))
        }
        ("GET", "/") => Ok(pair(peer, server)),
        ("GET", "/api/localsend/v2/info") => Ok(response(200, &server.json)),
        _ => Err(404),
    }
}

/// The page a phone opens from the QR code. Its request teaches this PC the phone's hardware address, which a campus
/// access point that drops broadcasts keeps it from learning, so registering back now works where a scan does not.
fn pair(peer: SocketAddr, server: &Server) -> Vec<u8> {
    let ok = match peer {
        SocketAddr::V4(peer) => scan::register_with(*peer.ip(), &server.me, &server.store),
        SocketAddr::V6(_) => false,
    };
    log::info(
        "LOCALSEND",
        &format!(
            "pair from {}: {}",
            peer.ip(),
            if ok { "ok" } else { "failed" }
        ),
    );
    let alias = server
        .me
        .alias
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let (title, hint) = if ok {
        (
            tr("localsend.pairOk").replace("{0}", &alias),
            tr("localsend.pairOkHint"),
        )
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

/// Passes the user's answer to the receive engine; a stopped session's sender is told on its own thread.
pub(super) fn answer(id: u64, answer: Answer) {
    match answer {
        Answer::Accept => RECEIVER.answer(id, true),
        Answer::Decline => RECEIVER.answer(id, false),
        Answer::Stop => {
            if let Some(stopped) = RECEIVER.stop(id) {
                tell(stopped);
            }
        }
    }
}

/// Ends a transfer whose sender went quiet, or any while receiving is off; called by the keeper.
pub(super) fn tick() {
    RECEIVER.tick();
}

/// Tells the sender of `stopped` that this PC stopped its session (LocalSend's `cancel`, sent the other way).
fn tell(stopped: Stopped) {
    let spawned = thread::Builder::new()
        .name("vnotch-localsend-tell".to_owned())
        .spawn(move || {
            let cert = if stopped.https { cert::load() } else { None };
            let Ok(client) = send::client(cert.as_ref(), Some(TELL_TIMEOUT)) else {
                return;
            };
            let scheme = if stopped.https { "https" } else { "http" };
            let port = if stopped.port == 0 {
                super::PORT
            } else {
                stopped.port
            };
            // The session id is this PC's own hex token: nothing to escape.
            let url = format!(
                "{scheme}://{}:{port}/api/localsend/v2/cancel?sessionId={}",
                stopped.ip, stopped.session
            );
            let sent = client.post(url).send();
            if let Err(e) = sent {
                log::info(
                    "LOCALSEND",
                    &format!(
                        "telling {} of the stop failed: {}",
                        stopped.ip,
                        e.without_url()
                    ),
                );
            }
        });
    if let Err(e) = spawned {
        log::info("LOCALSEND", &format!("tell thread failed: {e}"));
    }
}

/// The receive engine's view of the app: applied settings, the hub, the disk.
struct AppHost;

impl Host for AppHost {
    fn settings(&self) -> Settings {
        let s = crate::settings_ui::live::baseline();
        // The offer is answered on the LocalSend tab: with it hidden only an auto-accepting PC can take one.
        let answerable = s.localsend_auto_accept
            || crate::settings_ui::live::visible_nav_tabs(&s)
                .split(',')
                .any(|tab| tab.trim().eq_ignore_ascii_case("LocalSend"));
        Settings {
            // Transfers are HTTPS only: a server without a usable certificate takes none.
            enabled: s.clipboard_localsend
                && s.localsend_receive
                && answerable
                && HTTPS_ONLY.load(Ordering::Acquire),
            auto_accept: s.localsend_auto_accept,
            pin: s.localsend_pin.clone(),
            dir: save_dir(&s.localsend_save_dir),
        }
    }

    fn free_space(&self, dir: &Path) -> Option<u64> {
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0u64;
        // SAFETY: `wide` is a NUL-terminated path that outlives the call; the two other outputs may be null.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &raw mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(free)
    }

    fn offered(&self, offer: &OfferView) -> bool {
        hub().offered(offer)
    }

    fn progress(&self, id: u64, percent: u8, done: usize) {
        hub().progressed(id, percent, done);
    }

    fn ended(&self, id: u64, end: End) {
        hub().ended(id, end);
    }

    fn remote_cancel(&self, ip: IpAddr, _: &str) {
        hub().remote_cancel(ip);
    }

    fn https_only(&self) -> bool {
        HTTPS_ONLY.load(Ordering::Acquire)
    }

    fn mark_downloaded(&self, file: &Path) {
        let mut stream = file.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        if let Err(e) = std::fs::write(&stream, "[ZoneTransfer]\r\nZoneId=3\r\n") {
            log::info("LOCALSEND", &format!("could not mark a received file: {e}"));
        }
    }
}

/// The folder received files go to: the one the user set (when it is a full path), else Downloads.
fn save_dir(setting: &str) -> Option<PathBuf> {
    let typed = PathBuf::from(setting.trim());
    if typed.is_absolute() {
        return Some(typed);
    }
    vnotch_rust::sys::setup_fs::get_known_folder_path(&FOLDERID_Downloads)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("Downloads"))
        })
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::net::Ipv4Addr;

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
        let server = Server::new(me, Arc::clone(&store), None);
        let worker = {
            let stop = Arc::clone(&stop);
            thread::spawn(move || run(&listener, &server, &stop))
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
        let info = request(
            port,
            "GET /api/localsend/v2/info?fingerprint=x HTTP/1.1\r\n\r\n",
        );
        assert!(info.contains(r#""fingerprint":"me""#), "{info}");
        let page = request(port, "GET /?x=1 HTTP/1.1\r\n\r\n");
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert!(page.contains("text/html"), "{page}");
        let missing = request(port, "GET /x HTTP/1.1\r\n\r\n");
        assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");
        stop.store(true, Ordering::Release);
        worker.join().expect("server thread ends");
    }

    #[test]
    fn a_slow_connection_does_not_hold_up_the_next() {
        let (port, _, stop, worker) = serve_loopback();
        let mut slow = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        slow.write_all(b"GET /api/localsend/v2/info HTTP/1.1\r\n")
            .expect("half a head");
        let info = request(port, "GET /api/localsend/v2/info HTTP/1.1\r\n\r\n");
        assert!(info.starts_with("HTTP/1.1 200"), "{info}");
        drop(slow);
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
