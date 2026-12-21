//! The one upload session this PC runs for a sending device, after LocalSend's own server: `prepare-upload` claims
//! the single slot and waits for the user, `upload` streams one accepted file to disk, `cancel` ends it. The slot is
//! bound to the sender's address and each file to a random token.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::name::{self, Reserved};
use super::wire::{Body, Conn, Request, response};
use super::{End, Host, NAMES_SHOWN, NO_SPACE, OfferView, SAVE_DIR_FAILED, SAVE_FAILED, STALLED};

/// Largest `prepare-upload` body: it grows with the number of files and carries a message inline.
const PREPARE_MAX: usize = 8 * 1024 * 1024;
/// How long an offer waits for the user's answer.
const ASK_FOR: Duration = Duration::from_secs(120);
/// How long an accepted session may go without upload bytes.
const IDLE_FOR: Duration = Duration::from_secs(120);
/// How long an upload body may pause.
const BODY_IDLE: Duration = Duration::from_secs(30);
/// Wrong PINs one address may give before it gets 429.
const PIN_TRIES: u32 = 3;
/// When an address's wrong PINs are forgotten.
const PIN_FORGET: Duration = Duration::from_secs(300);
/// Uploads one file may start; a checksum mismatch below this lets the sender try again.
const ATTEMPTS: u8 = 3;
const WRITE_BUFFER: usize = 512 * 1024;
const CHUNK: usize = 64 * 1024;
/// How much of a refused request's body is read first, so the sender hears the answer instead of a reset.
const DRAIN: u64 = 1024 * 1024;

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
    files: Vec<Entry>,
    total: u64,
    received: u64,
    heard: Instant,
    shown: (u8, usize),
    stop: Arc<AtomicBool>,
}

enum Slot {
    Pending(Pending),
    Active(Active),
}

#[derive(Default)]
struct State {
    slot: Option<Slot>,
    strikes: HashMap<IpAddr, (u32, Instant)>,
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

/// The receive side of one server: the session slot, the PIN strikes and the [`Host`] it reports to.
pub struct Receiver<H> {
    host: H,
    state: Mutex<State>,
    wake: Condvar,
    next: AtomicU64,
}

impl<H: Host> Receiver<H> {
    /// A receiver with nothing going on.
    pub fn new(host: H) -> Self {
        Self {
            host,
            state: Mutex::default(),
            wake: Condvar::new(),
            next: AtomicU64::new(1),
        }
    }

    /// The host it reports to.
    pub const fn host(&self) -> &H {
        &self.host
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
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
            req.body(conn).skip(DRAIN);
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

    /// The user's answer to the offer that waits for one.
    pub fn answer(&self, accept: bool) {
        if let Some(Slot::Pending(p)) = self.lock().slot.as_mut() {
            p.answer = Some(accept);
            self.wake.notify_all();
        }
    }

    /// The user stops the running session (or declines the waiting offer); the uploads in flight are abandoned.
    /// Returns where to tell the sender of a stopped session.
    pub fn stop(&self) -> Option<Stopped> {
        let mut st = self.lock();
        if let Some(Slot::Pending(p)) = st.slot.as_mut() {
            p.answer = Some(false);
            self.wake.notify_all();
            return None;
        }
        let Some(Slot::Active(a)) = st.slot.take() else {
            return None;
        };
        a.stop.store(true, Ordering::Release);
        Some(Stopped {
            ip: a.ip,
            port: a.port,
            https: a.https,
            session: a.session,
        })
    }

    /// Ends a session whose sender went quiet for longer than allowed; call now and then.
    pub fn tick(&self) {
        let expired = {
            let mut st = self.lock();
            match &st.slot {
                Some(Slot::Active(a)) if a.heard.elapsed() >= IDLE_FOR => st.slot.take(),
                _ => None,
            }
        };
        if let Some(Slot::Active(a)) = expired {
            a.stop.store(true, Ordering::Release);
            self.host.ended(a.id, a.end(STALLED));
        }
    }

    /// `prepare-upload`: the session id and file tokens as JSON, or the status to answer with (204 included).
    fn prepare<S: Conn>(
        &self,
        conn: &mut S,
        ip: IpAddr,
        req: &mut Request,
    ) -> Result<(u64, String), u16> {
        let body = req.body(conn).read_all(PREPARE_MAX)?;
        let settings = self.host.settings();
        if !settings.enabled {
            return Err(403);
        }
        self.check_pin(&settings.pin, req.param("pin"), ip)?;
        let prepare: Prepare = serde_json::from_slice(&body).map_err(|_| 400_u16)?;
        if prepare.files.is_empty() {
            return Err(400);
        }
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
            self.wait(id, view.until)?;
        }
        if let Some(text) = message {
            self.clear(id);
            self.host.ended(id, End::Message(text));
            return Err(204);
        }
        self.open(id, prepare, settings.dir)
    }

