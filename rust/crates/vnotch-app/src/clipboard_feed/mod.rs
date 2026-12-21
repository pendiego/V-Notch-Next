//! Clipboard history owned by the shell: the persisted store, the capture worker that follows the
//! system clipboard, the store worker that runs every page request off the UI thread, and the
//! clipboard writes the page makes on the UI thread.

mod capture;
pub mod naming;
mod store_jobs;
#[cfg(not(windows))]
mod store_stub;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(not(windows))]
use store_stub::ClipboardStoreHost;
use vnotch_core::clipboard::model::ClipboardKind;
use vnotch_core::pill_status::shelf::Shelf;
#[cfg(windows)]
use vnotch_rust::sys::m08::store_host::ClipboardStoreHost;

use crate::clipboard_drop::{DropSink, DropState};
use crate::clipboard_paste;
use crate::clipboard_win32::{self, Payload, WriteError};
use crate::settings_ui::live;
use crate::{log, settings};
use capture::Signal;
use store_jobs::Ctx;
pub use store_jobs::{Job, LabelFailure, Prepared, Reply, ThumbKey};

/// Retries of a busy clipboard before a copy fails (`ClipboardRetry.RetryCount`).
const WRITE_RETRIES: u32 = 10;

/// Something the history did that other parts of the notch can react to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedEvent {
    /// A copy or drop was saved in the history.
    Captured(ClipboardKind),
    /// The user copied this many entries from the Clipboard page.
    Copied(usize),
}

static SUBSCRIBERS: Mutex<Vec<Sender<FeedEvent>>> = Mutex::new(Vec::new());
/// The shared state of the running feed, for the plain-text paste shortcut that works without the page.
static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

/// A channel that receives every [`FeedEvent`] from now on. Safe to call from any thread.
#[must_use]
#[allow(
    dead_code,
    reason = "public hook for the compact pill, which subscribes from its own module"
)]
pub fn subscribe() -> Receiver<FeedEvent> {
    let (tx, rx) = mpsc::channel();
    SUBSCRIBERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(tx);
    rx
}

/// Sends `event` to every live subscriber.
pub(crate) fn publish(event: FeedEvent) {
    SUBSCRIBERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|tx| tx.send(event).is_ok());
}

/// State the workers and the page share.
#[derive(Default)]
pub(crate) struct Shared {
    store: OnceLock<ClipboardStoreHost>,
    generation: AtomicU64,
    own_sequence: AtomicU32,
    writing: AtomicBool,
    unlocked: AtomicBool,
}

/// A clipboard write waiting for the clipboard to become free.
struct PendingWrite {
    prepared: Prepared,
    attempt: u32,
    due: Instant,
}

/// Handle the Clipboard page keeps for the history. Used on the UI thread only.
pub struct ClipboardFeed {
    shared: Arc<Shared>,
    root: Option<PathBuf>,
    signals: Sender<Signal>,
    jobs: Sender<Job>,
    replies: Receiver<Reply>,
    drop_state: Arc<DropState>,
    workers: Vec<JoinHandle<()>>,
    exports: RefCell<Vec<String>>,
    personal_sequence: Cell<u32>,
    pending: RefCell<Option<PendingWrite>>,
}

/// Starts the history: the store opens on its worker, then the capture worker follows copies.
#[must_use]
pub fn start() -> ClipboardFeed {
    let shared = Arc::new(Shared::default());
    let _ = SHARED.set(Arc::clone(&shared));
    clipboard_paste::track_paste_target();
    let (signals, signal_rx) = mpsc::channel();
    let (jobs, job_rx) = mpsc::channel();
    let (reply_tx, replies) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::channel::<()>();
    // A snapshot process never touches the real history: its fixtures import sample cards, and a shell that forgot
    // to point LOCALAPPDATA elsewhere would put them into the user's store.
    // shortcut: one folder per snapshot process, left in %TEMP%; sweep old ones if snapshots ever run in bulk.
    let root = if crate::slint_ui::offscreen::active() {
        Some(std::env::temp_dir().join(format!("vnotch-snapshot-clipboard-{}", std::process::id())))
    } else {
        settings::local_dir().map(|dir| dir.join("clipboard"))
    };
    let mut workers = Vec::new();
    let store = spawn_store(
        Arc::clone(&shared),
        (reply_tx.clone(), job_rx, ready_tx),
        root.clone(),
    );
    let capture = spawn_capture(Arc::clone(&shared), (reply_tx, signal_rx, ready_rx));
    for spawned in [store, capture] {
        match spawned {
            Ok(handle) => workers.push(handle),
            Err(e) => log::error("CLIPBOARD", &format!("worker thread not started: {e}")),
        }
    }
    ClipboardFeed {
        shared,
        root,
        signals,
        jobs,
        replies,
        drop_state: Arc::new(DropState::default()),
        workers,
        exports: RefCell::new(Vec::new()),
        personal_sequence: Cell::new(0),
        pending: RefCell::new(None),
    }
}

