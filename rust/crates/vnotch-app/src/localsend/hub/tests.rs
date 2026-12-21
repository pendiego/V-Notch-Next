use std::cell::RefCell;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc;

use super::*;

thread_local! {
    static ANSWERS: RefCell<Vec<(u64, Answer)>> = const { RefCell::new(Vec::new()) };
}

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
fn idle(_: Order, _: Arc<AtomicBool>) -> Receiver<Event> {
    mpsc::channel().1
}

fn record(id: u64, answer: Answer) {
    ANSWERS.with(|a| a.borrow_mut().push((id, answer)));
}

fn answers() -> Vec<(u64, Answer)> {
    ANSWERS.with(|a| a.borrow().clone())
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
    let hub = Hub::with(on, no_network, idle, record);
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

/// Applies `event` to the running send.
fn apply(hub: &Hub, event: Event) -> bool {
    let id = lock(&hub.shared.inner)
        .running
        .as_ref()
        .map_or(0, |run| run.id);
    hub.shared.apply(id, event)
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

fn transfer_state(hub: &Hub) -> Option<TransferState> {
    hub.snapshot().transfer.map(|t| t.state)
}

fn incoming_state(hub: &Hub) -> Option<IncomingState> {
    hub.snapshot().incoming.map(|x| x.state)
}

fn offer(id: u64, asking: bool) -> OfferView {
    OfferView {
        id,
        alias: "Pixel".to_owned(),
        device_type: Some("mobile".to_owned()),
        files: 2,
        bytes: 10,
        names: vec!["a.jpg".to_owned(), "b.jpg".to_owned()],
        text: None,
        asking,
        until: Instant::now() + Duration::from_secs(120),
    }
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
    let hub = Hub::with(on, port_busy, idle, record);
    hub.wake(false);
    assert_eq!(hub.snapshot().status, Status::PortBusy);
    let hub = Hub::with(on, no_network, idle, record);
    hub.wake(false);
    assert_eq!(hub.snapshot().status, Status::NoNetwork);
    let hub = Hub::with(off, no_network, idle, record);
    hub.wake(true);
    assert_eq!(hub.snapshot().status, Status::Off);
    assert_eq!(hub.snapshot().me, "");
}

#[test]
fn a_start_before_the_certificate_is_tried_again_without_an_error() {
    fn not_ready() -> Result<Discovery, &'static str> {
        Err(NOT_READY)
    }
    let hub = Hub::with(on, not_ready, idle, record);
    hub.wake(false);
    assert_eq!(hub.snapshot().status, Status::Searching);
    assert!(
        lock(&hub.shared.inner).tried.is_none(),
        "the next wake starts again"
    );
}

#[test]
fn keep_starts_discovery_only_while_the_setting_is_on() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    fn counted() -> Result<Discovery, &'static str> {
        STARTS.fetch_add(1, Ordering::SeqCst);
        Err(NO_NETWORK)
    }
    Hub::with(off, counted, idle, record).keep();
    assert_eq!(STARTS.load(Ordering::SeqCst), 0);
    let hub = Hub::with(on, counted, idle, record);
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
    assert!(!apply(&hub, Event::Progress(10)));
    let progress = hub.generation();
    assert!(progress > waiting);
    apply(&hub, Event::Progress(10));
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
    apply(&hub, Event::Done);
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
        assert!(apply(&hub, end));
        apply(&hub, Event::Done);
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn cancel_frees_the_slot_at_once_and_releases_when_the_thread_ends() {
    let hub = seeded();
    let (count, release) = counter();
    begin(&hub, 7, text(), "Text".to_owned(), release).expect("send");
    let (id, flag) = lock(&hub.shared.inner)
        .running
        .as_ref()
        .map(|r| (r.id, Arc::clone(&r.cancel)))
        .expect("running");
    hub.cancel();
    assert!(flag.load(Ordering::SeqCst));
    assert_eq!(transfer_state(&hub), Some(TransferState::Cancelled));
    // A stalled thread's late progress does not revive the state, and its files stay until it ends.
    assert!(!hub.shared.apply(id, Event::Progress(50)));
    assert_eq!(transfer_state(&hub), Some(TransferState::Cancelled));
    assert_eq!(count.load(Ordering::SeqCst), 0);
    begin(&hub, 7, text(), String::new(), None).expect("the slot is free at once");
    assert!(hub.shared.apply(id, Event::Failed(FAILED)));
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(
        transfer_state(&hub),
        Some(TransferState::Waiting),
        "the old thread's end leaves the new send alone"
    );
    hub.shared.apply(id, Event::Done);
    assert_eq!(count.load(Ordering::SeqCst), 1, "released once");
}

