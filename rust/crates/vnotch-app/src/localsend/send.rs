//! One send to a phone: `prepare-upload` (the phone asks its user to accept), then one `upload` per accepted file,
//! reported as [`Event`]s on a channel.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use reqwest::Url;
use reqwest::blocking::{Body, Client};

use super::cert;
use super::dto::{FileDto, PrepareResponse, PrepareUpload};
use super::{DeviceInfo, Item, Phone};
use crate::log;

const FAILED: &str = "clipboard.sendFailed";
/// The internal reason of a stopped send; never shown.
const CANCELLED: &str = "cancelled";
/// How long the phone's user has to accept.
const ACCEPT_TIMEOUT: Duration = Duration::from_secs(180);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How often a send waiting for the phone checks for a cancel.
const CANCEL_POLL: Duration = Duration::from_millis(100);

/// What a send reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Uploaded share of the accepted files, in percent; sent when it changes.
    Progress(u8),
    /// Everything accepted was sent (or the phone took a text message).
    Done,
    /// The `i18n` key of why it stopped.
    Failed(&'static str),
    /// Stopped on request.
    Cancelled,
}

/// Sends `items` to `target` on its own thread; setting `cancelled` stops it.
pub fn spawn(
    target: Phone,
    items: Vec<Item>,
    me: DeviceInfo,
    cancelled: Arc<AtomicBool>,
) -> Receiver<Event> {
    let (tx, rx) = mpsc::channel();
    let fallback = tx.clone();
    let spawned = thread::Builder::new()
        .name("vnotch-localsend-send".to_owned())
        .spawn(move || run(&target, items, &me, &cancelled, &tx));
    if let Err(e) = spawned {
        log::error("LOCALSEND", &format!("send thread failed: {e}"));
        let _ = fallback.send(Event::Failed(FAILED));
    }
    rx
}

fn run(
    target: &Phone,
    items: Vec<Item>,
    me: &DeviceInfo,
    cancelled: &Arc<AtomicBool>,
    tx: &Sender<Event>,
) {
    let event = match send(target, items, me, tx, cancelled) {
        Ok(()) => Event::Done,
        Err(CANCELLED) => Event::Cancelled,
        Err(key) => Event::Failed(key),
    };
    let _ = tx.send(event);
}

/// The HTTP(S) client: no proxy on the LAN; `timeout` bounds each request (a send has none: large files take long).
pub(super) fn client(
    cert: Option<&cert::Cert>,
    timeout: Option<Duration>,
) -> Result<Client, &'static str> {
    // shortcut: the phone's self-signed certificate is accepted without pinning its SHA-256 to the fingerprint; no
    // protection against a MITM on the LAN. Pin it once devices are remembered.
    let mut builder = Client::builder()
        .no_proxy()
        .tls_danger_accept_invalid_certs(true)
        .tls_danger_accept_invalid_hostnames(true)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(timeout)
        // LocalSend never redirects; reqwest would resend our register and prepare-upload JSON on a 307 to a host
        // the user did not pick.
        .redirect(reqwest::redirect::Policy::none());
    // Phones refuse an HTTPS handshake without a client certificate (see `cert`).
    if let Some(cert) = cert {
        match reqwest::Identity::from_pkcs12_der(&cert.pfx, cert::password()) {
            Ok(identity) => builder = builder.identity(identity),
            Err(e) => log::error("LOCALSEND", &format!("client certificate unusable: {}", chain(&e))),
        }
    }
    builder.build().map_err(|e| failed("client", &e))
}

