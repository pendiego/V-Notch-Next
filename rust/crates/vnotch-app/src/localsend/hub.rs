//! The app's one LocalSend: a single discovery, a single send and a single receive shared by every surface (the
//! clipboard tray, the LocalSend tab). Only one transfer runs at a time, either way. Surfaces poll
//! [`Hub::generation`] / [`Hub::snapshot`] from their ticks; nothing here blocks.

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::localsend::{End, OfferView};

use super::incoming::{Incoming, IncomingState, Offer, Saved};
use super::send::{self, Event, Order};
use super::{
    DeviceInfo, DeviceKind, Direction, Discovery, Item, NO_NETWORK, PORT_BUSY, Phone, SendPill,
    SendState, cert, clear_pill, server, set_pill,
};
use crate::log;

/// Discovery is started, or announced again, at most this often unless forced.
const RETRY: Duration = Duration::from_secs(60);
/// How often the background keeper checks the setting and the network.
const KEEP_EVERY: Duration = Duration::from_secs(15);
/// How long a finished transfer stays in the snapshot.
const DONE_HOLD: Duration = Duration::from_secs(4);
/// How long a finished receive stays in the snapshot.
const RECEIVED_HOLD: Duration = Duration::from_secs(30);
/// How long a failed or cancelled receive stays in the snapshot.
const ENDED_HOLD: Duration = Duration::from_secs(10);
const FAILED: &str = "clipboard.sendFailed";
const GONE: &str = "clipboard.sendGone";
const BUSY: &str = "clipboard.sendInProgress";
/// Internal: discovery waits for the certificate, so this PC announces HTTPS from the first announcement.
const NOT_READY: &str = "localsend.notReady";

/// Set once the keeper made (or failed to make) the certificate.
static CERT_TRIED: AtomicBool = AtomicBool::new(false);

type Release = Box<dyn FnOnce() + Send>;
type Spawn = fn(Order, Arc<AtomicBool>) -> Receiver<Event>;
type Reply = fn(u64, Answer);

/// What the user tells the receive engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    Accept,
    Decline,
    /// Stops the receive being saved.
    Stop,
}

/// The hub of the process.
static HUB: LazyLock<Hub> = LazyLock::new(|| {
    Hub::with(
        applied_setting,
        start_when_ready,
        send::spawn,
        server::answer,
    )
});

pub fn hub() -> &'static Hub {
    &HUB
}

/// Keeps discovery running for the whole session while the applied setting is on, so a phone can find this PC with no
/// surface open: starts it, renews it on another network, announces it every minute, stops it when the setting goes off.
/// The certificate is made first, so the very first announcement already offers HTTPS.
pub fn keep_alive() {
    let spawned = thread::Builder::new()
        .name("vnotch-localsend-keep".to_owned())
        .spawn(|| {
            drop(cert::load_or_create());
            CERT_TRIED.store(true, Ordering::Release);
            loop {
                hub().keep();
                server::tick();
                thread::sleep(KEEP_EVERY);
            }
        });
    if let Err(e) = spawned {
        log::error("LOCALSEND", &format!("keep-alive thread failed: {e}"));
        CERT_TRIED.store(true, Ordering::Release);
    }
}

/// [`Discovery::start`] once the keeper is done with the certificate.
fn start_when_ready() -> Result<Discovery, &'static str> {
    if CERT_TRIED.load(Ordering::Acquire) {
        Discovery::start()
    } else {
        Err(NOT_READY)
    }
}

/// The applied value: an unsaved draft toggle must not start or stop network discovery.
fn applied_setting() -> bool {
    crate::settings_ui::live::baseline().clipboard_localsend
}

/// Everything a surface shows of LocalSend.
#[derive(Clone, PartialEq, Debug)]
pub struct Snapshot {
    pub status: Status,
    /// Our alias as phones see it ("" while Off).
    pub me: String,
    /// What to type on a phone to add this PC by hand ("" while Off).
    pub address: String,
    /// What a phone opens to pair with this PC, shown as a QR code ("" while Off).
    pub pair_url: String,
    /// Most recent first.
    pub phones: Vec<Phone>,
    pub transfer: Option<Transfer>,
    /// The offer from another device that waits for an answer, is being saved, or ended and was not dismissed yet.
    pub incoming: Option<Incoming>,
}

