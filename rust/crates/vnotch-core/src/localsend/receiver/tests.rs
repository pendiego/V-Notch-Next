use std::io::{Cursor, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::thread;

use super::*;
use crate::localsend::{Settings, read_request};

const PHONE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));
const OTHER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 51));

#[derive(Debug, Clone, PartialEq, Eq)]
enum Ev {
    Offered(OfferView),
    Progress(u64, u8, usize),
    Ended(u64, End),
    Remote(IpAddr, String),
}

struct Fake {
    settings: Mutex<Settings>,
    free: AtomicU64,
    busy: AtomicBool,
    https: AtomicBool,
    events: Mutex<Vec<Ev>>,
    marked: Mutex<Vec<PathBuf>>,
}

impl Host for Fake {
    fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }
    fn free_space(&self, _: &Path) -> Option<u64> {
        Some(self.free.load(Ordering::SeqCst))
    }
    fn offered(&self, offer: &OfferView) -> bool {
        self.events.lock().unwrap().push(Ev::Offered(offer.clone()));
        !self.busy.load(Ordering::SeqCst)
    }
    fn progress(&self, id: u64, percent: u8, done: usize) {
        self.events
            .lock()
            .unwrap()
            .push(Ev::Progress(id, percent, done));
    }
    fn ended(&self, id: u64, end: End) {
        self.events.lock().unwrap().push(Ev::Ended(id, end));
    }
    fn remote_cancel(&self, ip: IpAddr, session: &str) {
        self.events
            .lock()
            .unwrap()
            .push(Ev::Remote(ip, session.to_owned()));
    }
    fn https_only(&self) -> bool {
        self.https.load(Ordering::SeqCst)
    }
    fn mark_downloaded(&self, file: &Path) {
        self.marked.lock().unwrap().push(file.to_path_buf());
    }
}

type Rx = Arc<Receiver<Fake>>;

/// A receiver saving into a fresh folder named after `tag`.
fn receiver(tag: &str, auto_accept: bool) -> (Rx, PathBuf) {
    let (rx, dir, _) = clocked(tag, auto_accept);
    (rx, dir)
}

