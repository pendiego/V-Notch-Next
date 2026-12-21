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
use std::time::{Duration, Instant};

use reqwest::Url;
use reqwest::blocking::{Body, Client};

use super::cert;
use super::dto::{FileDto, PrepareResponse, PrepareUpload};
use super::{DeviceInfo, Item, Phone};
use crate::log;

const FAILED: &str = "clipboard.sendFailed";
/// The `i18n` key when the device blocks further PIN tries for a while.
const PIN_LOCKED: &str = "localsend.pinLocked";
/// The internal reason of a stopped send; never shown.
const CANCELLED: &str = "cancelled";
/// The internal reason of a send the device wants a PIN for; never shown.
const PIN: &str = "pin";
/// How long the phone's user has to accept.
const ACCEPT_TIMEOUT: Duration = Duration::from_secs(180);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How often a send waiting for the phone checks for a cancel.
const CANCEL_POLL: Duration = Duration::from_millis(100);
/// How long an upload may move no byte before the send fails.
const STALL_FOR: Duration = Duration::from_secs(60);
/// How long telling the device that the session is over may take.
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);
/// Largest text sent inline as a message (upstream `maxMessagePreviewBytes`); longer text goes as a `.txt` file.
const MESSAGE_MAX: usize = 16 * 1024;

/// What a send reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Uploaded share of the accepted files, in percent; sent when it changes.
    Progress(u8),
    /// Everything accepted was sent (or the phone took a text message).
    Done,
    /// The device asked for a PIN (none was given, or the one given was wrong); nothing was sent.
    PinNeeded,
    /// The `i18n` key of why it stopped.
    Failed(&'static str),
    /// Stopped on request.
    Cancelled,
}

/// One send: to whom, what, as whom, and the PIN the user typed for it.
#[derive(Debug, Clone)]
pub struct Order {
    /// The device.
    pub target: Phone,
    /// What to send.
    pub items: Vec<Item>,
    /// This PC as the device sees it.
    pub me: DeviceInfo,
    /// The device's PIN, once it asked for one.
    pub pin: Option<String>,
}

/// Sends `order` on its own thread; setting `cancelled` stops it.
pub fn spawn(order: Order, cancelled: Arc<AtomicBool>) -> Receiver<Event> {
    let (tx, rx) = mpsc::channel();
    let fallback = tx.clone();
    let spawned = thread::Builder::new()
        .name("vnotch-localsend-send".to_owned())
        .spawn(move || run(&order, &cancelled, &tx));
    if let Err(e) = spawned {
        log::error("LOCALSEND", &format!("send thread failed: {e}"));
        let _ = fallback.send(Event::Failed(FAILED));
    }
    rx
}

fn run(order: &Order, cancelled: &Arc<AtomicBool>, tx: &Sender<Event>) {
    let event = match send(order, tx, cancelled) {
        Ok(()) => Event::Done,
        Err(CANCELLED) => Event::Cancelled,
        Err(PIN) => Event::PinNeeded,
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
            Err(e) => log::error(
                "LOCALSEND",
                &format!("client certificate unusable: {}", chain(&e)),
            ),
        }
    }
    builder.build().map_err(|e| failed("client", e))
}

/// The client for `order`'s device, its API base URL, and the order as this PC signs it (with the certificate's
/// fingerprint when the device speaks HTTPS).
fn connect(order: &Order) -> Result<(Client, String, Order), &'static str> {
    let target = &order.target;
    let cert = if target.https {
        cert::load_or_create()
    } else {
        None
    };
    let me = DeviceInfo {
        fingerprint: cert
            .as_ref()
            .map_or_else(|| order.me.fingerprint.clone(), |c| c.fingerprint.clone()),
        ..order.me.clone()
    };
    let client = client(cert.as_ref(), None)?;
    let scheme = if target.https { "https" } else { "http" };
    let base = format!("{scheme}://{}:{}/api/localsend/v2", target.ip, target.port);
    Ok((
        client,
        base,
        Order {
            me,
            ..order.clone()
        },
    ))
}

fn send(
    order: &Order,
    tx: &Sender<Event>,
    cancelled: &Arc<AtomicBool>,
) -> Result<(), &'static str> {
    let (client, base, order) = connect(order)?;
    let Some(session) = prepare(&client, &base, &order, cancelled)? else {
        return Ok(());
    };
    let total: u64 = order
        .items
        .iter()
        .enumerate()
        .filter(|(i, _)| session.files.contains_key(&i.to_string()))
        .map(|(_, item)| item_size(item))
        .sum();
    let sent = Arc::new(AtomicU64::new(0));
    for (i, item) in order.items.iter().enumerate() {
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
        if stopped || upload(&client, url(&base, "upload", &ids), item.clone(), counting).is_err() {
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
        let _ = client.post(url).timeout(CANCEL_TIMEOUT).send();
    }
}

/// `{base}/{path}?pairs`, or `None` (logged) when `base` is not a URL.
fn url(base: &str, path: &str, pairs: &[(&str, &str)]) -> Option<Url> {
    let mut url = Url::parse(&format!("{base}/{path}"))
        .map_err(|e| log::error("LOCALSEND", &format!("{path} url: {e}")))
        .ok()?;
    if !pairs.is_empty() {
        url.query_pairs_mut().extend_pairs(pairs);
    }
    Some(url)
}

