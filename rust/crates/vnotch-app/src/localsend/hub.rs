//! The app's one LocalSend: a single discovery and a single transfer shared by every surface (the clipboard tray, the
//! LocalSend tab). Surfaces poll [`Hub::generation`] / [`Hub::snapshot`] from their ticks; nothing here blocks.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::incoming::Incoming;
use super::send::{self, Event};
use super::{
    DeviceInfo, Direction, Discovery, Item, NO_NETWORK, PORT_BUSY, Phone, SendPill, SendState, set_pill,
};
use crate::log;

/// Discovery is started, or announced again, at most this often unless forced.
const RETRY: Duration = Duration::from_secs(60);
/// How often the background keeper checks the setting and the network.
const KEEP_EVERY: Duration = Duration::from_secs(15);
/// How long a finished transfer stays in the snapshot.
const DONE_HOLD: Duration = Duration::from_secs(4);
const FAILED: &str = "clipboard.sendFailed";
const GONE: &str = "clipboard.sendGone";
const BUSY: &str = "clipboard.sendInProgress";

type Release = Box<dyn FnOnce() + Send>;
type Spawn = fn(Phone, Vec<Item>, DeviceInfo, Arc<AtomicBool>) -> Receiver<Event>;

/// The hub of the process.
static HUB: LazyLock<Hub> =
    LazyLock::new(|| Hub::with(applied_setting, Discovery::start, send::spawn));

pub fn hub() -> &'static Hub {
    &HUB
}

/// Keeps discovery running for the whole session while the applied setting is on, so a phone can find this PC with no
/// surface open: starts it, renews it on another network, announces it every minute, stops it when the setting goes off.
pub fn keep_alive() {
    let spawned = thread::Builder::new()
        .name("vnotch-localsend-keep".to_owned())
        .spawn(|| {
            loop {
                hub().keep();
                thread::sleep(KEEP_EVERY);
            }
        });
    if let Err(e) = spawned {
        log::error("LOCALSEND", &format!("keep-alive thread failed: {e}"));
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
    /// The device asked for its PIN and the try ended: [`Hub::send_pin`] tries again with the one the user typed.
    /// `wrong` after a try the device refused.
    // SCAFFOLD(localsend-receive): the sender's PIN retry replaces the stub of `Hub::send_pin`.
    PinNeeded { wrong: bool },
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
        matches!(self, Self::Done | Self::Failed(_) | Self::Cancelled | Self::PinNeeded { .. })
    }
}

/// The send thread's handle: its cancel flag and what to run when it ends.
struct Run {
    cancel: Arc<AtomicBool>,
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
    incoming: Option<Incoming>,
    finished: Option<Instant>,
    running: Option<Run>,
}