fn send(
    target: &Phone,
    items: Vec<Item>,
    me: &DeviceInfo,
    tx: &Sender<Event>,
    cancelled: &Arc<AtomicBool>,
) -> Result<(), &'static str> {
    let cert = if target.https { cert::load_or_create() } else { None };
    let me = &DeviceInfo {
        fingerprint: cert.as_ref().map_or_else(|| me.fingerprint.clone(), |c| c.fingerprint.clone()),
        ..me.clone()
    };
    let client = client(cert.as_ref(), None)?;
    let scheme = if target.https { "https" } else { "http" };
    let base = format!("{scheme}://{}:{}/api/localsend/v2", target.ip, target.port);
    let Some(session) = prepare(&client, &base, &items, me, cancelled)? else {
        return Ok(());
    };
    let total: u64 = items
        .iter()
        .enumerate()
        .filter(|(i, _)| session.files.contains_key(&i.to_string()))
        .map(|(_, item)| item_size(item))
        .sum();
    let sent = Arc::new(AtomicU64::new(0));
    for (i, item) in items.into_iter().enumerate() {
        let id = i.to_string();
        let Some(token) = session.files.get(&id) else {
            continue;
        };
        let counting = Counting::start(&sent, total, tx, cancelled);
        let ids = [
            ("sessionId", session.session_id.as_str()),
            ("fileId", &id),
            ("token", token),
        ];
        let stopped = cancelled.load(Ordering::Acquire);
        if stopped || upload(&client, url(&base, "upload", &ids), item, counting).is_err() {
            cancel(&client, &base, &session.session_id);
            // A cancel mid-upload surfaces as a failed read.
            let stopped = stopped || cancelled.load(Ordering::Acquire);
            return Err(if stopped { CANCELLED } else { FAILED });
        }
    }
    Ok(())
}

/// Tells the phone the session is over; its answer does not matter.
fn cancel(client: &Client, base: &str, session: &str) {
    if let Some(url) = url(base, "cancel", &[("sessionId", session)]) {
        let _ = client.post(url).send();
    }
}

/// `{base}/{path}?pairs`, or `None` (logged) when `base` is not a URL.
fn url(base: &str, path: &str, pairs: &[(&str, &str)]) -> Option<Url> {
    let mut url = Url::parse(&format!("{base}/{path}"))
        .map_err(|e| log::error("LOCALSEND", &format!("{path} url: {e}")))
        .ok()?;
    url.query_pairs_mut().extend_pairs(pairs);
    Some(url)
}

/// `prepare-upload`; `None` when the phone took everything at once (a text message, 204).
fn prepare(
    client: &Client,
    base: &str,
    items: &[Item],
    me: &DeviceInfo,
    cancel: &Arc<AtomicBool>,
) -> Result<Option<PrepareResponse>, &'static str> {
    let files = items
        .iter()
        .enumerate()
        .map(|(i, item)| (i.to_string(), file_dto(i.to_string(), item)))
        .collect::<BTreeMap<_, _>>();
    let body = PrepareUpload {
        info: me.clone(),
        files,
    };
    // The request blocks until the phone's user answers; it runs apart so a cancel returns at once. If the phone
    // accepts after that, the request's thread ends the session it opened.
    let (tx, rx) = mpsc::channel();
    let (client, base, flag) = (client.clone(), base.to_owned(), Arc::clone(cancel));
    thread::Builder::new()
        .name("vnotch-localsend-prepare".to_owned())
        .spawn(move || {
            let answer = prepare_request(&client, &base, &body);
            if let Ok(Some(session)) = &answer
                && flag.load(Ordering::Acquire)
            {
                self::cancel(&client, &base, &session.session_id);
            }
            let _ = tx.send(answer);
        })
        .map_err(|e| {
            log::error("LOCALSEND", &format!("prepare thread failed: {e}"));
            FAILED
        })?;
    loop {
        match rx.recv_timeout(CANCEL_POLL) {
            Ok(answer) => return answer,
            Err(mpsc::RecvTimeoutError::Timeout) if cancel.load(Ordering::Acquire) => {
                return Err(CANCELLED);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(FAILED),
        }
    }
}

