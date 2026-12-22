//! The one upload session this PC runs for a sending device, after LocalSend's own server: `prepare-upload` claims
//! the single slot and waits for the user, `upload` streams one accepted file to disk, `cancel` ends it. The slot is
//! bound to the sender's address and each file to a random token.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::name::{self, Reserved};
use super::wire::{Body, Conn, Deadline, Length, Request, response};
use super::{
    End, Host, NAMES_SHOWN, NO_SPACE, OfferView, SAVE_DIR_FAILED, SAVE_FAILED, STALLED, Settings,
};

/// Largest `prepare-upload` body: it grows with the number of files and carries a message inline.
const PREPARE_MAX: usize = 8 * 1024 * 1024;
/// `prepare-upload` bytes all connections together may hold in memory at once.
const METADATA_MAX: usize = 16 * 1024 * 1024;
/// Most files one offer may carry.
const FILES_MAX: usize = 5000;
/// Longest file name an offer may give, in characters.
const NAME_MAX: usize = 1024;
/// How long a whole `prepare-upload` body may take to arrive.
const PREPARE_FOR: Duration = Duration::from_secs(60);
/// How long a refused request's body is read for.
const DRAIN_FOR: Duration = Duration::from_secs(30);
/// How long an offer waits for the user's answer.
const ASK_FOR: Duration = Duration::from_secs(120);
/// How often a waiting offer checks that its sender is still connected.
const PROBE_EVERY: Duration = Duration::from_millis(500);
/// How long an accepted session may go without upload bytes.
const IDLE_FOR: Duration = Duration::from_secs(120);
/// How long an upload body may pause.
const BODY_IDLE: Duration = Duration::from_secs(30);
/// Wrong PINs one address may give before it gets 429.
const PIN_TRIES: u32 = 3;
/// Wrong PINs all addresses together may give per [`PIN_FORGET`] before every try gets 429.
const PIN_BUDGET: u32 = 30;
/// When wrong PINs are forgotten.
const PIN_FORGET: Duration = Duration::from_secs(300);
/// How long an address is ignored after the user declined its offer or it offered too often.
const MUTE_FOR: Duration = Duration::from_secs(60);
/// Offers one address may make per [`OFFER_WINDOW`] before it is muted.
const OFFER_BURST: u32 = 5;
const OFFER_WINDOW: Duration = Duration::from_secs(60);
/// Addresses each per-address table remembers; the oldest entry goes first.
const PEERS_MAX: usize = 256;
/// Uploads one file may start; a checksum mismatch below this lets the sender try again.
const ATTEMPTS: u8 = 3;
const WRITE_BUFFER: usize = 512 * 1024;
const CHUNK: usize = 64 * 1024;
/// How much of a refused request's body is read first, so the sender hears the answer instead of a reset.
const DRAIN: u64 = 64 * 1024;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct SenderInfo {
    alias: String,
    device_type: Option<String>,
    port: u16,
    protocol: String,
}

#[derive(Deserialize)]
struct Prepare {
    #[serde(default)]
    info: SenderInfo,
    files: BTreeMap<String, FileOffer>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct FileOffer {
    file_name: String,
    size: u64,
    #[serde(default)]
    file_type: String,
    #[serde(default, alias = "hash")]
    sha256: Option<String>,
    #[serde(default)]
    preview: Option<String>,
    #[serde(default)]
    metadata: Option<Metadata>,
}

#[derive(Deserialize, Clone, Default)]
struct Metadata {
    #[serde(default)]
    modified: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Status {
    Pending,
    InProgress,
    Finished,
    Failed,
}

struct Entry {
    id: String,
    offer: FileOffer,
    token: String,
    status: Status,
    attempts: u8,
    saved: Option<PathBuf>,
}

/// An offer waiting for the user.
struct Pending {
    id: u64,
    ip: IpAddr,
    answer: Option<bool>,
    cancelled: bool,
}

/// An accepted offer whose files are being uploaded.
struct Active {
    id: u64,
    session: String,
    ip: IpAddr,
    port: u16,
    https: bool,
    dir: PathBuf,
    /// Sorted by id.
    files: Vec<Entry>,
    total: u64,
    received: u64,
    /// Files saved so far.
    done: usize,
    /// Files saved or given up so far.
    settled: usize,
    heard: Instant,
    shown: (u8, usize),
    stop: Arc<AtomicBool>,
}

enum Slot {
    Pending(Pending),
    Active(Active),
}

/// Per-address counts and the time each started or ends.
type Peers = HashMap<IpAddr, (u32, Instant)>;

#[derive(Default)]
struct State {
    slot: Option<Slot>,
    /// Wrong PINs per address and when the last one came.
    strikes: Peers,
    /// Wrong PINs from everyone and when the first of this window came.
    wrong: Option<(u32, Instant)>,
    /// Addresses whose offers are refused unseen, and until when.
    muted: Peers,
    /// Offers per address and when the first of this window came.
    offers: Peers,
}

/// A session the user stopped: where to tell its sender.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped {
    /// The sender's address.
    pub ip: IpAddr,
    /// The port it announced.
    pub port: u16,
    /// Whether it speaks HTTPS.
    pub https: bool,
    /// The session id this PC gave it.
    pub session: String,
}

/// Who a request came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peer {
    /// The sender's address.
    pub ip: IpAddr,
    /// Whether the request arrived over TLS.
    pub tls: bool,
}