    fn check_pin(&self, required: &str, given: Option<&str>, ip: IpAddr) -> Result<(), u16> {
        if required.is_empty() {
            return Ok(());
        }
        let mut st = self.lock();
        st.strikes.retain(|_, (_, at)| at.elapsed() < PIN_FORGET);
        if st
            .strikes
            .get(&ip)
            .is_some_and(|(count, _)| *count >= PIN_TRIES)
        {
            return Err(429);
        }
        match given {
            Some(pin) if same(pin, required) => {
                st.strikes.remove(&ip);
                Ok(())
            }
            Some(_) => {
                let strikes = st.strikes.entry(ip).or_insert((0, Instant::now()));
                *strikes = (strikes.0 + 1, Instant::now());
                Err(401)
            }
            None => Err(401),
        }
    }

    /// Takes the slot for an offer from `ip`; 409 while another offer or session holds it.
    fn claim(&self, ip: IpAddr) -> Result<u64, u16> {
        self.tick();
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
        let mut st = self.lock();
        if matches!(&st.slot, Some(Slot::Pending(p)) if p.id == id) {
            st.slot = None;
        }
    }

    /// Waits for the answer to offer `id`; anything but an accept ends it (reported) with 403.
    fn wait(&self, id: u64, until: Instant) -> Result<(), u16> {
        let mut st = self.lock();
        let end = loop {
            let Some(Slot::Pending(p)) = st
                .slot
                .as_ref()
                .filter(|s| matches!(s, Slot::Pending(p) if p.id == id))
            else {
                break End::Cancelled;
            };
            match (p.cancelled, p.answer) {
                (true, _) => break End::Cancelled,
                (false, Some(true)) => return Ok(()),
                (false, Some(false)) => break End::Declined,
                (false, None) => {}
            }
            let Some(left) = until
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
            else {
                break End::TimedOut;
            };
            st = self
                .wake
                .wait_timeout(st, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        };
        if matches!(&st.slot, Some(Slot::Pending(p)) if p.id == id) {
            st.slot = None;
        }
        drop(st);
        self.host.ended(id, end);
        Err(403)
    }

    /// Turns the accepted offer `id` into a session: the save folder works and has room, each file gets a token.
    fn open(&self, id: u64, prepare: Prepare, dir: Option<PathBuf>) -> Result<(u64, String), u16> {
        let total = total(&prepare.files);
        let dir = self.ready(id, dir, total)?;
        let (Some(session), Some(files)) = (token(), entries(prepare.files)) else {
            return Err(self.fail(id, SAVE_FAILED));
        };
        let json = session_json(&session, &files);
        let mut st = self.lock();
        let Some(Slot::Pending(Pending { ip, .. })) = st
            .slot
            .as_ref()
            .filter(|s| matches!(s, Slot::Pending(p) if p.id == id && !p.cancelled))
        else {
            drop(st);
            self.host.ended(id, End::Cancelled);
            return Err(403);
        };
        let ip = *ip;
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
                req.body(conn).skip(DRAIN);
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
        let entry = a.files.iter_mut().find(|e| e.id == file).ok_or(403_u16)?;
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
        let Reserved { path, part, file } = reserved;
        drop(file);
        if fs::rename(&part, &path).is_err() {
            let _ = fs::remove_file(&part);
            let _ = fs::remove_file(&path);
            return (Outcome::Failed, counted);
        }
        (Outcome::Saved(path), counted)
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
            if a.files
                .iter()
                .all(|e| matches!(e.status, Status::Finished | Status::Failed))
            {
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

impl Active {
    /// The progress to report when it differs from what was reported last.
    fn progress(&mut self) -> Option<(u8, usize)> {
        let done = self
            .files
            .iter()
            .filter(|e| e.status == Status::Finished)
            .count();
        let now = (percent(self.received, self.total), done);
        (now != self.shown).then(|| {
            self.shown = now;
            now
        })
    }

    /// The final status of file `id` after an upload; a failed try gives back the bytes it counted.
    fn settle(&mut self, id: &str, outcome: Outcome, counted: u64) {
        let Some(entry) = self
            .files
            .iter_mut()
            .find(|e| e.id == id && e.status == Status::InProgress)
        else {
            return;
        };
        match outcome {
            Outcome::Saved(path) => {
                entry.saved = Some(path);
                entry.status = Status::Finished;
                return;
            }
            Outcome::Mismatch if entry.attempts < ATTEMPTS => entry.status = Status::Pending,
            Outcome::Mismatch | Outcome::Failed | Outcome::Stopped => entry.status = Status::Failed,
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

/// Compares every byte, so timing does not reveal a prefix.
fn same(given: &str, expected: &str) -> bool {
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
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