/// `prepare-upload` (with the PIN when there is one); `None` when the phone took everything at once (a text
/// message, 204).
fn prepare(
    client: &Client,
    base: &str,
    order: &Order,
    cancel: &Arc<AtomicBool>,
) -> Result<Option<PrepareResponse>, &'static str> {
    let pin = order.pin.as_deref().map(|p| ("pin", p));
    let target = url(base, "prepare-upload", pin.as_slice()).ok_or(FAILED)?;
    let body = prepare_body(order);
    // The request blocks until the phone's user answers; it runs apart so a cancel returns at once. If the phone
    // accepts after that, the request's thread ends the session it opened.
    let (tx, rx) = mpsc::channel();
    let (client, base, flag) = (client.clone(), base.to_owned(), Arc::clone(cancel));
    thread::Builder::new()
        .name("vnotch-localsend-prepare".to_owned())
        .spawn(move || {
            let answer = prepare_request(&client, target, &body);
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

/// The `prepare-upload` body: this PC and one entry per item, keyed by its index.
fn prepare_body(order: &Order) -> PrepareUpload {
    let count = order.items.len();
    let files = order
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| (i.to_string(), file_dto(i.to_string(), item, count)))
        .collect::<BTreeMap<_, _>>();
    PrepareUpload {
        info: order.me.clone(),
        files,
    }
}

/// The blocking `prepare-upload` request; `None` when the phone took everything at once (a text message, 204).
fn prepare_request(
    client: &Client,
    url: Url,
    body: &PrepareUpload,
) -> Result<Option<PrepareResponse>, &'static str> {
    let reply = client
        .post(url)
        .timeout(ACCEPT_TIMEOUT)
        .json(body)
        .send()
        .map_err(|e| failed("prepare-upload", e))?;
    match reply.status().as_u16() {
        200 => reply
            .json::<PrepareResponse>()
            .map(Some)
            .map_err(|e| failed("prepare-upload answer", e)),
        204 => Ok(None),
        401 => Err(PIN),
        403 => Err("clipboard.sendRejected"),
        409 => Err("clipboard.sendBusy"),
        429 => Err(PIN_LOCKED),
        code => {
            log::error("LOCALSEND", &format!("prepare-upload answered {code}"));
            Err(FAILED)
        }
    }
}

/// Uploads one item through `counting`, which reports the progress as the body is read. Fails once the send is
/// cancelled or no byte moved for [`STALL_FOR`]; the request runs apart so a device that stops reading cannot hold
/// the send.
fn upload(client: &Client, url: Option<Url>, item: Item, counting: Counting<()>) -> Result<(), ()> {
    let url = url.ok_or(())?;
    let (sent, cancel) = (Arc::clone(&counting.sent), Arc::clone(&counting.cancel));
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
    let request = client.post(url).body(body);
    let (tx, rx) = mpsc::channel();
    // shortcut: a request whose device stopped reading is left to its thread until the socket gives up; blocking
    // reqwest cannot abort it from here. Async I/O would end it at once.
    thread::Builder::new()
        .name("vnotch-localsend-upload".to_owned())
        .spawn(move || {
            let _ = tx.send(answered(request.send()));
        })
        .map_err(|e| log::error("LOCALSEND", &format!("upload thread failed: {e}")))?;
    watch(&rx, &sent, &cancel)
}

/// Waits for the upload's answer on `rx`; fails at a cancel or once `sent` stood still for [`STALL_FOR`].
fn watch(rx: &Receiver<Result<(), ()>>, sent: &AtomicU64, cancel: &AtomicBool) -> Result<(), ()> {
    let (mut moved, mut at) = (sent.load(Ordering::Relaxed), Instant::now());
    loop {
        match rx.recv_timeout(CANCEL_POLL) {
            Ok(result) => return result,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(()),
            Err(mpsc::RecvTimeoutError::Timeout) if cancel.load(Ordering::Acquire) => {
                return Err(());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let now = sent.load(Ordering::Relaxed);
                if now != moved {
                    (moved, at) = (now, Instant::now());
                } else if at.elapsed() >= STALL_FOR {
                    log::error(
                        "LOCALSEND",
                        "upload stalled: the device stopped taking data",
                    );
                    return Err(());
                }
            }
        }
    }
}

/// Whether an upload request was answered 200; the reason is logged otherwise.
fn answered(reply: reqwest::Result<reqwest::blocking::Response>) -> Result<(), ()> {
    let reply = reply.map_err(|e| {
        log::error("LOCALSEND", &format!("upload: {}", chain(&e.without_url())));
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
    fn start(
        sent: &Arc<AtomicU64>,
        total: u64,
        tx: &Sender<Event>,
        cancel: &Arc<AtomicBool>,
    ) -> Self {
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
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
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

/// Logs `e` without its URL, which can carry the device's PIN or a session token.
fn failed(what: &str, e: reqwest::Error) -> &'static str {
    log::error("LOCALSEND", &format!("{what}: {}", chain(&e.without_url())));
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

/// The file entry of `item`, one of `count`. A lone short text carries itself as the preview, which is what makes
/// the phone show it as a message; longer text goes as a plain `.txt` file, as LocalSend does.
fn file_dto(id: String, item: &Item, count: usize) -> FileDto {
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
            preview: (count == 1 && text.len() <= MESSAGE_MAX).then(|| text.clone()),
        },
    }
}

/// The MIME type of a file name; LocalSend sorts files by its prefix (image, video, text, PDF, APK, other).
fn mime(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .map_or_else(String::new, |e| e.to_string_lossy().to_ascii_lowercase());
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "pdf" => "application/pdf",
        "apk" => "application/vnd.android.package-archive",
        "zip" => "application/zip",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests;