/// [`receiver`] with a clock the test moves forward, in seconds.
fn clocked(tag: &str, auto_accept: bool) -> (Rx, PathBuf, Arc<AtomicU64>) {
    let dir = std::env::temp_dir().join(format!("vnotch-ls-rx-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let fake = Fake {
        settings: Mutex::new(Settings {
            enabled: true,
            auto_accept,
            pin: String::new(),
            dir: Some(dir.clone()),
        }),
        free: AtomicU64::new(u64::MAX),
        busy: AtomicBool::new(false),
        https: AtomicBool::new(false),
        events: Mutex::default(),
        marked: Mutex::default(),
    };
    let skew = Arc::new(AtomicU64::new(0));
    let start = Instant::now();
    let clock = {
        let skew = Arc::clone(&skew);
        move || start + Duration::from_secs(skew.load(Ordering::SeqCst))
    };
    (Arc::new(Receiver::with_clock(fake, clock)), dir, skew)
}

fn events(rx: &Rx) -> Vec<Ev> {
    rx.host().events.lock().unwrap().clone()
}

fn last_end(rx: &Rx) -> Option<End> {
    events(rx).into_iter().rev().find_map(|e| match e {
        Ev::Ended(_, end) => Some(end),
        _ => None,
    })
}

struct Mem {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Mem {
    fn new(raw: Vec<u8>) -> Self {
        Self {
            input: Cursor::new(raw),
            output: Vec::new(),
        }
    }
}

impl Read for Mem {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Mem {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.output.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Conn for Mem {
    fn idle(&mut self, _: Duration) {}
    fn closed(&mut self) -> bool {
        false
    }
}

/// Serves `raw` from `ip` in memory; the response.
fn call(rx: &Rx, ip: IpAddr, tls: bool, raw: Vec<u8>) -> String {
    let mut conn = Mem {
        input: Cursor::new(raw),
        output: Vec::new(),
    };
    let req = read_request(&mut conn).expect("head");
    assert!(
        rx.serve(&mut conn, Peer { ip, tls }, req).is_none(),
        "a receive route"
    );
    String::from_utf8(conn.output).expect("utf8")
}

fn post(target: &str, body: &[u8]) -> Vec<u8> {
    let mut raw = format!(
        "POST {target} HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    raw.extend_from_slice(body);
    raw
}

fn chunked(target: &str, body: &[u8]) -> Vec<u8> {
    let mut raw =
        format!("POST {target} HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n").into_bytes();
    for part in body.chunks(3) {
        raw.extend_from_slice(format!("{:x}\r\n", part.len()).as_bytes());
        raw.extend_from_slice(part);
        raw.extend_from_slice(b"\r\n");
    }
    raw.extend_from_slice(b"0\r\n\r\n");
    raw
}

/// A `prepare-upload` request for `files` (`id`, name, content, sha256).
fn offer(files: &[(&str, &str, &[u8], Option<String>)], query: &str) -> Vec<u8> {
    let files: serde_json::Map<String, serde_json::Value> = files
        .iter()
        .map(|(id, name, data, sha)| {
            let mut file = serde_json::json!({ "id": id, "fileName": name, "size": data.len(), "fileType": "application/octet-stream" });
            if let Some(sha) = sha {
                file["sha256"] = serde_json::json!(sha);
            }
            ((*id).to_owned(), file)
        })
        .collect();
    let body = serde_json::json!({ "info": { "alias": "Pixel", "deviceType": "mobile", "port": 53317, "protocol": "https" }, "files": files });
    post(
        &format!("/api/localsend/v2/prepare-upload{query}"),
        body.to_string().as_bytes(),
    )
}

fn message(text: &str) -> Vec<u8> {
    let body = serde_json::json!({ "info": { "alias": "Pixel" }, "files": { "m": { "id": "m", "fileName": "m.txt", "size": text.len(), "fileType": "text/plain", "preview": text } } });
    post(
        "/api/localsend/v2/prepare-upload",
        body.to_string().as_bytes(),
    )
}

/// Runs `raw` on its own thread, answers the offer it makes with `accept`, and returns the response.
fn answered(rx: &Rx, raw: Vec<u8>, accept: bool) -> String {
    let worker = {
        let rx = Arc::clone(rx);
        thread::spawn(move || call(&rx, PHONE, false, raw))
    };
    wait_for(|| matches!(lock_slot(rx), Some(true)));
    rx.answer(slot_id(rx).expect("an offer"), accept);
    worker.join().expect("prepare")
}

/// The id of the offer or session in the slot.
fn slot_id(rx: &Rx) -> Option<u64> {
    rx.lock().slot.as_ref().map(|s| match s {
        Slot::Pending(p) => p.id,
        Slot::Active(a) => a.id,
    })
}

/// Whether the slot waits for an answer (`Some(true)`), runs a session (`Some(false)`) or is free (`None`).
fn lock_slot(rx: &Rx) -> Option<bool> {
    rx.lock()
        .slot
        .as_ref()
        .map(|s| matches!(s, Slot::Pending(_)))
}

fn wait_for(mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < until, "timed out");
        thread::sleep(Duration::from_millis(5));
    }
}

/// The session id and the token of each file from a 200 answer.
fn tokens(reply: &str) -> (String, BTreeMap<String, String>) {
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    let json: serde_json::Value =
        serde_json::from_str(reply.split("\r\n\r\n").nth(1).expect("body")).expect("json");
    let files = json["files"].as_object().expect("files");
    (
        json["sessionId"].as_str().expect("session").to_owned(),
        files
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().expect("token").to_owned()))
            .collect(),
    )
}

fn upload_target(session: &str, id: &str, token: &str) -> String {
    format!("/api/localsend/v2/upload?sessionId={session}&fileId={id}&token={token}")
}

fn leftovers(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in fs::read_dir(&at).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn sha(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// A loopback server like the app's: one thread per connection. Its port.
fn serve_loopback(rx: &Rx) -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let rx = Arc::clone(rx);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let rx = Arc::clone(&rx);
            thread::spawn(move || {
                let mut stream = stream;
                let ip = stream.peer_addr().expect("peer").ip();
                if let Ok(req) = read_request(&mut stream) {
                    rx.serve(&mut stream, Peer { ip, tls: false }, req);
                }
            });
        }
    });
    port
}

fn over_tcp(port: u16, raw: &[u8]) -> String {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
    stream.write_all(raw).expect("write");
    let mut out = String::new();
    stream.read_to_string(&mut out).expect("read");
    out
}