/// Whether and how well discovery runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Off,
    /// Discovery is up, no device heard yet.
    Searching,
    Ready,
    NoNetwork,
    PortBusy,
}

impl Status {
    /// The `i18n` key of the problem, for the two error states.
    #[must_use]
    pub const fn error_key(self) -> Option<&'static str> {
        match self {
            Self::NoNetwork => Some(NO_NETWORK),
            Self::PortBusy => Some(PORT_BUSY),
            _ => None,
        }
    }
}

/// The send under way, or the last one that ended and was not dismissed yet.
#[derive(Clone, PartialEq, Debug)]
pub struct Transfer {
    pub phone_id: u64,
    pub alias: String,
    /// "3 files", "photo.png", "Text": given by the caller.
    pub label: String,
    pub state: TransferState,
    pub started: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TransferState {
    /// Waiting for the phone's user to accept.
    Waiting,
    /// The device asked for its PIN and the try ended: [`Hub::send_pin`] tries again with the one the user typed,
    /// [`Hub::dismiss`] gives up. `wrong` after a try the device refused.
    PinNeeded {
        wrong: bool,
    },
    /// Uploading, in percent.
    Progress(u8),
    Done,
    /// The `i18n` key of why.
    Failed(&'static str),
    Cancelled,
}

impl TransferState {
    /// Whether the transfer is over.
    #[must_use]
    pub const fn ended(self) -> bool {
        matches!(
            self,
            Self::Done | Self::Failed(_) | Self::Cancelled | Self::PinNeeded { .. }
        )
    }
}

/// The send thread's handle: its id, its cancel flag, what to run when it ends, and what it sends (for a PIN retry).
struct Run {
    id: u64,
    cancel: Arc<AtomicBool>,
    release: Option<Release>,
    order: Order,
}

/// A send that stopped for a PIN: tried again by [`Hub::send_pin`], released when given up.
struct Parked {
    order: Order,
    release: Option<Release>,
}

struct Inner {
    discovery: Option<Discovery>,
    /// The last start or announce, for [`RETRY`].
    tried: Option<Instant>,
    /// Why discovery could not start.
    error: Option<Status>,
    me: Option<DeviceInfo>,
    address: String,
    pair_url: String,
    phones: Vec<Phone>,
    status: Status,
    transfer: Option<Transfer>,
    finished: Option<Instant>,
    running: Option<Run>,
    /// Sends cancelled while their thread still winds down, by id, with what to run once it ends. They no longer hold
    /// the transfer slot.
    detached: Vec<(u64, Option<Release>)>,
    /// The last send id given out.
    runs: u64,
    parked: Option<Parked>,
    incoming: Option<Incoming>,
    /// When the receive ended.
    incoming_ended: Option<Instant>,
}

struct Shared {
    inner: Mutex<Inner>,
    generation: AtomicU64,
    setting: fn() -> bool,
    start: fn() -> Result<Discovery, &'static str>,
    spawn: Spawn,
    reply: Reply,
}

pub struct Hub {
    shared: Arc<Shared>,
}

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

fn derive(on: bool, error: Option<Status>, phones: usize) -> Status {
    if !on {
        Status::Off
    } else if let Some(error) = error {
        error
    } else if phones == 0 {
        Status::Searching
    } else {
        Status::Ready
    }
}

fn run_release(release: Option<Release>) {
    if let Some(release) = release {
        release();
    }
}

/// Whether a receive holds the one transfer slot.
fn receiving(incoming: Option<&Incoming>) -> bool {
    incoming.is_some_and(|x| {
        matches!(
            x.state,
            IncomingState::Asking { .. } | IncomingState::Receiving { .. }
        )
    })
}

impl Hub {
    fn with(
        setting: fn() -> bool,
        start: fn() -> Result<Discovery, &'static str>,
        spawn: Spawn,
        reply: Reply,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                inner: Mutex::new(Inner {
                    discovery: None,
                    tried: None,
                    error: None,
                    me: None,
                    address: String::new(),
                    pair_url: String::new(),
                    phones: Vec::new(),
                    status: Status::Off,
                    transfer: None,
                    finished: None,
                    running: None,
                    detached: Vec::new(),
                    runs: 0,
                    parked: None,
                    incoming: None,
                    incoming_ended: None,
                }),
                generation: AtomicU64::new(0),
                setting,
                start,
                spawn,
                reply,
            }),
        }
    }

    /// A surface is showing and wants devices. Starts discovery if the applied setting is on (or announces again, at
    /// most once per [`RETRY`] unless `force`); stops it when the applied setting is off.
    pub fn wake(&self, force: bool) {
        let shared = &self.shared;
        let mut i = lock(&shared.inner);
        if shared.refresh(&mut i) && (force || i.tried.is_none_or(|at| at.elapsed() >= RETRY)) {
            i.tried = Some(Instant::now());
            if i.discovery.as_ref().is_some_and(Discovery::moved) {
                // Renewed in place: a fresh start would race the old server thread for port 53317.
                match i.discovery.as_mut().map(Discovery::renew) {
                    Some(Ok(())) => {
                        i.address = i
                            .discovery
                            .as_ref()
                            .map(Discovery::address)
                            .unwrap_or_default();
                        i.pair_url = i
                            .discovery
                            .as_ref()
                            .map(Discovery::pair_url)
                            .unwrap_or_default();
                    }
                    _ => i.discovery = None,
                }
                i.phones.clear();
                shared.bump();
            }
            if i.discovery.is_none() {
                shared.start_discovery(&mut i);
            }
            if let Some(discovery) = &i.discovery {
                discovery.announce();
            }
            shared.refresh(&mut i);
        }
    }

    /// [`Self::wake`] with no surface open: starts or renews discovery and announces again once per [`RETRY`], so a
    /// phone hears this PC without the tab being opened.
    fn keep(&self) {
        self.wake(false);
    }

    /// Bumped whenever [`Self::snapshot`] would return something different.
    #[must_use]
    pub fn generation(&self) -> u64 {
        let mut i = lock(&self.shared.inner);
        self.shared.refresh(&mut i);
        self.shared.generation.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let mut i = lock(&self.shared.inner);
        self.shared.refresh(&mut i);
        let on = i.status != Status::Off;
        Snapshot {
            status: i.status,
            me: i
                .me
                .as_ref()
                .filter(|_| on)
                .map_or_else(String::new, |me| me.alias.clone()),
            address: if on { i.address.clone() } else { String::new() },
            pair_url: if on {
                i.pair_url.clone()
            } else {
                String::new()
            },
            phones: i.phones.clone(),
            transfer: i.transfer.clone(),
            incoming: i.incoming.clone(),
        }
    }

    /// Starts a send to the device `phone_id`. `release` runs once when the transfer ends (success, failure, cancel,
    /// or a PIN prompt given up), or at once when the send is refused.
    ///
    /// # Errors
    /// An `i18n` key: `clipboard.sendInProgress`, `clipboard.sendGone` or `clipboard.sendFailed`.
    pub fn send(
        &self,
        phone_id: u64,
        items: Vec<Item>,
        label: String,
        release: Option<Box<dyn FnOnce() + Send>>,
    ) -> Result<(), &'static str> {
        let (id, rx) = self.shared.begin(phone_id, items, label, release)?;
        self.pump(id, rx);
        Ok(())
    }

    /// Sends again, with `pin`, to the device that asked for one ([`TransferState::PinNeeded`]).
    ///
    /// # Errors
    /// An `i18n` key, as [`Self::send`].
    pub fn send_pin(&self, pin: &str) -> Result<(), &'static str> {
        let (id, rx) = self.shared.retry(pin)?;
        self.pump(id, rx);
        Ok(())
    }

    /// Applies the events of send `id` on their own thread.
    fn pump(&self, id: u64, rx: Receiver<Event>) {
        let shared = Arc::clone(&self.shared);
        let pump = thread::Builder::new()
            .name("vnotch-localsend-pump".to_owned())
            .spawn(move || shared.pump(id, &rx));
        if let Err(e) = pump {
            log::error("LOCALSEND", &format!("pump thread failed: {e}"));
            // The receiver went down with the closure; the send thread ends by itself.
            self.shared.apply(id, Event::Failed(FAILED));
        }
    }

    /// Cancels the running transfer: stops the send thread, which ends the phone's session; the state becomes
    /// `Cancelled` and the transfer slot is free at once, however long the thread takes to wind down (its release runs
    /// when it does).
    pub fn cancel(&self) {
        let shared = &self.shared;
        let mut i = lock(&shared.inner);
        if i.running.is_none() {
            return;
        }
        let Some(transfer) = i.transfer.as_mut().filter(|t| !t.state.ended()) else {
            return;
        };
        transfer.state = TransferState::Cancelled;
        if let Some(run) = i.running.take() {
            run.cancel.store(true, Ordering::Release);
            i.detached.push((run.id, run.release));
        }
        i.finished = Some(Instant::now());
        shared.bump();
        set_pill(None);
    }

    /// Clears an ended transfer from the snapshot and the pill; a send that waited for a PIN is given up.
    pub fn dismiss(&self) {
        let mut i = lock(&self.shared.inner);
        if i.transfer.as_ref().is_some_and(|t| t.state.ended()) {
            i.transfer = None;
            i.finished = None;
            clear_pill(Direction::Send);
            self.shared.bump();
        }
        let parked = i.parked.take();
        drop(i);
        run_release(parked.and_then(|p| p.release));
    }

    /// Accepts the offer `id` (the one the user saw) while it waits for the answer; nothing happens otherwise.
    pub fn accept_incoming(&self, id: u64) {
        let mut i = lock(&self.shared.inner);
        let Some(incoming) = i
            .incoming
            .as_mut()
            .filter(|x| x.id == id && matches!(x.state, IncomingState::Asking { .. }))
        else {
            return;
        };
        incoming.state = IncomingState::Receiving {
            percent: 0,
            done: 0,
        };
        publish_incoming(incoming);
        self.shared.bump();
        drop(i);
        (self.shared.reply)(id, Answer::Accept);
    }

    /// Declines the offer `id` (the one the user saw) while it waits for the answer (the sender hears no); the card
    /// goes away at once.
    pub fn decline_incoming(&self, id: u64) {
        self.drop_incoming(
            id,
            |s| matches!(s, IncomingState::Asking { .. }),
            Answer::Decline,
        );
    }

    /// Stops the receive `id` (the one the user saw) while it is being saved (the sender is told); the card goes away
    /// at once. Files already saved stay.
    pub fn cancel_incoming(&self, id: u64) {
        self.drop_incoming(
            id,
            |s| matches!(s, IncomingState::Receiving { .. }),
            Answer::Stop,
        );
    }

    /// Clears the receive `id` when its state passes `which` and tells the engine `answer`.
    fn drop_incoming(&self, id: u64, which: fn(&IncomingState) -> bool, answer: Answer) {
        let mut i = lock(&self.shared.inner);
        if !i
            .incoming
            .as_ref()
            .is_some_and(|x| x.id == id && which(&x.state))
        {
            return;
        }
        i.incoming = None;
        i.incoming_ended = None;
        clear_pill(Direction::Receive);
        self.shared.bump();
        drop(i);
        (self.shared.reply)(id, answer);
    }

    /// Clears an ended receive from the snapshot.
    pub fn dismiss_incoming(&self) {
        let mut i = lock(&self.shared.inner);
        if i.incoming.as_ref().is_some_and(|x| x.state.ended()) {
            i.incoming = None;
            i.incoming_ended = None;
            clear_pill(Direction::Receive);
            self.shared.bump();
        }
    }

    /// The receive engine has an offer. False when a send holds the transfer slot (the sender hears busy).
    pub(super) fn offered(&self, view: &OfferView) -> bool {
        let mut i = lock(&self.shared.inner);
        if i.running.is_some() || receiving(i.incoming.as_ref()) {
            return false;
        }
        let incoming = Incoming {
            id: view.id,
            alias: view.alias.clone(),
            kind: DeviceKind::parse(view.device_type.as_deref()),
            offer: Offer {
                files: view.files,
                bytes: view.bytes,
                names: view.names.clone(),
                text: view.text.clone(),
            },
            state: if view.asking {
                IncomingState::Asking { until: view.until }
            } else {
                IncomingState::Receiving {
                    percent: 0,
                    done: 0,
                }
            },
            started: Instant::now(),
        };
        publish_incoming(&incoming);
        i.incoming = Some(incoming);
        i.incoming_ended = None;
        self.shared.bump();
        true
    }

    /// The receive `id` moved on.
    pub(super) fn progressed(&self, id: u64, percent: u8, done: usize) {
        let mut i = lock(&self.shared.inner);
        let Some(incoming) = i
            .incoming
            .as_mut()
            .filter(|x| x.id == id && matches!(x.state, IncomingState::Receiving { .. }))
        else {
            return;
        };
        let state = IncomingState::Receiving { percent, done };
        if incoming.state != state {
            incoming.state = state;
            publish_incoming(incoming);
            self.shared.bump();
        }
    }

    /// The receive `id` ended.
    pub(super) fn ended(&self, id: u64, end: End) {
        let mut i = lock(&self.shared.inner);
        if i.incoming
            .as_ref()
            .is_none_or(|x| x.id != id || x.state.ended())
        {
            return;
        }
        let state = match end {
            End::Declined | End::TimedOut => {
                i.incoming = None;
                clear_pill(Direction::Receive);
                self.shared.bump();
                return;
            }
            End::Cancelled => IncomingState::Cancelled,
            End::Message(text) => IncomingState::Done(Saved {
                text: Some(text),
                ..Saved::default()
            }),
            End::Saved { dir, files, failed } => IncomingState::Done(Saved {
                dir,
                files,
                failed,
                text: None,
            }),
            End::Failed(key) => IncomingState::Failed(key),
        };
        if let Some(incoming) = i.incoming.as_mut() {
            // Names and counts only: the text of a message and the saved paths stay out of the log.
            log::info("LOCALSEND", &format!("receive ended: {}", outcome(&state)));
            incoming.state = state;
            publish_incoming(incoming);
        }
        i.incoming_ended = Some(Instant::now());
        self.shared.bump();
    }

    /// The device at `ip` stopped what this PC was sending it.
    pub(super) fn remote_cancel(&self, ip: IpAddr) {
        let sending_to_it = lock(&self.shared.inner)
            .running
            .as_ref()
            .is_some_and(|run| IpAddr::V4(run.order.target.ip) == ip);
        if sending_to_it {
            self.cancel();
        }
    }
}