#[test]
fn dismiss_clears_only_an_ended_transfer() {
    let hub = seeded();
    begin(&hub, 7, text(), "Text".to_owned(), None).expect("send");
    hub.dismiss();
    assert!(hub.snapshot().transfer.is_some());
    apply(&hub, Event::Failed("clipboard.sendBusy"));
    assert_eq!(
        transfer_state(&hub),
        Some(TransferState::Failed("clipboard.sendBusy"))
    );
    hub.dismiss();
    assert!(hub.snapshot().transfer.is_none());
}

#[test]
fn a_pin_prompt_keeps_the_send_until_retried_or_given_up() {
    let hub = seeded();
    let (count, release) = counter();
    begin(&hub, 7, text(), "Text".to_owned(), release).expect("send");
    assert!(apply(&hub, Event::PinNeeded));
    assert_eq!(
        transfer_state(&hub),
        Some(TransferState::PinNeeded { wrong: false })
    );
    assert_eq!(
        count.load(Ordering::SeqCst),
        0,
        "the items stay for the retry"
    );
    hub.shared.retry("1234").map(drop).expect("retry");
    assert_eq!(transfer_state(&hub), Some(TransferState::Waiting));
    let pin = lock(&hub.shared.inner)
        .running
        .as_ref()
        .and_then(|r| r.order.pin.clone());
    assert_eq!(pin.as_deref(), Some("1234"));
    apply(&hub, Event::PinNeeded);
    assert_eq!(
        transfer_state(&hub),
        Some(TransferState::PinNeeded { wrong: true })
    );
    hub.dismiss();
    assert_eq!(count.load(Ordering::SeqCst), 1, "giving up releases");
    assert_eq!(hub.shared.retry("1").map(drop), Err(FAILED));
}

#[test]
fn a_new_send_releases_the_one_parked_for_a_pin() {
    let hub = seeded();
    let (count, release) = counter();
    begin(&hub, 7, text(), "Text".to_owned(), release).expect("send");
    apply(&hub, Event::PinNeeded);
    begin(&hub, 7, text(), "Text".to_owned(), None).expect("second");
    assert_eq!(count.load(Ordering::SeqCst), 1);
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
    assert_eq!(
        begin(&hub, home[0].id, text(), "hi".to_owned(), None),
        Err(GONE)
    );
}

#[test]
fn an_offer_asks_then_receives_and_shows_the_saved_files() {
    let hub = seeded();
    assert!(hub.offered(&offer(3, true)));
    assert!(matches!(
        incoming_state(&hub),
        Some(IncomingState::Asking { .. })
    ));
    assert_eq!(
        begin(&hub, 7, text(), String::new(), None),
        Err(BUSY),
        "one transfer at a time"
    );
    hub.accept_incoming(2);
    assert!(
        matches!(incoming_state(&hub), Some(IncomingState::Asking { .. })),
        "a stale card's answer does nothing"
    );
    hub.accept_incoming(3);
    assert_eq!(answers(), [(3, Answer::Accept)]);
    assert_eq!(
        incoming_state(&hub),
        Some(IncomingState::Receiving {
            percent: 0,
            done: 0
        })
    );
    let before = hub.generation();
    hub.progressed(3, 40, 1);
    hub.progressed(99, 90, 2);
    assert!(hub.generation() > before);
    assert_eq!(
        incoming_state(&hub),
        Some(IncomingState::Receiving {
            percent: 40,
            done: 1
        })
    );
    let files = vec![PathBuf::from("D:/a.jpg")];
    hub.ended(
        3,
        End::Saved {
            dir: PathBuf::from("D:/"),
            files: files.clone(),
            failed: 1,
        },
    );
    let Some(IncomingState::Done(saved)) = incoming_state(&hub) else {
        panic!("not done")
    };
    assert_eq!((saved.files, saved.failed), (files, 1));
    assert!(
        begin(&hub, 7, text(), String::new(), None).is_ok(),
        "an ended receive frees the slot"
    );
    hub.dismiss_incoming();
    assert!(hub.snapshot().incoming.is_none());
}