enum Route {
    Prepare,
    Upload,
    Cancel,
}

/// One file upload in flight.
struct Job {
    id: u64,
    file: String,
    offer: FileOffer,
    dir: PathBuf,
    stop: Arc<AtomicBool>,
}

enum Outcome {
    Saved(PathBuf),
    Failed,
    Mismatch,
    Stopped,
}

/// `prepare-upload` bytes counted against [`METADATA_MAX`] while they live.
struct Held<'a> {
    count: &'a AtomicUsize,
    bytes: usize,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.count.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

type Clock = Box<dyn Fn() -> Instant + Send + Sync>;

/// The receive side of one server: the session slot, the PIN strikes, the muted senders and the [`Host`] it reports
/// to.
pub struct Receiver<H> {
    host: H,
    state: Mutex<State>,
    wake: Condvar,
    next: AtomicU64,
    metadata: AtomicUsize,
    clock: Clock,
}

impl<H: Host> Receiver<H> {
    /// A receiver with nothing going on.
    pub fn new(host: H) -> Self {
        Self::with_clock(host, Instant::now)
    }

    /// A receiver whose PIN, mute and offer limits run on `clock`.
    pub fn with_clock(host: H, clock: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        Self {
            host,
            state: Mutex::default(),
            wake: Condvar::new(),
            next: AtomicU64::new(1),
            metadata: AtomicUsize::new(0),
            clock: Box::new(clock),
        }
    }