/// The store worker: opens the store, then runs the jobs the page sends.
fn spawn_store(
    shared: Arc<Shared>,
    (replies, jobs, ready): (Sender<Reply>, Receiver<Job>, Sender<()>),
    root: Option<PathBuf>,
) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("vnotch-clipboard-store".to_owned())
        .spawn(move || {
            open_store(&shared, root);
            if let Some(host) = shared.store.get() {
                keep_clipboard_exports(host);
            }
            drop(ready);
            if let Some(host) = shared.store.get() {
                let ctx = Ctx {
                    host,
                    shared: &shared,
                    replies: &replies,
                };
                store_jobs::run(&ctx, &jobs);
            }
        })
}

/// The capture worker: follows clipboard changes once the store is open.
fn spawn_capture(
    shared: Arc<Shared>,
    (replies, signals, ready): (Sender<Reply>, Receiver<Signal>, Receiver<()>),
) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("vnotch-clipboard".to_owned())
        .spawn(move || {
            let _ = ready.recv();
            if let Some(host) = shared.store.get() {
                let ctx = Ctx {
                    host,
                    shared: &shared,
                    replies: &replies,
                };
                capture::run(&ctx, &signals);
            }
        })
}

fn open_store(shared: &Shared, root: Option<PathBuf>) {
    let Some(root) = root else {
        log::error("CLIPBOARD", "LOCALAPPDATA unset; history disabled");
        return;
    };
    let policy = capture::policy_from(&live::baseline());
    match ClipboardStoreHost::open(root.clone(), policy, false, 0) {
        Ok(host) => {
            let _ = shared.store.set(host);
            shared.generation.fetch_add(1, Ordering::AcqRel);
            log::info("CLIPBOARD", &format!("store ready at {}", root.display()));
        }
        Err(e) => log::error("CLIPBOARD", &format!("store unavailable: {e}")),
    }
}

/// Keeps the exported files a previous run left on the clipboard and sweeps the rest
/// (`KeepClipboardExportsAsync`).
fn keep_clipboard_exports(host: &ClipboardStoreHost) {
    if let Some(paths) = clipboard_win32::current_files() {
        let _ = host.export_batch(2, &[], &paths);
    }
}

/// Delay before write retry `attempt` (`ClipboardRetry.DelayMilliseconds`).
fn write_delay(attempt: u32) -> Duration {
    Duration::from_millis((30u64 << attempt.min(3)).min(240))
}