#[test]
fn a_loopback_flow_saves_sized_and_chunked_uploads() {
    let (rx, dir) = receiver("loop", false);
    let port = serve_loopback(&rx);
    let raw = offer(
        &[
            ("a", "a.txt", b"alpha", None),
            ("b", "pics/b.bin", b"bravo-bytes", Some(sha(b"bravo-bytes"))),
        ],
        "",
    );
    let worker = thread::spawn(move || over_tcp(port, &raw));
    wait_for(|| matches!(lock_slot(&rx), Some(true)));
    let Some(Ev::Offered(view)) = events(&rx).first().cloned() else {
        panic!("no offer")
    };
    assert_eq!(
        (view.files, view.bytes, view.asking, view.alias.as_str()),
        (2, 16, true, "Pixel")
    );
    rx.answer(view.id, true);
    let (session, tokens) = tokens(&worker.join().expect("prepare"));
    let first = over_tcp(
        port,
        &post(&upload_target(&session, "a", &tokens["a"]), b"alpha"),
    );
    assert!(first.starts_with("HTTP/1.1 200"), "{first}");
    let second = over_tcp(
        port,
        &chunked(&upload_target(&session, "b", &tokens["b"]), b"bravo-bytes"),
    );
    assert!(second.starts_with("HTTP/1.1 200"), "{second}");
    let saved = [dir.join("a.txt"), dir.join("pics").join("b.bin")];
    assert_eq!(
        last_end(&rx),
        Some(End::Saved {
            dir: dir.clone(),
            files: saved.to_vec(),
            failed: 0
        })
    );
    assert_eq!(fs::read(&saved[1]).expect("b"), b"bravo-bytes");
    assert_eq!(leftovers(&dir), saved.to_vec(), "no .part left");
    let marked = rx.host().marked.lock().unwrap().clone();
    assert_eq!(
        marked,
        saved.map(|p| PathBuf::from(format!("{}.part", p.display()))),
        "each file is marked as downloaded before it is published"
    );
    assert!(events(&rx).contains(&Ev::Progress(view.id, 100, 1)));
    assert_eq!(lock_slot(&rx), None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_checksum_mismatch_is_422_and_leaves_nothing_until_a_good_retry() {
    let (rx, dir) = receiver("sha", true);
    let (session, tokens) = tokens(&call(
        &rx,
        PHONE,
        false,
        offer(&[("f", "f.bin", b"good", Some(sha(b"good")))], ""),
    ));
    let target = upload_target(&session, "f", &tokens["f"]);
    let bad = call(&rx, PHONE, false, post(&target, b"evil"));
    assert!(bad.starts_with("HTTP/1.1 422"), "{bad}");
    assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    let again = call(&rx, PHONE, false, post(&target, b"evil"));
    assert!(
        again.starts_with("HTTP/1.1 422"),
        "a mismatch may be retried: {again}"
    );
    let good = call(&rx, PHONE, false, post(&target, b"good"));
    assert!(good.starts_with("HTTP/1.1 200"), "{good}");
    assert_eq!(leftovers(&dir), [dir.join("f.bin")]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_body_shorter_than_its_file_fails_the_file() {
    let (rx, dir) = receiver("short", true);
    let (session, tokens) = tokens(&call(
        &rx,
        PHONE,
        false,
        offer(&[("f", "f.bin", b"12345", None)], ""),
    ));
    let reply = call(
        &rx,
        PHONE,
        false,
        post(&upload_target(&session, "f", &tokens["f"]), b"123"),
    );
    assert!(reply.starts_with("HTTP/1.1 500"), "{reply}");
    assert_eq!(last_end(&rx), Some(End::Failed(SAVE_FAILED)));
    assert!(leftovers(&dir).is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_cancel_mid_upload_ends_the_session_and_drops_the_part() {
    let (rx, dir) = receiver("cancel", true);
    let port = serve_loopback(&rx);
    let (session, tokens) = tokens(&over_tcp(
        port,
        &offer(&[("f", "big.bin", &[7u8; 100], None)], ""),
    ));
    let mut upload = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
    let target = upload_target(&session, "f", &tokens["f"]);
    upload
        .write_all(
            format!("POST {target} HTTP/1.1\r\nContent-Length: 100\r\n\r\n0123456789").as_bytes(),
        )
        .expect("write");
    wait_for(|| {
        leftovers(&dir)
            .iter()
            .any(|p| p.to_string_lossy().ends_with(".part"))
    });
    let cancel = over_tcp(
        port,
        &post(
            &format!("/api/localsend/v2/cancel?sessionId={session}"),
            b"",
        ),
    );
    assert!(cancel.starts_with("HTTP/1.1 200"), "{cancel}");
    assert_eq!(last_end(&rx), Some(End::Cancelled));
    drop(upload);
    wait_for(|| leftovers(&dir).is_empty());
    let late = over_tcp(port, &post(&target, &[7u8; 100]));
    assert!(late.starts_with("HTTP/1.1 403"), "{late}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_message_is_kept_in_memory_and_answered_204() {
    let (rx, dir) = receiver("msg", true);
    let reply = answered(&rx, message("hello there"), true);
    assert!(reply.starts_with("HTTP/1.1 204"), "{reply}");
    assert_eq!(last_end(&rx), Some(End::Message("hello there".to_owned())));
    let Some(Ev::Offered(view)) = events(&rx).first().cloned() else {
        panic!("no offer")
    };
    assert!(view.asking, "a message always asks, even with auto-accept");
    assert_eq!((view.files, view.text.as_deref()), (0, Some("hello there")));
    assert!(leftovers(&dir).is_empty());
}

#[test]
fn a_declined_offer_is_403_and_frees_the_slot() {
    let (rx, _dir) = receiver("decline", false);
    let reply = answered(&rx, offer(&[("f", "f.bin", b"x", None)], ""), false);
    assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
    assert_eq!(last_end(&rx), Some(End::Declined));
    assert_eq!(lock_slot(&rx), None);
}

#[test]
fn a_sender_cancel_releases_the_waiting_offer() {
    let (rx, _dir) = receiver("pending-cancel", false);
    let worker = {
        let rx = Arc::clone(&rx);
        thread::spawn(move || call(&rx, PHONE, false, offer(&[("f", "f.bin", b"x", None)], "")))
    };
    wait_for(|| matches!(lock_slot(&rx), Some(true)));
    let foreign = call(&rx, OTHER, false, post("/api/localsend/v2/cancel", b""));
    assert!(foreign.starts_with("HTTP/1.1 200"));
    assert_eq!(
        lock_slot(&rx),
        Some(true),
        "another address cannot cancel it"
    );
    call(&rx, PHONE, false, post("/api/localsend/v2/cancel", b""));
    assert!(worker.join().expect("prepare").starts_with("HTTP/1.1 403"));
    assert_eq!(last_end(&rx), Some(End::Cancelled));
}

#[test]
fn a_wrong_pin_is_401_and_the_fourth_try_is_429() {
    let (rx, _dir) = receiver("pin", true);
    rx.host().settings.lock().unwrap().pin = "1234".to_owned();
    let file = [("f", "f.bin", b"x".as_slice(), None)];
    assert!(call(&rx, PHONE, false, offer(&file, "")).starts_with("HTTP/1.1 401"));
    for _ in 0..3 {
        assert!(call(&rx, PHONE, false, offer(&file, "?pin=0000")).starts_with("HTTP/1.1 401"));
    }
    assert!(call(&rx, PHONE, false, offer(&file, "?pin=1234")).starts_with("HTTP/1.1 429"));
    assert!(call(&rx, OTHER, false, offer(&file, "?pin=1234")).starts_with("HTTP/1.1 200"));
}

#[test]
fn hostile_names_stay_inside_the_save_folder() {
    let (rx, dir) = receiver("names", true);
    let files = [
        ("a", "../../evil/../x.txt", b"1".as_slice(), None),
        ("b", "C:\\Windows\\CON.ini", b"2".as_slice(), None),
    ];
    let (session, tokens) = tokens(&call(&rx, PHONE, false, offer(&files, "")));
    for id in ["a", "b"] {
        let reply = call(
            &rx,
            PHONE,
            false,
            post(&upload_target(&session, id, &tokens[id]), b"1"),
        );
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    }
    assert_eq!(
        leftovers(&dir),
        [
            dir.join("C_").join("Windows").join("_CON.ini"),
            dir.join("evil").join("x.txt")
        ]
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_second_offer_while_busy_is_409() {
    let (rx, _dir) = receiver("busy", false);
    let worker = {
        let rx = Arc::clone(&rx);
        thread::spawn(move || call(&rx, PHONE, false, offer(&[("f", "f.bin", b"x", None)], "")))
    };
    wait_for(|| matches!(lock_slot(&rx), Some(true)));
    assert!(
        call(&rx, OTHER, false, offer(&[("g", "g.bin", b"y", None)], ""))
            .starts_with("HTTP/1.1 409")
    );
    rx.answer(slot_id(&rx).expect("offer"), false);
    worker.join().expect("prepare");
    rx.host().busy.store(true, Ordering::SeqCst);
    assert!(
        call(&rx, OTHER, false, offer(&[("g", "g.bin", b"y", None)], ""))
            .starts_with("HTTP/1.1 409")
    );
    assert_eq!(lock_slot(&rx), None, "a refused offer frees the slot");
}

#[test]
fn uploads_need_the_session_token_and_address() {
    let (rx, dir) = receiver("token", true);
    let (session, tokens) = tokens(&call(
        &rx,
        PHONE,
        false,
        offer(&[("f", "f.bin", b"x", None)], ""),
    ));
    let wrong = call(
        &rx,
        PHONE,
        false,
        post(&upload_target(&session, "f", "nope"), b"x"),
    );
    assert!(wrong.starts_with("HTTP/1.1 403"), "{wrong}");
    let elsewhere = call(
        &rx,
        OTHER,
        false,
        post(&upload_target(&session, "f", &tokens["f"]), b"x"),
    );
    assert!(elsewhere.starts_with("HTTP/1.1 403"), "{elsewhere}");
    let missing = call(
        &rx,
        PHONE,
        false,
        post("/api/localsend/v2/upload?sessionId=x", b"x"),
    );
    assert!(missing.starts_with("HTTP/1.1 400"), "{missing}");
    assert!(leftovers(&dir).is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn over_announced_https_plain_transfers_are_refused() {
    let (rx, _dir) = receiver("https", true);
    rx.host().https.store(true, Ordering::SeqCst);
    let plain = call(&rx, PHONE, false, offer(&[("f", "f.bin", b"x", None)], ""));
    assert!(plain.starts_with("HTTP/1.1 403"), "{plain}");
    assert!(events(&rx).is_empty(), "never reaches the user");
    assert!(
        call(
            &rx,
            PHONE,
            false,
            post("/api/localsend/v2/cancel?sessionId=s", b"")
        )
        .starts_with("HTTP/1.1 403")
    );
    assert!(
        call(&rx, PHONE, true, offer(&[("f", "f.bin", b"x", None)], ""))
            .starts_with("HTTP/1.1 200")
    );
    let mut conn = Mem {
        input: Cursor::new(b"GET /api/localsend/v2/info HTTP/1.1\r\n\r\n".to_vec()),
        output: Vec::new(),
    };
    let req = read_request(&mut conn).expect("head");
    assert!(
        rx.serve(
            &mut conn,
            Peer {
                ip: PHONE,
                tls: false
            },
            req
        )
        .is_some(),
        "other routes are the caller's"
    );
}

#[test]
fn an_offer_fails_without_room_a_folder_or_the_setting() {
    let (rx, _dir) = receiver("room", true);
    rx.host().free.store(1, Ordering::SeqCst);
    assert!(
        call(&rx, PHONE, false, offer(&[("f", "f.bin", b"xy", None)], ""))
            .starts_with("HTTP/1.1 500")
    );
    assert_eq!(last_end(&rx), Some(End::Failed(NO_SPACE)));
    rx.host().settings.lock().unwrap().dir = None;
    assert!(
        call(&rx, PHONE, false, offer(&[("f", "f.bin", b"xy", None)], ""))
            .starts_with("HTTP/1.1 500")
    );
    assert_eq!(last_end(&rx), Some(End::Failed(SAVE_DIR_FAILED)));
    rx.host().settings.lock().unwrap().enabled = false;
    assert!(
        call(&rx, PHONE, false, offer(&[("f", "f.bin", b"xy", None)], ""))
            .starts_with("HTTP/1.1 403")
    );
    assert_eq!(lock_slot(&rx), None);
}

#[test]
fn a_quiet_session_expires_and_a_foreign_cancel_goes_to_the_host() {
    let (rx, _dir) = receiver("idle", true);
    tokens(&call(
        &rx,
        PHONE,
        false,
        offer(&[("f", "f.bin", b"x", None)], ""),
    ));
    if let Some(Slot::Active(a)) = rx.lock().slot.as_mut() {
        a.heard = Instant::now().checked_sub(IDLE_FOR).expect("clock");
    }
    rx.tick();
    assert_eq!(last_end(&rx), Some(End::Failed(STALLED)));
    assert_eq!(lock_slot(&rx), None);
    call(
        &rx,
        PHONE,
        false,
        post("/api/localsend/v2/cancel?sessionId=theirs", b""),
    );
    assert_eq!(
        events(&rx).last(),
        Some(&Ev::Remote(PHONE, "theirs".to_owned()))
    );
}

#[test]
fn the_sender_hears_of_a_stop_by_the_user() {
    let (rx, _dir) = receiver("stop", true);
    let (session, _) = tokens(&call(
        &rx,
        PHONE,
        false,
        offer(&[("f", "f.bin", b"x", None)], ""),
    ));
    let id = slot_id(&rx).expect("a session");
    assert_eq!(rx.stop(id + 1), None, "a stale card stops nothing");
    let stopped = rx.stop(id).expect("a session ran");
    assert_eq!(
        stopped,
        Stopped {
            ip: PHONE,
            port: 53317,
            https: true,
            session
        }
    );
    assert_eq!(lock_slot(&rx), None);
}

#[test]
fn a_modified_time_is_read_from_rfc3339() {
    let offer = FileOffer {
        file_name: "x".to_owned(),
        size: 0,
        file_type: String::new(),
        sha256: None,
        preview: None,
        metadata: Some(Metadata {
            modified: Some("2024-05-01T10:20:30.5Z".to_owned()),
        }),
    };
    let time = modified(&offer).expect("parsed");
    assert_eq!(
        time.duration_since(SystemTime::UNIX_EPOCH)
            .expect("after epoch")
            .as_secs(),
        1_714_558_830
    );
}

/// A parsed `prepare-upload` body offering one file.
fn prepared() -> Prepare {
    serde_json::from_value(serde_json::json!({
        "info": { "alias": "Pixel", "port": 53317 },
        "files": { "f": { "id": "f", "fileName": "f.bin", "size": 1 } }
    }))
    .expect("prepare")
}

#[test]
fn a_cancel_or_a_stop_during_activation_frees_the_slot_and_never_opens() {
    let (rx, dir) = receiver("activation", false);
    let id = rx.claim(PHONE).expect("slot");
    if let Some(Slot::Pending(p)) = rx.lock().slot.as_mut() {
        p.answer = Some(true);
        p.cancelled = true;
    }
    assert_eq!(rx.open(id, prepared(), Some(dir.clone())), Err(403));
    assert_eq!(last_end(&rx), Some(End::Cancelled));
    assert_eq!(
        lock_slot(&rx),
        None,
        "a cancelled activation frees the slot"
    );

    let id = rx.claim(PHONE).expect("the slot is free again");
    rx.answer(id, true);
    rx.stop(id);
    assert_eq!(rx.open(id, prepared(), Some(dir.clone())), Err(403));
    assert_eq!(
        last_end(&rx),
        Some(End::Declined),
        "Stop between Accept and activation"
    );
    assert_eq!(lock_slot(&rx), None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_sender_that_hangs_up_while_asked_cancels_its_offer() {
    let (rx, _dir) = receiver("hangup", false);
    let port = serve_loopback(&rx);
    let mut stays = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
    stays
        .write_all(&offer(&[("f", "f.bin", b"x", None)], ""))
        .expect("offer");
    wait_for(|| matches!(lock_slot(&rx), Some(true)));
    thread::sleep(PROBE_EVERY * 3);
    assert_eq!(
        lock_slot(&rx),
        Some(true),
        "a sender still waiting for the answer keeps its offer"
    );
    drop(stays);
    wait_for(|| lock_slot(&rx).is_none());
    assert_eq!(last_end(&rx), Some(End::Cancelled));
    let next = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
    (&next)
        .write_all(&offer(&[("g", "g.bin", b"y", None)], ""))
        .expect("offer");
    wait_for(|| matches!(lock_slot(&rx), Some(true)));
    rx.answer(slot_id(&rx).expect("offer"), false);
}

#[test]
fn an_answer_or_stop_for_another_offer_changes_nothing() {
    let (rx, _dir) = receiver("stale", false);
    let id = rx.claim(PHONE).expect("slot");
    rx.answer(id + 1, true);
    rx.answer(id - 1, false);
    assert_eq!(rx.stop(id + 1), None);
    let Some(Slot::Pending(p)) = &rx.lock().slot else {
        panic!("still waiting")
    };
    assert_eq!((p.id, p.answer), (id, None));
}

#[test]
fn a_refused_offer_is_answered_before_its_body_is_read() {
    let (rx, _dir) = receiver("unread", true);
    // A body far past the limit that never arrives: only an answer from the head is possible.
    let huge =
        b"POST /api/localsend/v2/prepare-upload HTTP/1.1\r\nContent-Length: 100000000\r\n\r\n"
            .to_vec();
    rx.host().settings.lock().unwrap().enabled = false;
    assert!(call(&rx, PHONE, false, huge.clone()).starts_with("HTTP/1.1 403"));
    rx.host().settings.lock().unwrap().enabled = true;
    rx.host().settings.lock().unwrap().pin = "1234".to_owned();
    assert!(call(&rx, PHONE, false, huge.clone()).starts_with("HTTP/1.1 401"));
    rx.host().settings.lock().unwrap().pin = String::new();
    rx.claim(OTHER).expect("slot");
    assert!(call(&rx, PHONE, false, huge).starts_with("HTTP/1.1 409"));
}

#[test]
fn offers_are_capped_in_files_name_length_and_memory() {
    let (rx, _dir) = receiver("caps", true);
    let many: Vec<(String, String)> = (0..=FILES_MAX)
        .map(|i| (format!("{i}"), format!("{i}.bin")))
        .collect();
    let files: Vec<(&str, &str, &[u8], Option<String>)> = many
        .iter()
        .map(|(id, name)| (id.as_str(), name.as_str(), b"".as_slice(), None))
        .collect();
    assert!(call(&rx, PHONE, false, offer(&files, "")).starts_with("HTTP/1.1 413"));
    let long = "a".repeat(NAME_MAX + 1);
    assert!(
        call(&rx, PHONE, false, offer(&[("f", &long, b"x", None)], "")).starts_with("HTTP/1.1 400")
    );
    assert_eq!(lock_slot(&rx), None);
    let first = rx.hold(Length::Fixed(PREPARE_MAX as u64)).expect("first");
    let second = rx.hold(Length::Chunked).expect("second");
    assert!(
        rx.hold(Length::Fixed(1)).is_none(),
        "all of the budget is held"
    );
    drop(first);
    assert!(rx.hold(Length::Fixed(1)).is_some());
    drop(second);
    assert_eq!(rx.metadata.load(Ordering::SeqCst), 0);
}

#[test]
fn a_declined_sender_is_muted_for_a_minute() {
    let (rx, _dir, skew) = clocked("mute", false);
    let file = [("f", "f.bin", b"x".as_slice(), None)];
    assert!(answered(&rx, offer(&file, ""), false).starts_with("HTTP/1.1 403"));
    let offers = events(&rx).len();
    assert!(call(&rx, PHONE, false, offer(&file, "")).starts_with("HTTP/1.1 403"));
    assert_eq!(
        events(&rx).len(),
        offers,
        "a muted offer never reaches the user"
    );
    skew.store(61, Ordering::SeqCst);
    assert!(answered(&rx, offer(&file, ""), true).starts_with("HTTP/1.1 200"));
}

#[test]
fn a_sender_whose_offers_are_not_accepted_is_muted_but_accepted_ones_do_not_count() {
    let mut st = State::default();
    let now = Instant::now();
    for _ in 0..OFFER_BURST * 3 {
        assert!(!st.count_offer(PHONE, now));
        st.refund_offer(PHONE);
    }
    for _ in 0..OFFER_BURST {
        assert!(!st.count_offer(OTHER, now));
    }
    assert!(st.count_offer(OTHER, now), "the sixth unanswered offer");
    assert!(st.muted(OTHER, now));
    assert!(!st.muted(PHONE, now), "only that sender");
    assert!(!st.muted(OTHER, now + MUTE_FOR + Duration::from_secs(1)));
}

#[test]
fn a_phone_sending_one_accepted_offer_after_another_is_never_muted() {
    let (rx, _dir) = receiver("often", true);
    let file = [("f", "f.bin", b"x".as_slice(), None)];
    for _ in 0..OFFER_BURST * 3 {
        assert!(call(&rx, PHONE, false, offer(&file, "")).starts_with("HTTP/1.1 200"));
        if let Some(id) = slot_id(&rx) {
            rx.stop(id);
        }
    }
}

#[test]
fn wrong_pins_from_everyone_lock_every_try_until_the_window_passes() {
    let (rx, _dir, skew) = clocked("pin-budget", true);
    rx.host().settings.lock().unwrap().pin = "1234".to_owned();
    let file = [("f", "f.bin", b"x".as_slice(), None)];
    let ip = |n: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, n));
    for n in 0..PIN_BUDGET {
        let from = ip(u8::try_from(n / PIN_TRIES).expect("small"));
        assert!(call(&rx, from, false, offer(&file, "?pin=0000")).starts_with("HTTP/1.1 401"));
    }
    assert!(call(&rx, ip(200), false, offer(&file, "?pin=1234")).starts_with("HTTP/1.1 429"));
    skew.store(PIN_FORGET.as_secs() + 1, Ordering::SeqCst);
    assert!(call(&rx, ip(200), false, offer(&file, "?pin=1234")).starts_with("HTTP/1.1 200"));
}

#[test]
fn the_per_address_tables_stay_bounded_and_drop_the_oldest() {
    let mut table = Peers::new();
    let start = Instant::now();
    for n in 0..300_u32 {
        let ip = IpAddr::V4(Ipv4Addr::from(n));
        remember(
            &mut table,
            ip,
            (1, start + Duration::from_secs(u64::from(n))),
        );
    }
    assert_eq!(table.len(), PEERS_MAX);
    assert!(!table.contains_key(&IpAddr::V4(Ipv4Addr::from(0))));
    assert!(table.contains_key(&IpAddr::V4(Ipv4Addr::from(299))));
}

#[test]
fn pins_compare_whole_and_regardless_of_length() {
    assert!(same("1234", "1234"));
    assert!(!same("1234", "12345"));
    assert!(!same("", "1234"));
    assert!(!same("1235", "1234"));
}

#[test]
fn turning_receiving_off_withdraws_the_offer_and_ends_the_session() {
    let (rx, _dir) = receiver("off", false);
    let worker = {
        let rx = Arc::clone(&rx);
        thread::spawn(move || call(&rx, PHONE, false, offer(&[("f", "f.bin", b"x", None)], "")))
    };
    wait_for(|| matches!(lock_slot(&rx), Some(true)));
    rx.host().settings.lock().unwrap().enabled = false;
    rx.tick();
    assert!(worker.join().expect("prepare").starts_with("HTTP/1.1 403"));
    assert_eq!(lock_slot(&rx), None);

    rx.host().settings.lock().unwrap().enabled = true;
    rx.host().settings.lock().unwrap().auto_accept = true;
    let (session, tokens) = tokens(&call(
        &rx,
        OTHER,
        false,
        offer(&[("f", "f.bin", b"x", None)], ""),
    ));
    rx.host().settings.lock().unwrap().enabled = false;
    rx.tick();
    assert_eq!(last_end(&rx), Some(End::Cancelled));
    assert_eq!(lock_slot(&rx), None);
    let late = call(
        &rx,
        OTHER,
        false,
        post(&upload_target(&session, "f", &tokens["f"]), b"x"),
    );
    assert!(late.starts_with("HTTP/1.1 403"), "{late}");
}

#[test]
fn a_file_finished_after_a_stop_is_never_published() {
    let (rx, dir) = receiver("late", true);
    fs::create_dir_all(&dir).expect("dir");
    let job = Job {
        id: 999,
        file: "f".to_owned(),
        offer: FileOffer {
            file_name: "sub/late.bin".to_owned(),
            size: 2,
            file_type: String::new(),
            sha256: None,
            preview: None,
            metadata: None,
        },
        dir: dir.clone(),
        stop: Arc::default(),
    };
    let mut conn = Mem::new(post("/x", b"ok"));
    let mut req = read_request(&mut conn).expect("head");
    let (outcome, counted) = rx.save(&job, req.body(&mut conn));
    assert!(
        matches!(outcome, Outcome::Stopped),
        "no session holds the slot"
    );
    assert_eq!(counted, 2);
    assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    assert!(!dir.join("sub").exists(), "the folder made for it goes too");
    let _ = fs::remove_dir_all(&dir);
}