    /// The host it reports to.
    pub const fn host(&self) -> &H {
        &self.host
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> Instant {
        (self.clock)()
    }

    /// Answers `req` on `conn` when it is `prepare-upload`, `upload` or `cancel`; any other request comes back.
    /// While the host announces HTTPS, these arrive over TLS or are refused (a plain one is a downgrade).
    pub fn serve<S: Conn>(&self, conn: &mut S, peer: Peer, mut req: Request) -> Option<Request> {
        let route = match (req.method.as_str(), req.path.as_str()) {
            ("POST", "/api/localsend/v2/prepare-upload") => Route::Prepare,
            ("POST", "/api/localsend/v2/upload") => Route::Upload,
            ("POST", "/api/localsend/v2/cancel") => Route::Cancel,
            _ => return Some(req),
        };
        let (code, body, opened) = if !peer.tls && self.host.https_only() {
            drain(conn, &mut req);
            (403, String::new(), None)
        } else {
            match route {
                Route::Prepare => match self.prepare(conn, peer.ip, &mut req) {
                    Ok((id, json)) => (200, json, Some(id)),
                    Err(code) => (code, String::new(), None),
                },
                Route::Upload => (self.upload(conn, peer.ip, &mut req), String::new(), None),
                Route::Cancel => (self.cancel(peer.ip, &req), String::new(), None),
            }
        };
        let body = if body.is_empty() && code != 200 {
            "{}".to_owned()
        } else {
            body
        };
        let sent = conn
            .write_all(&response(code, &body))
            .and_then(|()| conn.flush());
        if sent.is_err()
            && let Some(id) = opened
        {
            // The sender left before it heard the tokens: no upload will come.
            self.abandon(id);
        }
        None
    }

    /// The user's answer to the offer `id`, the one the user saw; nothing happens when another offer holds the slot
    /// by now. A declined sender's offers are refused unseen for a while.
    pub fn answer(&self, id: u64, accept: bool) {
        let now = self.now();
        let mut st = self.lock();
        let Some(Slot::Pending(p)) = st.slot.as_mut() else {
            return;
        };
        if p.id != id {
            return;
        }
        p.answer = Some(accept);
        let ip = p.ip;
        if !accept {
            st.mute(ip, now);
        }
        self.wake.notify_all();
    }

    /// The user stops the offer or session `id` (the one the user saw); the uploads in flight are abandoned. Returns
    /// where to tell the sender of a stopped session.
    pub fn stop(&self, id: u64) -> Option<Stopped> {
        let mut st = self.lock();
        match st.slot.as_mut() {
            Some(Slot::Pending(p)) if p.id == id => {
                p.answer = Some(false);
                self.wake.notify_all();
                None
            }
            Some(Slot::Active(a)) if a.id == id => {
                a.stop.store(true, Ordering::Release);
                let Some(Slot::Active(a)) = st.slot.take() else {
                    return None;
                };
                Some(Stopped {
                    ip: a.ip,
                    port: a.port,
                    https: a.https,
                    session: a.session,
                })
            }
            _ => None,
        }
    }

    /// Call now and then: ends a session whose sender went quiet for longer than allowed, and while receiving is off
    /// (the setting, or no way left to answer), withdraws the waiting offer and ends the running session.
    pub fn tick(&self) {
        let enabled = self.host.settings().enabled;
        let ended = {
            let mut st = self.lock();
            match st.slot.as_mut() {
                Some(Slot::Pending(p)) if !enabled => {
                    p.answer = Some(false);
                    self.wake.notify_all();
                    None
                }
                Some(Slot::Active(a)) if !enabled || a.heard.elapsed() >= IDLE_FOR => {
                    a.stop.store(true, Ordering::Release);
                    let end_with = if enabled { Some(STALLED) } else { None };
                    match st.slot.take() {
                        Some(Slot::Active(a)) => Some((a, end_with)),
                        _ => None,
                    }
                }
                _ => None,
            }
        };
        if let Some((a, end_with)) = ended {
            let id = a.id;
            self.host
                .ended(id, end_with.map_or(End::Cancelled, |key| a.end(key)));
        }
    }

    /// `prepare-upload`: the session id and file tokens as JSON, or the status to answer with (204 included).
    fn prepare<S: Conn>(
        &self,
        conn: &mut S,
        ip: IpAddr,
        req: &mut Request,
    ) -> Result<(u64, String), u16> {
        // Everything that can refuse the offer unread does so first: its body is the costly part.
        let admitted = self
            .admit(ip, req.param("pin"))
            .and_then(|settings| Ok((settings, self.hold(req.length).ok_or(503_u16)?)));
        let (settings, _held) = match admitted {
            Ok(admitted) => admitted,
            Err(code) => {
                drain(conn, req);
                return Err(code);
            }
        };
        let prepare = parse(
            &req.body(&mut Deadline::new(conn, PREPARE_FOR))
                .read_all(PREPARE_MAX)?,
        )?;
        let message = message_text(&prepare.files);
        let id = self.claim(ip)?;
        let view = view(
            id,
            &prepare,
            message.clone(),
            message.is_some() || !settings.auto_accept,
        );
        if !self.host.offered(&view) {
            self.clear(id);
            return Err(409);
        }
        if view.asking {
            self.wait(conn, id, view.until)?;
        }
        if let Some(text) = message {
            self.clear(id);
            self.lock().refund_offer(ip);
            self.host.ended(id, End::Message(text));
            return Err(204);
        }
        self.open(id, prepare, settings.dir)
    }

    /// Whether an offer from `ip` with `pin` may be read at all: receiving is on, the sender is not muted, the PIN
    /// fits and the slot is free. Counts the offer against the sender's burst. The settings, or the status to refuse
    /// with.
    fn admit(&self, ip: IpAddr, pin: Option<&str>) -> Result<Settings, u16> {
        let settings = self.host.settings();
        if !settings.enabled {
            return Err(403);
        }
        self.tick();
        let now = self.now();
        let mut st = self.lock();
        if st.muted(ip, now) {
            return Err(403);
        }
        if !settings.pin.is_empty() {
            st.check_pin(pin.map(|pin| same(pin, &settings.pin)), ip, now)?;
        }
        if st.slot.is_some() {
            return Err(409);
        }
        if st.count_offer(ip, now) {
            return Err(403);
        }
        Ok(settings)
    }

    /// Counts a `prepare-upload` body of `length` against [`METADATA_MAX`]; `None` when it does not fit now.
    fn hold(&self, length: Length) -> Option<Held<'_>> {
        let bytes = match length {
            Length::Fixed(len) => usize::try_from(len).map_or(PREPARE_MAX, |n| n.min(PREPARE_MAX)),
            Length::Chunked => PREPARE_MAX,
        };
        self.metadata
            .try_update(Ordering::AcqRel, Ordering::Acquire, |held| {
                held.checked_add(bytes).filter(|&sum| sum <= METADATA_MAX)
            })
            .ok()?;
        Some(Held {
            count: &self.metadata,
            bytes,
        })
    }