/// The blocking `prepare-upload` request; `None` when the phone took everything at once (a text message, 204).
fn prepare_request(
    client: &Client,
    base: &str,
    body: &PrepareUpload,
) -> Result<Option<PrepareResponse>, &'static str> {
    let reply = client
        .post(format!("{base}/prepare-upload"))
        .timeout(ACCEPT_TIMEOUT)
        .json(body)
        .send()
        .map_err(|e| failed("prepare-upload", &e))?;
    match reply.status().as_u16() {
        200 => reply
            .json::<PrepareResponse>()
            .map(Some)
            .map_err(|e| failed("prepare-upload answer", &e)),
        204 => Ok(None),
        401 => Err("clipboard.sendPin"),
        403 => Err("clipboard.sendRejected"),
        409 => Err("clipboard.sendBusy"),
        code => {
            log::error("LOCALSEND", &format!("prepare-upload answered {code}"));
            Err(FAILED)
        }
    }
}

/// Uploads one item through `counting`, which reports the progress as the body is read.
fn upload(client: &Client, url: Option<Url>, item: Item, counting: Counting<()>) -> Result<(), ()> {
    let url = url.ok_or(())?;
    let body = match item {
        Item::File { path, size, .. } => {
            let file = File::open(&path).map_err(|e| {
                log::error("LOCALSEND", &format!("open {}: {e}", path.display()));
            })?;
            Body::sized(counting.over(file), size)
        }
        Item::Text(text) => {
            let len = text.len() as u64;
            Body::sized(counting.over(Cursor::new(text.into_bytes())), len)
        }
    };
    let reply = client.post(url).body(body).send().map_err(|e| {
        log::error("LOCALSEND", &format!("upload: {}", chain(&e)));
    })?;
    if reply.status().as_u16() != 200 {
        log::error("LOCALSEND", &format!("upload answered {}", reply.status()));
        return Err(());
    }
    Ok(())
}

/// A body reader that adds what it reads to the bytes sent and reports the share when its percent changes.
struct Counting<R> {
    inner: R,
    sent: Arc<AtomicU64>,
    total: u64,
    last: u8,
    tx: Sender<Event>,
    cancel: Arc<AtomicBool>,
}

impl Counting<()> {
    /// A counter of the `total` bytes to send that carries on from what `sent` holds; reading stops once `cancel` is set.
    fn start(sent: &Arc<AtomicU64>, total: u64, tx: &Sender<Event>, cancel: &Arc<AtomicBool>) -> Self {
        Self {
            inner: (),
            last: percent(sent.load(Ordering::Relaxed), total),
            sent: Arc::clone(sent),
            total,
            tx: tx.clone(),
            cancel: Arc::clone(cancel),
        }
    }

    fn over<R: Read>(self, inner: R) -> Counting<R> {
        Counting {
            inner,
            sent: self.sent,
            total: self.total,
            last: self.last,
            tx: self.tx,
            cancel: self.cancel,
        }
    }
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }
        let n = self.inner.read(buf)?;
        let sent = self.sent.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
        let pct = percent(sent, self.total);
        if pct != self.last {
            self.last = pct;
            let _ = self.tx.send(Event::Progress(pct));
        }
        Ok(n)
    }
}

fn percent(sent: u64, total: u64) -> u8 {
    u8::try_from(sent.saturating_mul(100) / total.max(1)).map_or(100, |p| p.min(100))
}

fn failed(what: &str, e: &reqwest::Error) -> &'static str {
    log::error("LOCALSEND", &format!("{what}: {}", chain(e)));
    FAILED
}

/// `e` and every error under it ("error sending request" alone hides a TLS or socket cause).
fn chain(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut source = e.source();
    while let Some(inner) = source {
        text.push_str(": ");
        text.push_str(&inner.to_string());
        source = inner.source();
    }
    text
}

fn item_size(item: &Item) -> u64 {
    match item {
        Item::File { size, .. } => *size,
        Item::Text(text) => text.len() as u64,
    }
}

fn file_dto(id: String, item: &Item) -> FileDto {
    match item {
        Item::File { name, size, .. } => FileDto {
            id,
            file_type: mime(name).to_owned(),
            file_name: name.clone(),
            size: *size,
            preview: None,
        },
        Item::Text(text) => FileDto {
            id,
            file_name: "message.txt".to_owned(),
            size: text.len() as u64,
            file_type: "text/plain".to_owned(),
            preview: Some(text.clone()),
        },
    }
}