struct Shared {
    inner: Mutex<Inner>,
    generation: AtomicU64,
    setting: fn() -> bool,
    start: fn() -> Result<Discovery, &'static str>,
    spawn: Spawn,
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

impl Hub {
    fn with(
        setting: fn() -> bool,
        start: fn() -> Result<Discovery, &'static str>,
        spawn: Spawn,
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
                    incoming: None,
                    finished: None,
                    running: None,
                }),
                generation: AtomicU64::new(0),
                setting,
                start,
                spawn,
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
                        i.address = i.discovery.as_ref().map(Discovery::address).unwrap_or_default();
                        i.pair_url = i.discovery.as_ref().map(Discovery::pair_url).unwrap_or_default();
                    }
                    _ => i.discovery = None,
                }
                i.phones.clear();
                shared.bump();
            }
            if i.discovery.is_none() {
                match (shared.start)() {
                    Ok(discovery) => {
                        i.me = Some(discovery.me());
                        i.address = discovery.address();
                        i.pair_url = discovery.pair_url();
                        i.error = None;
                        i.discovery = Some(discovery);
                    }
                    Err(key) => {
                        i.error = Some(if key == PORT_BUSY {
                            Status::PortBusy
                        } else {
                            Status::NoNetwork
                        });
                    }
                }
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
        Snapshot {
            status: i.status,
            me: if i.status == Status::Off {
                String::new()
            } else {
                i.me.as_ref()
                    .map_or_else(String::new, |me| me.alias.clone())
            },
            address: if i.status == Status::Off {
                String::new()
            } else {
                i.address.clone()
            },
            pair_url: if i.status == Status::Off {
                String::new()
            } else {
                i.pair_url.clone()
            },
            phones: i.phones.clone(),
            transfer: i.transfer.clone(),
            incoming: i.incoming.clone(),
        }
    }

    /// Starts a send to the device `phone_id`. `release` runs once when the transfer ends (success, failure or
    /// cancel), or at once when the send is refused.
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
        let rx = self.shared.begin(phone_id, items, label, release)?;
        let shared = Arc::clone(&self.shared);
        let pump = thread::Builder::new()
            .name("vnotch-localsend-pump".to_owned())
            .spawn(move || shared.pump(&rx));
        if let Err(e) = pump {
            log::error("LOCALSEND", &format!("pump thread failed: {e}"));
            // The receiver went down with the closure; the send thread ends by itself.
            self.shared.apply(Event::Failed(FAILED));
        }
        Ok(())
    }

    /// Cancels the running transfer: stops the send thread, ends the phone's session; the state becomes `Cancelled`.
    pub fn cancel(&self) {
        let shared = &self.shared;
        let mut i = lock(&shared.inner);
        let Some(run) = &i.running else {
            return;
        };
        let flag = Arc::clone(&run.cancel);
        let Some(transfer) = i.transfer.as_mut().filter(|t| !t.state.ended()) else {
            return;
        };
        flag.store(true, Ordering::Release);
        transfer.state = TransferState::Cancelled;
        shared.bump();
        set_pill(None);
    }

    // SCAFFOLD(localsend-receive): the receive engine replaces these four with the real thing.

    /// Accepts the offer that waits for the user's answer; nothing happens when none waits.
    pub fn accept_incoming(&self) {}

    /// Declines the offer that waits for the user's answer; nothing happens when none waits.
    pub fn decline_incoming(&self) {}

    /// Stops the receive that is being saved (the sender is told); nothing happens when none runs.
    pub fn cancel_incoming(&self) {}

    /// Clears an ended receive from the snapshot.
    pub fn dismiss_incoming(&self) {}

    /// Sends again to the device that asked for a PIN, with `pin`.
    ///
    /// # Errors
    /// An `i18n` key, as [`Self::send`].
    pub fn send_pin(&self, _pin: &str) -> Result<(), &'static str> {
        Ok(())
    }

    /// Clears an ended transfer from the snapshot.
    pub fn dismiss(&self) {
        let mut i = lock(&self.shared.inner);
        if i.transfer.as_ref().is_some_and(|t| t.state.ended()) {
            i.transfer = None;
            i.finished = None;
            self.shared.bump();
        }
    }
}

impl Shared {
    fn bump(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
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
        if let (Some(transfer), Some(at)) = (&i.transfer, i.finished)
            && transfer.state == TransferState::Done
            && at.elapsed() >= DONE_HOLD
        {
            i.transfer = None;
            i.finished = None;
            self.bump();
        }
        let status = derive(on, i.error, i.phones.len());
        if status != i.status {
            i.status = status;
            self.bump();
        }
        on
    }

    /// Registers the transfer; the caller starts the thread with the returned receiver.
    fn begin(
        &self,
        phone_id: u64,
        items: Vec<Item>,
        label: String,
        release: Option<Release>,
    ) -> Result<Receiver<Event>, &'static str> {
        let mut i = lock(&self.inner);
        self.refresh(&mut i);
        let admitted = if i.running.is_some() {
            Err(BUSY)
        } else if items.is_empty() {
            Err(FAILED)
        } else {
            match (
                i.phones.iter().find(|p| p.id == phone_id).cloned(),
                i.me.clone(),
            ) {
                (Some(phone), Some(me)) => Ok((phone, me)),
                _ => Err(GONE),
            }
        };
        let (phone, me) = match admitted {
            Ok(found) => found,
            Err(key) => {
                drop(i);
                run_release(release);
                return Err(key);
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        i.running = Some(Run {
            cancel: Arc::clone(&cancel),
            release,
        });
        let transfer = Transfer {
            phone_id,
            alias: phone.alias.clone(),
            label,
            state: TransferState::Waiting,
            started: Instant::now(),
        };
        publish(&transfer);
        i.transfer = Some(transfer);
        i.finished = None;
        self.bump();
        drop(i);
        Ok((self.spawn)(phone, items, me, cancel))
    }

    /// Applies the send's events until it ends.
    fn pump(&self, rx: &Receiver<Event>) {
        loop {
            match rx.recv() {
                Ok(event) => {
                    if self.apply(event) {
                        return;
                    }
                }
                Err(_) => {
                    self.apply(Event::Failed(FAILED));
                    return;
                }
            }
        }
    }

    /// Applies one event; true when it ended the send (the release has run then).
    fn apply(&self, event: Event) -> bool {
        let mut i = lock(&self.inner);
        let cancelled = i
            .running
            .as_ref()
            .is_some_and(|r| r.cancel.load(Ordering::Acquire));
        let ended = !matches!(event, Event::Progress(_));
        if !cancelled && let Some(transfer) = i.transfer.as_mut() {
            let state = match event {
                Event::Progress(pct) => TransferState::Progress(pct),
                Event::Done => TransferState::Done,
                Event::Failed(key) => TransferState::Failed(key),
                Event::Cancelled => TransferState::Cancelled,
            };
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
        let release = i.running.take().and_then(|run| run.release);
        drop(i);
        run_release(release);
        true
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

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;

    use super::super::DeviceKind;
    use super::*;

    fn on() -> bool {
        true
    }

    fn off() -> bool {
        false
    }

    fn no_network() -> Result<Discovery, &'static str> {
        Err(NO_NETWORK)
    }

    fn port_busy() -> Result<Discovery, &'static str> {
        Err(PORT_BUSY)
    }

    /// A send whose events the test applies itself.
    fn idle(_: Phone, _: Vec<Item>, _: DeviceInfo, _: Arc<AtomicBool>) -> Receiver<Event> {
        mpsc::channel().1
    }

    fn phone() -> Phone {
        Phone {
            id: 7,
            alias: "Pixel".to_owned(),
            ip: Ipv4Addr::LOCALHOST,
            port: 1,
            https: false,
            kind: DeviceKind::Mobile,
            model: None,
        }
    }

    /// A hub with the setting on and one phone heard, as after a successful discovery.
    fn seeded() -> Hub {
        let hub = Hub::with(on, no_network, idle);
        {
            let mut i = lock(&hub.shared.inner);
            i.phones = vec![phone()];
            i.me = Some(DeviceInfo::default());
        }
        hub
    }

    /// Registers a transfer without a send thread: the tests apply its events themselves.
    fn begin(
        hub: &Hub,
        id: u64,
        items: Vec<Item>,
        label: String,
        release: Option<Release>,
    ) -> Result<(), &'static str> {
        hub.shared.begin(id, items, label, release).map(drop)
    }