    /// Takes the slot for an offer from `ip`; 409 while another offer or session holds it.
    fn claim(&self, ip: IpAddr) -> Result<u64, u16> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut st = self.lock();
        if st.slot.is_some() {
            return Err(409);
        }
        st.slot = Some(Slot::Pending(Pending {
            id,
            ip,
            answer: None,
            cancelled: false,
        }));
        Ok(id)
    }

    /// Frees the slot of the waiting offer `id`.
    fn clear(&self, id: u64) {
        take_pending(&mut self.lock(), id);
    }

    /// Waits for the answer to offer `id` while its sender stays connected; anything but an accept ends it (reported)
    /// with 403.
    fn wait<S: Conn>(&self, conn: &mut S, id: u64, until: Instant) -> Result<(), u16> {
        let mut st = self.lock();
        let end = loop {
            let accepted = match answered(&st, id) {
                Ok(accepted) => accepted,
                Err(end) => break end,
            };
            let left = until
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero());
            if !accepted && left.is_none() {
                break End::TimedOut;
            }
            // Stock senders stop a waiting offer by closing the request, without a `cancel`.
            drop(st);
            let gone = conn.closed();
            st = self.lock();
            if gone {
                break End::Cancelled;
            }
            if accepted {
                return Ok(());
            }
            let wait = left.map_or(PROBE_EVERY, |left| left.min(PROBE_EVERY));
            st = self
                .wake
                .wait_timeout(st, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        };
        take_pending(&mut st, id);
        drop(st);
        self.host.ended(id, end);
        Err(403)
    }

    /// Turns the accepted offer `id` into a session: the save folder works and has room, each file gets a token.
    /// An offer stopped or cancelled meanwhile ends there (403) and frees the slot.
    fn open(&self, id: u64, prepare: Prepare, dir: Option<PathBuf>) -> Result<(u64, String), u16> {
        let total = total(&prepare.files);
        let dir = self.ready(id, dir, total)?;
        let (Some(session), Some(files)) = (token(), entries(prepare.files)) else {
            return Err(self.fail(id, SAVE_FAILED));
        };
        let json = session_json(&session, &files);
        let mut st = self.lock();
        let ip = match opening(take_pending(&mut st, id).as_ref()) {
            Ok(ip) => ip,
            Err(end) => {
                drop(st);
                self.host.ended(id, end);
                return Err(403);
            }
        };
        st.refund_offer(ip);
        st.slot = Some(Slot::Active(Active {
            id,
            session,
            ip,
            port: prepare.info.port,
            https: prepare.info.protocol != "http",
            dir,
            files,
            total,
            received: 0,
            done: 0,
            settled: 0,
            heard: Instant::now(),
            shown: (0, 0),
            stop: Arc::default(),
        }));
        Ok((id, json))
    }

    /// The save folder for offer `id` when it takes `total` bytes; else the offer fails (reported) with 500.
    fn ready(&self, id: u64, dir: Option<PathBuf>, total: u64) -> Result<PathBuf, u16> {
        let Some(dir) = dir.filter(|d| writable(d)) else {
            return Err(self.fail(id, SAVE_DIR_FAILED));
        };
        if self.host.free_space(&dir).is_some_and(|free| free < total) {
            return Err(self.fail(id, NO_SPACE));
        }
        Ok(dir)
    }

    /// Ends the waiting offer `id` with `key`; the status to answer, 500.
    fn fail(&self, id: u64, key: &'static str) -> u16 {
        self.clear(id);
        self.host.ended(id, End::Failed(key));
        500
    }

    /// Ends session `id` because its sender is gone.
    fn abandon(&self, id: u64) {
        let gone = {
            let mut st = self.lock();
            match &st.slot {
                Some(Slot::Active(a)) if a.id == id => st.slot.take(),
                _ => None,
            }
        };
        if let Some(Slot::Active(a)) = gone {
            a.stop.store(true, Ordering::Release);
            self.host.ended(id, End::Cancelled);
        }
    }

    /// `upload`: streams one accepted file to disk.
    fn upload<S: Conn>(&self, conn: &mut S, ip: IpAddr, req: &mut Request) -> u16 {
        let job = match self.start(ip, req) {
            Ok(job) => job,
            Err(code) => {
                drain(conn, req);
                return code;
            }
        };
        conn.idle(BODY_IDLE);
        let (outcome, counted) = self.save(&job, req.body(conn));
        let code = match &outcome {
            Outcome::Saved(_) => 200,
            Outcome::Mismatch => 422,
            Outcome::Failed => 500,
            Outcome::Stopped => 403,
        };
        self.finish(&job, outcome, counted);
        code
    }

    /// Marks the file in progress when the session, address, file and token of `req` all match and the file still
    /// waits; else 400 (a parameter is missing) or 403.
    fn start(&self, ip: IpAddr, req: &Request) -> Result<Job, u16> {
        let (Some(session), Some(file), Some(token)) = (
            req.param("sessionId"),
            req.param("fileId"),
            req.param("token"),
        ) else {
            return Err(400);
        };
        let mut st = self.lock();
        let Some(Slot::Active(a)) = st
            .slot
            .as_mut()
            .filter(|s| matches!(s, Slot::Active(a) if a.session == session && a.ip == ip))
        else {
            return Err(403);
        };
        let at = a
            .files
            .binary_search_by(|e| e.id.as_str().cmp(file))
            .map_err(|_| 403_u16)?;
        let entry = &mut a.files[at];
        if !same(token, &entry.token) || entry.status != Status::Pending {
            return Err(403);
        }
        entry.status = Status::InProgress;
        entry.attempts += 1;
        Ok(Job {
            id: a.id,
            file: entry.id.clone(),
            offer: entry.offer.clone(),
            dir: a.dir.clone(),
            stop: Arc::clone(&a.stop),
        })
    }

    /// Writes the body to a reserved file and moves it in place when it is whole; also the bytes it counted.
    fn save<S: Read>(&self, job: &Job, body: Body<'_, S>) -> (Outcome, u64) {
        let Ok(reserved) = name::reserve(&job.dir, &job.offer.file_name) else {
            return (Outcome::Failed, 0);
        };
        let counted = match self.write(job, body, &reserved) {
            Ok(counted) => counted,
            Err((outcome, counted)) => {
                reserved.discard();
                return (outcome, counted);
            }
        };
        if let Some(time) = modified(&job.offer) {
            let _ = reserved.file.set_modified(time);
        }
        let written = reserved.close();
        // Its streams move with it, so the file is marked before anyone can see it.
        self.host.mark_downloaded(&written.part);
        // Published under the lock: a stop lands either before it (nothing appears) or after it (the file stays).
        let published = {
            let st = self.lock();
            let live = !job.stop.load(Ordering::Acquire)
                && matches!(&st.slot, Some(Slot::Active(a)) if a.id == job.id);
            live.then(|| written.publish())
        };
        match published {
            Some(true) => (Outcome::Saved(written.path), counted),
            Some(false) => (Outcome::Failed, counted),
            None => {
                written.discard();
                (Outcome::Stopped, counted)
            }
        }
    }

    /// Copies the body into the `.part`, checking its size and checksum; the bytes it counted either way.
    fn write<S: Read>(
        &self,
        job: &Job,
        mut body: Body<'_, S>,
        to: &Reserved,
    ) -> Result<u64, (Outcome, u64)> {
        let mut hasher = job.offer.sha256.as_ref().map(|_| Sha256::new());
        let mut out = BufWriter::with_capacity(WRITE_BUFFER, &to.file);
        let mut buf = vec![0u8; CHUNK];
        let mut counted = 0u64;
        loop {
            if job.stop.load(Ordering::Acquire) {
                return Err((Outcome::Stopped, counted));
            }
            let n = body
                .read(&mut buf)
                .map_err(|_| (Outcome::Failed, counted))?;
            if n == 0 {
                break;
            }
            counted += n as u64;
            if counted > job.offer.size {
                return Err((Outcome::Failed, counted));
            }
            if let Some(h) = hasher.as_mut() {
                h.update(&buf[..n]);
            }
            out.write_all(&buf[..n])
                .map_err(|_| (Outcome::Failed, counted))?;
            self.received(job.id, n as u64);
        }
        if out.flush().is_err() || counted != job.offer.size {
            return Err((Outcome::Failed, counted));
        }
        if mismatch(hasher, job.offer.sha256.as_deref()) {
            return Err((Outcome::Mismatch, counted));
        }
        Ok(counted)
    }

    /// Counts `n` bytes into session `id` and reports the progress when it moved.
    fn received(&self, id: u64, n: u64) {
        let moved = {
            let mut st = self.lock();
            match st.slot.as_mut() {
                Some(Slot::Active(a)) if a.id == id => {
                    a.received += n;
                    a.heard = Instant::now();
                    a.progress()
                }
                _ => None,
            }
        };
        if let Some((percent, done)) = moved {
            self.host.progress(id, percent, done);
        }
    }

    /// Records the upload's outcome; ends the session once every file is finished or failed.
    fn finish(&self, job: &Job, outcome: Outcome, counted: u64) {
        let (moved, ended) = {
            let mut st = self.lock();
            let Some(Slot::Active(a)) = st
                .slot
                .as_mut()
                .filter(|s| matches!(s, Slot::Active(a) if a.id == job.id))
            else {
                return;
            };
            a.settle(&job.file, outcome, counted);
            if a.settled == a.files.len() {
                let Some(Slot::Active(a)) = st.slot.take() else {
                    return;
                };
                (None, Some(a.end(SAVE_FAILED)))
            } else {
                (a.progress(), None)
            }
        };
        if let Some((percent, done)) = moved {
            self.host.progress(job.id, percent, done);
        }
        if let Some(end) = ended {
            self.host.ended(job.id, end);
        }
    }

    /// `cancel`: the sender stops its waiting offer (no session id yet) or its session; a session id that is not
    /// ours is one this PC is sending in.
    fn cancel(&self, ip: IpAddr, req: &Request) -> u16 {
        let session = req.param("sessionId");
        let mut st = self.lock();
        match st.slot.as_mut() {
            Some(Slot::Pending(p)) if p.ip == ip && session.is_none() => {
                p.cancelled = true;
                self.wake.notify_all();
            }
            Some(Slot::Active(a)) if a.ip == ip && session == Some(a.session.as_str()) => {
                a.stop.store(true, Ordering::Release);
                let id = a.id;
                st.slot = None;
                drop(st);
                self.host.ended(id, End::Cancelled);
            }
            _ => {
                drop(st);
                if let Some(session) = session {
                    self.host.remote_cancel(ip, session);
                }
            }
        }
        200
    }
}