impl Shared {
    fn bump(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Starts discovery and records what it found or why it could not start.
    fn start_discovery(&self, i: &mut Inner) {
        match (self.start)() {
            Ok(discovery) => {
                i.me = Some(discovery.me());
                i.address = discovery.address();
                i.pair_url = discovery.pair_url();
                i.error = None;
                i.discovery = Some(discovery);
            }
            // Asked again on the next wake, with no error shown meanwhile.
            Err(NOT_READY) => i.tried = None,
            Err(key) => {
                i.error = Some(if key == PORT_BUSY {
                    Status::PortBusy
                } else {
                    Status::NoNetwork
                });
            }
        }
    }

    /// Brings the state in line with the applied setting, the devices heard and the clock; true while the setting is
    /// on.
    fn refresh(&self, i: &mut Inner) -> bool {
        let on = (self.setting)();
        if on {
            if let Some(discovery) = &i.discovery {
                let phones = discovery.phones();
                if phones != i.phones {
                    i.phones = phones;
                    self.bump();
                }
            }
        } else if i.discovery.is_some() || i.error.is_some() || !i.phones.is_empty() {
            i.discovery = None;
            i.error = None;
            i.me = None;
            i.tried = None;
            i.phones.clear();
            self.bump();
        }
        self.expire(i);
        let status = derive(on, i.error, i.phones.len());
        if status != i.status {
            i.status = status;
            self.bump();
        }
        on
    }

    /// Drops a finished send and an ended receive once they were shown long enough.
    fn expire(&self, i: &mut Inner) {
        if let (Some(transfer), Some(at)) = (&i.transfer, i.finished)
            && transfer.state == TransferState::Done
            && at.elapsed() >= DONE_HOLD
        {
            i.transfer = None;
            i.finished = None;
            self.bump();
        }
        if let (Some(incoming), Some(at)) = (&i.incoming, i.incoming_ended) {
            let hold = if matches!(incoming.state, IncomingState::Done(_)) {
                RECEIVED_HOLD
            } else {
                ENDED_HOLD
            };
            if at.elapsed() >= hold {
                i.incoming = None;
                i.incoming_ended = None;
                self.bump();
            }
        }
    }

    /// Registers the transfer; the caller starts the thread with the returned receiver.
    fn begin(
        &self,
        phone_id: u64,
        items: Vec<Item>,
        label: String,
        release: Option<Release>,
    ) -> Result<(u64, Receiver<Event>), &'static str> {
        let mut i = lock(&self.inner);
        self.refresh(&mut i);
        let (target, me) = match admit(&i, phone_id, items.is_empty()) {
            Ok(found) => found,
            Err(key) => {
                drop(i);
                run_release(release);
                return Err(key);
            }
        };
        let superseded = i.parked.take();
        let transfer = Transfer {
            phone_id,
            alias: target.alias.clone(),
            label,
            state: TransferState::Waiting,
            started: Instant::now(),
        };
        publish(&transfer);
        i.transfer = Some(transfer);
        let order = Order {
            target,
            items,
            me,
            pin: None,
        };
        let launched = self.launch(i, order, release);
        run_release(superseded.and_then(|p| p.release));
        Ok(launched)
    }