    fn text() -> Vec<Item> {
        vec![Item::Text("hi".to_owned())]
    }

    fn counter() -> (Arc<AtomicUsize>, Option<Release>) {
        let count = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        (
            count,
            Some(Box::new(move || {
                seen.fetch_add(1, Ordering::SeqCst);
            })),
        )
    }

    #[test]
    fn status_follows_setting_error_and_devices() {
        assert_eq!(derive(false, Some(Status::NoNetwork), 3), Status::Off);
        assert_eq!(derive(true, Some(Status::PortBusy), 3), Status::PortBusy);
        assert_eq!(derive(true, None, 0), Status::Searching);
        assert_eq!(derive(true, None, 1), Status::Ready);
        assert_eq!(Status::PortBusy.error_key(), Some("clipboard.sendPortBusy"));
        assert_eq!(Status::Ready.error_key(), None);
    }

    #[test]
    fn a_failed_start_shows_its_error_and_a_cleared_setting_shows_off() {
        let hub = Hub::with(on, port_busy, idle);
        hub.wake(false);
        assert_eq!(hub.snapshot().status, Status::PortBusy);
        let hub = Hub::with(on, no_network, idle);
        hub.wake(false);
        assert_eq!(hub.snapshot().status, Status::NoNetwork);
        let hub = Hub::with(off, no_network, idle);
        hub.wake(true);
        assert_eq!(hub.snapshot().status, Status::Off);
        assert_eq!(hub.snapshot().me, "");
    }