impl State {
    /// Whether offers from `ip` are refused unseen at `now`.
    fn muted(&mut self, ip: IpAddr, now: Instant) -> bool {
        self.muted.retain(|_, (_, until)| *until > now);
        self.muted.contains_key(&ip)
    }

    /// Refuses offers from `ip` for [`MUTE_FOR`].
    fn mute(&mut self, ip: IpAddr, now: Instant) {
        remember(&mut self.muted, ip, (0, now + MUTE_FOR));
    }

    /// Counts an offer from `ip`; past [`OFFER_BURST`] in one window the address is muted (true). An accepted offer
    /// is counted back by [`Self::refund_offer`].
    fn count_offer(&mut self, ip: IpAddr, now: Instant) -> bool {
        self.offers
            .retain(|_, (_, start)| now.saturating_duration_since(*start) < OFFER_WINDOW);
        let (count, start) = self.offers.get(&ip).copied().unwrap_or((0, now));
        remember(&mut self.offers, ip, (count + 1, start));
        let over = count + 1 > OFFER_BURST;
        if over {
            self.mute(ip, now);
        }
        over
    }

    /// Gives back the count of an offer from `ip` that was accepted: only offers that ask the user for nothing worth
    /// it (cancelled, declined, expired) should add up to a mute.
    fn refund_offer(&mut self, ip: IpAddr) {
        if let Some((count, _)) = self.offers.get_mut(&ip) {
            *count = count.saturating_sub(1);
        }
    }