/// The MIME type LocalSend shows for a file name.
fn mime(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .map_or_else(String::new, |e| e.to_string_lossy().to_ascii_lowercase());
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" => "video/mp4",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::{Ipv4Addr, TcpListener};

    use vnotch_core::agents::http::{parse_head, read_body, read_head, response};

    use super::*;

    type Requests = thread::JoinHandle<Vec<(String, Vec<u8>)>>;

    /// A plain-HTTP phone on loopback: answers each request with the next of `answers`; yields `(path, body)` of each.
    fn receiver(answers: Vec<(u16, &'static str)>) -> (Phone, Requests) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let worker = thread::spawn(move || {
            answers
                .into_iter()
                .map(|(code, body)| {
                    let (mut stream, _) = listener.accept().expect("accept");
                    let (head, mut rest) = read_head(&mut stream).expect("head");
                    let head = parse_head(&head).expect("parse");
                    read_body(&mut stream, &mut rest, head.content_length).expect("body");
                    stream.write_all(&response(code, body)).expect("answer");
                    (head.path, rest)
                })
                .collect()
        });
        let phone = Phone {
            id: 1,
            alias: "Pixel".to_owned(),
            ip: Ipv4Addr::LOCALHOST,
            port,
            https: false,
            kind: crate::localsend::DeviceKind::Mobile,
            model: None,
        };
        (phone, worker)
    }

    fn events_of(phone: &Phone, items: Vec<Item>) -> Vec<Event> {
        let (tx, rx) = mpsc::channel();
        run(phone, items, &DeviceInfo::default(), &Arc::default(), &tx);
        rx.try_iter().collect()
    }

    #[test]
    fn a_file_is_prepared_then_uploaded_with_its_token() {
        let bytes = b"0123456789";
        let path = std::env::temp_dir().join(format!("vnotch-ls-send-{}.bin", std::process::id()));
        std::fs::write(&path, bytes).expect("write");
        let (phone, worker) = receiver(vec![
            (200, r#"{"sessionId":"s","files":{"0":"t"}}"#),
            (200, "{}"),
        ]);
        let item = Item::File {
            path: path.clone(),
            name: "photo.bin".to_owned(),
            size: 10,
        };
        let events = events_of(&phone, vec![item]);
        let requests = worker.join().expect("receiver");
        let _ = std::fs::remove_file(&path);
        let prepare: serde_json::Value = serde_json::from_slice(&requests[0].1).expect("json");
        assert_eq!(prepare["files"]["0"]["fileName"], "photo.bin");
        assert_eq!(
            requests[1].0,
            "/api/localsend/v2/upload?sessionId=s&fileId=0&token=t"
        );
        assert_eq!(requests[1].1, bytes);
        assert_eq!(
            events[events.len() - 2..],
            [Event::Progress(100), Event::Done]
        );
    }

    #[test]
    fn a_declined_send_reports_rejected() {
        let (phone, worker) = receiver(vec![(403, "{}")]);
        let events = events_of(&phone, vec![Item::Text("oi".to_owned())]);
        worker.join().expect("receiver");
        assert_eq!(events, [Event::Failed("clipboard.sendRejected")]);
    }

    #[test]
    fn a_text_message_goes_as_a_preview() {
        let (phone, worker) = receiver(vec![(204, "")]);
        let events = events_of(&phone, vec![Item::Text("oi".to_owned())]);
        let requests = worker.join().expect("receiver");
        let prepare: serde_json::Value = serde_json::from_slice(&requests[0].1).expect("json");
        assert_eq!(prepare["files"]["0"]["preview"], "oi");
        assert_eq!(prepare["files"]["0"]["fileType"], "text/plain");
        assert_eq!(events, [Event::Done]);
    }
}