    #[test]
    fn keep_starts_discovery_only_while_the_setting_is_on() {
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        fn counted() -> Result<Discovery, &'static str> {
            STARTS.fetch_add(1, Ordering::SeqCst);
            Err(NO_NETWORK)
        }
        Hub::with(off, counted, idle).keep();
        assert_eq!(STARTS.load(Ordering::SeqCst), 0);
        let hub = Hub::with(on, counted, idle);
        hub.keep();
        assert_eq!(STARTS.load(Ordering::SeqCst), 1);
        assert_eq!(hub.snapshot().status, Status::NoNetwork);
    }

    #[test]
    fn the_generation_moves_only_when_the_snapshot_does() {
        let hub = seeded();
        assert_eq!(hub.snapshot().status, Status::Ready);
        let start = hub.generation();
        assert_eq!(hub.generation(), start);
        begin(&hub, 7, text(), "Text".to_owned(), None).expect("send");
        let waiting = hub.generation();
        assert!(waiting > start);
        assert!(!hub.shared.apply(Event::Progress(10)));
        let progress = hub.generation();
        assert!(progress > waiting);
        hub.shared.apply(Event::Progress(10));
        assert_eq!(hub.generation(), progress);
    }

    #[test]
    fn a_second_send_is_refused_until_the_first_ends() {
        let hub = seeded();
        let (first, release) = counter();
        begin(&hub, 7, text(), "Text".to_owned(), release).expect("first");
        let (second, release) = counter();
        assert_eq!(
            begin(&hub, 7, text(), "Text".to_owned(), release),
            Err("clipboard.sendInProgress")
        );
        assert_eq!(
            second.load(Ordering::SeqCst),
            1,
            "a refused send releases at once"
        );
        assert_eq!(first.load(Ordering::SeqCst), 0);
        hub.shared.apply(Event::Done);
        assert_eq!(first.load(Ordering::SeqCst), 1);
        assert!(begin(&hub, 7, text(), "Text".to_owned(), None).is_ok());
    }

    #[test]
    fn an_unknown_device_and_nothing_to_send_are_refused() {
        let hub = seeded();
        assert_eq!(
            begin(&hub, 99, text(), String::new(), None),
            Err("clipboard.sendGone")
        );
        assert_eq!(
            begin(&hub, 7, Vec::new(), String::new(), None),
            Err("clipboard.sendFailed")
        );
        assert!(hub.snapshot().transfer.is_none());
    }

    #[test]
    fn release_runs_once_whatever_the_end() {
        for end in [
            Event::Done,
            Event::Failed("clipboard.sendRejected"),
            Event::Cancelled,
        ] {
            let hub = seeded();
            let (count, release) = counter();
            begin(&hub, 7, text(), "Text".to_owned(), release).expect("send");
            assert!(hub.shared.apply(end));
            hub.shared.apply(Event::Done);
            assert_eq!(count.load(Ordering::SeqCst), 1);
        }
    }

    #[test]
    fn cancel_flags_the_thread_and_releases_when_it_ends() {
        let hub = seeded();
        let (count, release) = counter();
        begin(&hub, 7, text(), "Text".to_owned(), release).expect("send");
        let flag = lock(&hub.shared.inner)
            .running
            .as_ref()
            .map(|r| Arc::clone(&r.cancel))
            .expect("running");
        hub.cancel();
        assert!(flag.load(Ordering::SeqCst));
        assert_eq!(
            hub.snapshot().transfer.map(|t| t.state),
            Some(TransferState::Cancelled)
        );
        // The thread is still winding down: no new send yet, and a late progress does not revive the state.
        assert!(begin(&hub, 7, text(), String::new(), None).is_err());
        hub.shared.apply(Event::Progress(50));
        assert_eq!(
            hub.snapshot().transfer.map(|t| t.state),
            Some(TransferState::Cancelled)
        );
        assert_eq!(count.load(Ordering::SeqCst), 0);
        hub.shared.apply(Event::Cancelled);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(begin(&hub, 7, text(), String::new(), None).is_ok());
    }

    #[test]
    fn dismiss_clears_only_an_ended_transfer() {
        let hub = seeded();
        begin(&hub, 7, text(), "Text".to_owned(), None).expect("send");
        hub.dismiss();
        assert!(hub.snapshot().transfer.is_some());
        hub.shared.apply(Event::Failed("clipboard.sendBusy"));
        assert_eq!(
            hub.snapshot().transfer.map(|t| t.state),
            Some(TransferState::Failed("clipboard.sendBusy"))
        );
        hub.dismiss();
        assert!(hub.snapshot().transfer.is_none());
    }

    #[test]
    fn device_types_map_to_kinds() {
        let kinds =
            ["mobile", "desktop", "web", "headless", "server"].map(|t| DeviceKind::parse(Some(t)));
        assert_eq!(
            kinds,
            [
                DeviceKind::Mobile,
                DeviceKind::Desktop,
                DeviceKind::Web,
                DeviceKind::Headless,
                DeviceKind::Server
            ]
        );
        assert_eq!(DeviceKind::parse(Some("toaster")), DeviceKind::Unknown);
        assert_eq!(DeviceKind::parse(None), DeviceKind::Unknown);
    }

    #[test]
    fn a_send_queued_for_a_device_of_the_old_network_fails_on_the_new_one() {
        let heard = |fingerprint: &str| {
            let mut store = super::super::Store::default();
            let info = DeviceInfo {
                fingerprint: fingerprint.to_owned(),
                ..DeviceInfo::default()
            };
            store.upsert(&info, Ipv4Addr::LOCALHOST);
            store.recent()
        };
        let home = heard("phone-a");
        let hub = seeded();
        lock(&hub.shared.inner).phones = heard("phone-b");
        assert_eq!(begin(&hub, home[0].id, text(), "hi".to_owned(), None), Err(GONE));
    }
}