    /// Counts a PIN try from `ip`: `right` whether the PIN it gave fits, `None` when it gave none. 401 when missing
    /// or wrong, 429 once `ip` gave [`PIN_TRIES`] wrong ones or everyone together [`PIN_BUDGET`].
    fn check_pin(&mut self, right: Option<bool>, ip: IpAddr, now: Instant) -> Result<(), u16> {
        self.strikes
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < PIN_FORGET);
        if self
            .wrong
            .is_some_and(|(_, start)| now.saturating_duration_since(start) >= PIN_FORGET)
        {
            self.wrong = None;
        }
        if self.wrong.is_some_and(|(count, _)| count >= PIN_BUDGET)
            || self
                .strikes
                .get(&ip)
                .is_some_and(|(count, _)| *count >= PIN_TRIES)
        {
            return Err(429);
        }
        match right {
            Some(true) => {
                self.strikes.remove(&ip);
                Ok(())
            }
            Some(false) => {
                let count = self.strikes.get(&ip).map_or(0, |(count, _)| *count);
                remember(&mut self.strikes, ip, (count + 1, now));
                let (count, start) = self.wrong.unwrap_or((0, now));
                self.wrong = Some((count + 1, start));
                Err(401)
            }
            None => Err(401),
        }
    }
}

impl Active {
    /// The progress to report when it differs from what was reported last.
    fn progress(&mut self) -> Option<(u8, usize)> {
        let now = (percent(self.received, self.total), self.done);
        (now != self.shown).then(|| {
            self.shown = now;
            now
        })
    }