    /// Takes the send parked for a PIN up again with `pin`.
    fn retry(&self, pin: &str) -> Result<(u64, Receiver<Event>), &'static str> {
        let mut i = lock(&self.inner);
        if i.running.is_some() || receiving(i.incoming.as_ref()) {
            return Err(BUSY);
        }
        let waiting = i
            .transfer
            .as_ref()
            .is_some_and(|t| matches!(t.state, TransferState::PinNeeded { .. }));
        let Some(parked) = i.parked.take().filter(|_| waiting) else {
            return Err(FAILED);
        };
        if let Some(transfer) = i.transfer.as_mut() {
            transfer.state = TransferState::Waiting;
            publish(transfer);
        }
        let order = Order {
            pin: Some(pin.to_owned()),
            ..parked.order
        };
        Ok(self.launch(i, order, parked.release))
    }

    /// Marks the send running and starts its thread; its id and events.
    fn launch(
        &self,
        mut i: MutexGuard<'_, Inner>,
        order: Order,
        release: Option<Release>,
    ) -> (u64, Receiver<Event>) {
        let cancel = Arc::new(AtomicBool::new(false));
        i.runs += 1;
        let id = i.runs;
        i.running = Some(Run {
            id,
            cancel: Arc::clone(&cancel),
            release,
            order: order.clone(),
        });
        i.finished = None;
        self.bump();
        drop(i);
        (id, (self.spawn)(order, cancel))
    }

    /// Applies the events of send `id` until it ends.
    fn pump(&self, id: u64, rx: &Receiver<Event>) {
        loop {
            match rx.recv() {
                Ok(event) => {
                    if self.apply(id, event) {
                        return;
                    }
                }
                Err(_) => {
                    self.apply(id, Event::Failed(FAILED));
                    return;
                }
            }
        }
    }

    /// Applies one event of send `id`; true when it ended the send (the release has run then, unless the send waits
    /// for a PIN). A cancelled send's events change nothing but its end, which runs its release.
    fn apply(&self, id: u64, event: Event) -> bool {
        let ended = !matches!(event, Event::Progress(_));
        let mut i = lock(&self.inner);
        if let Some(at) = i.detached.iter().position(|(run, _)| *run == id) {
            let release = ended.then(|| i.detached.swap_remove(at).1);
            drop(i);
            run_release(release.flatten());
            return ended;
        }
        let Some(run) = i.running.as_ref().filter(|run| run.id == id) else {
            return true;
        };
        let tried_pin = run.order.pin.is_some();
        let pin = event == Event::PinNeeded;
        if let Some(transfer) = i.transfer.as_mut() {
            let state = state_of(event, tried_pin);
            if transfer.state != state {
                transfer.state = state;
                publish(transfer);
                self.bump();
            }
        }
        if !ended {
            return false;
        }
        i.finished = Some(Instant::now());
        let run = i.running.take();
        if pin && let Some(Run { order, release, .. }) = run {
            i.parked = Some(Parked { order, release });
            return true;
        }
        drop(i);
        run_release(run.and_then(|r| r.release));
        true
    }
}