#[test]
fn declining_or_stopping_clears_the_card_at_once() {
    let hub = seeded();
    hub.offered(&offer(1, true));
    hub.cancel_incoming(1);
    assert!(
        hub.snapshot().incoming.is_some(),
        "only a running receive can be stopped"
    );
    hub.decline_incoming(9);
    assert!(hub.snapshot().incoming.is_some(), "only the offer shown");
    hub.decline_incoming(1);
    assert!(hub.snapshot().incoming.is_none());
    hub.ended(1, End::Declined);
    assert!(
        hub.snapshot().incoming.is_none(),
        "the late report changes nothing"
    );
    hub.offered(&offer(2, false));
    hub.cancel_incoming(2);
    assert!(hub.snapshot().incoming.is_none());
    assert_eq!(answers(), [(1, Answer::Decline), (2, Answer::Stop)]);
}

#[test]
fn an_offer_is_refused_while_a_send_runs_and_a_message_ends_done() {
    let hub = seeded();
    begin(&hub, 7, text(), "Text".to_owned(), None).expect("send");
    assert!(!hub.offered(&offer(1, true)));
    apply(&hub, Event::Done);
    let message = OfferView {
        files: 0,
        names: Vec::new(),
        text: Some("oi".to_owned()),
        ..offer(2, true)
    };
    assert!(hub.offered(&message));
    hub.accept_incoming(2);
    hub.ended(2, End::Message("oi".to_owned()));
    let Some(IncomingState::Done(saved)) = incoming_state(&hub) else {
        panic!("not done")
    };
    assert_eq!(saved.text.as_deref(), Some("oi"));
}

#[test]
fn ended_receives_leave_after_their_hold() {
    let hub = seeded();
    hub.offered(&offer(1, false));
    hub.ended(1, End::Failed("localsend.noSpace"));
    assert_eq!(
        incoming_state(&hub),
        Some(IncomingState::Failed("localsend.noSpace"))
    );
    lock(&hub.shared.inner).incoming_ended = Instant::now().checked_sub(ENDED_HOLD);
    assert!(hub.snapshot().incoming.is_none());
    hub.offered(&offer(2, false));
    hub.ended(
        2,
        End::Saved {
            dir: PathBuf::new(),
            files: vec![PathBuf::from("x")],
            failed: 0,
        },
    );
    lock(&hub.shared.inner).incoming_ended = Instant::now().checked_sub(ENDED_HOLD);
    assert!(
        hub.snapshot().incoming.is_some(),
        "a saved receive stays longer"
    );
    hub.offered(&offer(3, true));
    hub.ended(3, End::TimedOut);
    assert!(
        hub.snapshot().incoming.is_none(),
        "an unanswered offer just goes"
    );
}

#[test]
fn a_device_cancelling_our_send_cancels_it() {
    let hub = seeded();
    begin(&hub, 7, text(), "Text".to_owned(), None).expect("send");
    hub.remote_cancel(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)));
    assert_eq!(transfer_state(&hub), Some(TransferState::Waiting));
    hub.remote_cancel(IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_eq!(transfer_state(&hub), Some(TransferState::Cancelled));
}