    /// The final status of file `id` after an upload; a failed try gives back the bytes it counted.
    fn settle(&mut self, id: &str, outcome: Outcome, counted: u64) {
        let Some(entry) = self
            .files
            .binary_search_by(|e| e.id.as_str().cmp(id))
            .ok()
            .map(|at| &mut self.files[at])
            .filter(|e| e.status == Status::InProgress)
        else {
            return;
        };
        match outcome {
            Outcome::Saved(path) => {
                entry.saved = Some(path);
                entry.status = Status::Finished;
                self.done += 1;
                self.settled += 1;
                return;
            }
            Outcome::Mismatch if entry.attempts < ATTEMPTS => entry.status = Status::Pending,
            Outcome::Mismatch | Outcome::Failed | Outcome::Stopped => {
                entry.status = Status::Failed;
                self.settled += 1;
            }
        }
        self.received = self.received.saturating_sub(counted);
    }

    /// How the session ended: the saved files, or `key` when none was saved.
    fn end(self, key: &'static str) -> End {
        let files: Vec<PathBuf> = self.files.iter().filter_map(|e| e.saved.clone()).collect();
        if files.is_empty() {
            return End::Failed(key);
        }
        End::Saved {
            failed: self.files.len() - files.len(),
            dir: self.dir,
            files,
        }
    }
}

/// A `prepare-upload` body, within the caps on files and name lengths; else 400 or 413.
fn parse(body: &[u8]) -> Result<Prepare, u16> {
    let prepare: Prepare = serde_json::from_slice(body).map_err(|_| 400_u16)?;
    let names_fit = prepare
        .files
        .values()
        .all(|f| f.file_name.chars().nth(NAME_MAX).is_none());
    if prepare.files.is_empty() || !names_fit {
        return Err(400);
    }
    if prepare.files.len() > FILES_MAX {
        return Err(413);
    }
    Ok(prepare)
}

/// Reads and drops a little of a refused request's body, within [`DRAIN_FOR`].
fn drain<S: Conn>(conn: &mut S, req: &mut Request) {
    req.body(&mut Deadline::new(conn, DRAIN_FOR)).skip(DRAIN);
}

/// Whether the waiting offer `id` is accepted (true) or still unanswered; how it ended when it is over.
fn answered(st: &State, id: u64) -> Result<bool, End> {
    match &st.slot {
        Some(Slot::Pending(p)) if p.id == id => match (p.cancelled, p.answer) {
            (true, _) => Err(End::Cancelled),
            (false, Some(false)) => Err(End::Declined),
            (false, answer) => Ok(answer == Some(true)),
        },
        _ => Err(End::Cancelled),
    }
}

/// The sender's address of the offer about to open, or how it ended: stopped by the user (declined), cancelled by
/// the sender, or gone.
fn opening(pending: Option<&Pending>) -> Result<IpAddr, End> {
    match pending {
        Some(&Pending {
            ip,
            answer: Some(true) | None,
            cancelled: false,
            ..
        }) => Ok(ip),
        Some(&Pending {
            cancelled: false, ..
        }) => Err(End::Declined),
        _ => Err(End::Cancelled),
    }
}