/// The transfer state a send's `event` leads to; `tried_pin` when this try already gave a PIN.
const fn state_of(event: Event, tried_pin: bool) -> TransferState {
    match event {
        Event::Progress(pct) => TransferState::Progress(pct),
        Event::Done => TransferState::Done,
        Event::Failed(key) => TransferState::Failed(key),
        Event::Cancelled => TransferState::Cancelled,
        Event::PinNeeded => TransferState::PinNeeded { wrong: tried_pin },
    }
}

/// How a receive ended, for the log: the state's name and counts, never its text or paths.
fn outcome(state: &IncomingState) -> String {
    match state {
        IncomingState::Done(saved) if saved.text.is_some() => "message".to_owned(),
        IncomingState::Done(saved) => {
            format!(
                "saved {} file(s), {} failed",
                saved.files.len(),
                saved.failed
            )
        }
        IncomingState::Failed(key) => format!("failed ({key})"),
        IncomingState::Cancelled => "cancelled".to_owned(),
        IncomingState::Asking { .. } | IncomingState::Receiving { .. } => "running".to_owned(),
    }
}

/// Shows the transfer on the folded pill.
fn publish(transfer: &Transfer) {
    let state = match transfer.state {
        TransferState::Waiting | TransferState::PinNeeded { .. } => SendState::Waiting,
        TransferState::Progress(pct) => SendState::Progress(pct),
        TransferState::Done => SendState::Done,
        TransferState::Failed(_) => SendState::Failed,
        TransferState::Cancelled => return set_pill(None),
    };
    set_pill(Some(SendPill {
        direction: Direction::Send,
        alias: transfer.alias.clone(),
        state,
    }));
}

/// Shows the receive on the folded pill.
fn publish_incoming(incoming: &Incoming) {
    let state = match incoming.state {
        IncomingState::Asking { .. } => SendState::Asking,
        IncomingState::Receiving { percent, .. } => SendState::Progress(percent),
        IncomingState::Done(_) => SendState::Done,
        IncomingState::Failed(_) => SendState::Failed,
        IncomingState::Cancelled => return clear_pill(Direction::Receive),
    };
    set_pill(Some(SendPill {
        direction: Direction::Receive,
        alias: incoming.alias.clone(),
        state,
    }));
}

/// The device and this PC for a new send to `phone_id`, or why it cannot start.
fn admit(i: &Inner, phone_id: u64, nothing: bool) -> Result<(Phone, DeviceInfo), &'static str> {
    if i.running.is_some() || receiving(i.incoming.as_ref()) {
        return Err(BUSY);
    }
    if nothing {
        return Err(FAILED);
    }
    match (
        i.phones.iter().find(|p| p.id == phone_id).cloned(),
        i.me.clone(),
    ) {
        (Some(phone), Some(me)) => Ok((phone, me)),
        _ => Err(GONE),
    }
}

#[cfg(test)]
mod tests;