impl ClipboardFeed {
    /// Whether the store has opened.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.shared.store.get().is_some()
    }

    /// Changes whenever the stored history changes; the page reloads when it moves.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Acquire)
    }

    /// Queues work for the store worker.
    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// A handle that queues work for the store worker from any thread.
    #[must_use]
    pub fn job_sender(&self) -> Sender<Job> {
        self.jobs.clone()
    }

    /// Replies of the workers since the last call, followed by the outcome of a clipboard write
    /// that became due.
    #[must_use]
    pub fn poll(&self) -> Vec<Reply> {
        let mut replies: Vec<Reply> = self.replies.try_iter().collect();
        if let Some(outcome) = self.pump_write() {
            replies.push(outcome);
        }
        replies
    }

    /// Whether Private is unlocked.
    #[must_use]
    pub fn is_unlocked(&self) -> bool {
        self.shared.unlocked.load(Ordering::Acquire)
    }

    /// Whether a Private PIN exists (`HasPersonalPasscode`).
    #[must_use]
    pub fn has_passcode(&self) -> bool {
        self.root
            .as_ref()
            .is_some_and(|root| root.join("personal-key.json").exists())
    }

    /// The drop target state the page keeps current.
    #[must_use]
    pub fn drop_state(&self) -> &DropState {
        &self.drop_state
    }

    /// The OLE drop target that feeds dropped content to this history, and dropped files to `shelf` while it is open.
    #[must_use]
    pub fn drop_sink(&self, pill_shelf: Arc<Shelf>) -> DropSink {
        DropSink::new(self.jobs.clone(), Arc::clone(&self.drop_state), pill_shelf)
    }

    /// The system clipboard changed: exports of an earlier copy are released once another
    /// process replaced it, and the capture worker reads the new content (`NotifyClipboardUpdated`).
    pub fn clipboard_changed(&self) {
        let sequence = clipboard_win32::sequence();
        if sequence != 0 && sequence != self.shared.own_sequence.load(Ordering::Acquire) {
            self.personal_sequence.set(0);
            self.release_exports(Vec::new());
        }
        let _ = self.signals.send(Signal::Clipboard);
    }

    /// Places prepared data on the clipboard now or, while another process holds it, on a later
    /// [`Self::poll`]. A newer copy replaces a waiting one.
    pub fn write(&self, prepared: Prepared) {
        let previous = self.pending.replace(Some(PendingWrite {
            prepared,
            attempt: 0,
            due: Instant::now(),
        }));
        if let Some(previous) = previous {
            self.send(Job::Release(previous.prepared.exports));
        }
    }

    fn pump_write(&self) -> Option<Reply> {
        let mut slot = self.pending.borrow_mut();
        let pending = slot.as_mut()?;
        if Instant::now() < pending.due {
            return None;
        }
        if pending.prepared.personal && !self.is_unlocked() {
            return self.abandon(slot);
        }
        self.shared.writing.store(true, Ordering::Release);
        let result = clipboard_win32::write(&pending.prepared.payload);
        if let Ok(sequence) = result {
            self.shared.own_sequence.store(sequence, Ordering::Release);
        }
        self.shared.writing.store(false, Ordering::Release);
        match result {
            Err(WriteError::Busy) if pending.attempt < WRITE_RETRIES => {
                pending.due = Instant::now() + write_delay(pending.attempt);
                pending.attempt += 1;
                None
            }
            Ok(sequence) => {
                let done = slot.take()?;
                drop(slot);
                Some(self.written(done.prepared, sequence))
            }
            Err(e) => {
                log::error("CLIPBOARD", &format!("copy failed: {e:?}"));
                self.abandon(slot)
            }
        }
    }

    /// Gives up the waiting write: its exports are released and the page is told.
    fn abandon(&self, mut slot: std::cell::RefMut<'_, Option<PendingWrite>>) -> Option<Reply> {
        let failed = slot.take()?;
        drop(slot);
        self.send(Job::Release(failed.prepared.exports));
        Some(Reply::Status("clipboard.error"))
    }

    fn written(&self, prepared: Prepared, sequence: u32) -> Reply {
        self.personal_sequence
            .set(if prepared.personal { sequence } else { 0 });
        self.release_exports(prepared.exports);
        log::info(
            "CLIPBOARD",
            &format!("copied {} entries", prepared.ids.len()),
        );
        publish(FeedEvent::Copied(prepared.ids.len()));
        let _ = self.signals.send(Signal::Clipboard);
        if prepared.paste && !clipboard_paste::send_paste() {
            return Reply::Status("clipboard.pasteFailed");
        }
        Reply::Copied(prepared.ids)
    }

    /// Replaces the exports the clipboard references with `fresh`, releasing the previous ones.
    fn release_exports(&self, fresh: Vec<String>) {
        let previous = std::mem::replace(&mut *self.exports.borrow_mut(), fresh);
        if !previous.is_empty() {
            self.send(Job::Release(previous));
        }
    }

    /// Locks Private and clears a Private copy still on the clipboard (`LockPersonalAsync`);
    /// `reset` also deletes Private and its PIN.
    pub fn lock_personal(&self, reset: bool) {
        self.shared.unlocked.store(false, Ordering::Release);
        self.send(Job::Lock(reset));
        let sequence = self.personal_sequence.replace(0);
        if sequence != 0 && !clipboard_win32::clear_if_current(sequence) {
            log::error("CLIPBOARD", "Private copy left on a busy clipboard");
        }
        if sequence != 0 {
            self.release_exports(Vec::new());
        }
    }

    /// Releases exports held by a drag that ended.
    pub fn release(&self, paths: Vec<String>) {
        if !paths.is_empty() {
            self.send(Job::Release(paths));
        }
    }
}

/// Writes `payload` to the clipboard so the history does not record the copy again (while the feed runs).
fn write_unrecorded(payload: &Payload) -> Result<u32, WriteError> {
    let Some(shared) = SHARED.get() else {
        return clipboard_win32::write(payload);
    };
    shared.writing.store(true, Ordering::Release);
    let result = clipboard_win32::write(payload);
    if let Ok(sequence) = result {
        shared.own_sequence.store(sequence, Ordering::Release);
    }
    shared.writing.store(false, Ordering::Release);
    result
}

/// Puts `text` on the clipboard without any history recording it, this app's or Windows' (nor its cloud sync): a
/// message received over LocalSend that the user chose to copy.
///
/// # Errors
/// [`WriteError::Busy`] while another process holds the clipboard.
pub fn copy_text_unrecorded(text: &str) -> Result<(), WriteError> {
    let payload = Payload {
        text: Some(text.to_owned()),
        no_history: true,
        ..Payload::default()
    };
    write_unrecorded(&payload).map(|_| ())
}

/// The plain-text paste shortcut: the clipboard's text alone replaces the clipboard and Ctrl+V goes to
/// the window the user was in. The copy is not recorded again, and no open Clipboard page is needed.
pub fn paste_plain_clipboard() {
    let Some(text) = clipboard_win32::plain_text() else {
        return;
    };
    if SHARED.get().is_none() {
        return;
    }
    let payload = Payload {
        text: Some(text),
        ..Payload::default()
    };
    match write_unrecorded(&payload) {
        Ok(_) if !clipboard_paste::send_paste() => {
            log::error(
                "CLIPBOARD",
                "plain paste: the previous window did not take focus",
            );
        }
        Ok(_) => {}
        Err(e) => log::error("CLIPBOARD", &format!("plain paste failed: {e:?}")),
    }
}

impl Drop for ClipboardFeed {
    fn drop(&mut self) {
        if self.is_unlocked() {
            self.lock_personal(false);
        }
        let _ = self.signals.send(Signal::Stop);
        let _ = self.jobs.send(Job::Stop);
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}