/// Takes the waiting offer `id` out of the slot, freeing it.
fn take_pending(st: &mut State, id: u64) -> Option<Pending> {
    if !matches!(&st.slot, Some(Slot::Pending(p)) if p.id == id) {
        return None;
    }
    match st.slot.take() {
        Some(Slot::Pending(p)) => Some(p),
        _ => None,
    }
}

/// Records `value` for `ip`, dropping the entry with the oldest time first when the table is full.
fn remember(table: &mut Peers, ip: IpAddr, value: (u32, Instant)) {
    if table.len() >= PEERS_MAX
        && !table.contains_key(&ip)
        && let Some(oldest) = table
            .iter()
            .min_by_key(|(_, (_, at))| *at)
            .map(|(ip, _)| *ip)
    {
        table.remove(&oldest);
    }
    table.insert(ip, value);
}

/// The text of a message offer: one text file carrying a preview (upstream `isMessageRequestOf`).
fn message_text(files: &BTreeMap<String, FileOffer>) -> Option<String> {
    let mut all = files.values();
    match (all.next(), all.next()) {
        (Some(file), None) if file.file_type == "text" || file.file_type.starts_with("text/") => {
            file.preview.clone()
        }
        _ => None,
    }
}

fn view(id: u64, prepare: &Prepare, text: Option<String>, asking: bool) -> OfferView {
    let message = text.is_some();
    OfferView {
        id,
        alias: prepare.info.alias.clone(),
        device_type: prepare.info.device_type.clone(),
        files: if message { 0 } else { prepare.files.len() },
        bytes: total(&prepare.files),
        names: if message {
            Vec::new()
        } else {
            prepare
                .files
                .values()
                .take(NAMES_SHOWN)
                .map(|f| f.file_name.clone())
                .collect()
        },
        text,
        asking,
        until: Instant::now() + ASK_FOR,
    }
}

/// The answer to an accepted `prepare-upload`: the session id and each file's token.
fn session_json(session: &str, files: &[Entry]) -> String {
    let tokens: BTreeMap<&str, &str> = files
        .iter()
        .map(|e| (e.id.as_str(), e.token.as_str()))
        .collect();
    serde_json::json!({ "sessionId": session, "files": tokens }).to_string()
}

/// The offered files' total size.
fn total(files: &BTreeMap<String, FileOffer>) -> u64 {
    files.values().map(|f| f.size).fold(0, u64::saturating_add)
}

/// Whether the bytes hashed into `hasher` miss the checksum `want` the sender gave.
fn mismatch(hasher: Option<Sha256>, want: Option<&str>) -> bool {
    match (hasher, want) {
        (Some(h), Some(want)) => !hex(&h.finalize()).eq_ignore_ascii_case(want.trim()),
        _ => false,
    }
}

/// One entry per offered file, in id order (the map's), each with its token.
fn entries(files: BTreeMap<String, FileOffer>) -> Option<Vec<Entry>> {
    files
        .into_iter()
        .map(|(id, offer)| {
            Some(Entry {
                id,
                offer,
                token: token()?,
                status: Status::Pending,
                attempts: 0,
                saved: None,
            })
        })
        .collect()
}

/// Whether `dir` exists (made when missing) and takes a new file.
fn writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let Some(probe) = token().map(|t| dir.join(format!(".vnotch-{t}.tmp"))) else {
        return false;
    };
    let made = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok();
    let _ = fs::remove_file(&probe);
    made
}

/// 128 random bits in hex.
fn token() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// Compares the two strings' hashes byte by byte, so timing reveals neither a prefix nor the length.
fn same(given: &str, expected: &str) -> bool {
    let (a, b) = (Sha256::digest(given), Sha256::digest(expected));
    a.iter()
        .zip(b.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

fn percent(received: u64, total: u64) -> u8 {
    u8::try_from(received.saturating_mul(100) / total.max(1)).map_or(100, |p| p.min(100))
}

/// The file's modified time the sender gave, as RFC 3339.
fn modified(offer: &FileOffer) -> Option<SystemTime> {
    let text = offer.metadata.as_ref()?.modified.as_deref()?;
    text.parse::<jiff::Timestamp>().ok().map(SystemTime::from)
}

#[cfg(test)]
mod tests;
