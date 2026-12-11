//! Sending tray items to a phone that runs the LocalSend app (protocol v2), with no LocalSend installed on this PC:
//! multicast discovery, the small HTTP server phones answer an announcement with (`register`), and the upload in
//! [`send`]. Receiving is out of scope: `prepare-upload` from a phone is declined.

mod dto;
pub mod send;
mod server;

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub use dto::DeviceInfo;
use vnotch_core::agents::endpoint::token_hex;

use crate::log;

/// The LocalSend multicast group.
pub const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 167);
/// The LocalSend multicast port, and the HTTP port a device announces without one.
pub const PORT: u16 = 53317;
/// The error when there is no usable local network.
const NO_NETWORK: &str = "clipboard.sendNoNetwork";
/// The error when another app holds the multicast port.
const PORT_BUSY: &str = "clipboard.sendPortBusy";
/// A device not heard from for this long drops out of the menu.
const SEEN_FOR: Duration = Duration::from_secs(300);
/// Devices the menu lists at most.
const MAX_PHONES: usize = 5;
/// How long the UDP thread blocks before it checks whether to stop.
const READ_TIMEOUT: Duration = Duration::from_millis(500);
/// How long the folded pill keeps a finished or failed send.
const PILL_HOLD: Duration = Duration::from_secs(3);

/// A LocalSend device heard on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phone {
    /// Stable for one fingerprint while discovery runs; the card menu's action carries it.
    pub id: u64,
    /// The name the device shows.
    pub alias: String,
    /// Where it answers.
    pub ip: Ipv4Addr,
    /// Its HTTP(S) port.
    pub port: u16,
    /// Whether it speaks HTTPS (the LocalSend default).
    pub https: bool,
}

/// Devices heard, by fingerprint, with when they were last heard.
#[derive(Default)]
struct Store {
    seen: HashMap<String, (Phone, Instant)>,
    next_id: u64,
}

impl Store {
    /// Records `info` heard from `ip`: a known fingerprint keeps its id, a new one gets the next.
    fn upsert(&mut self, info: &DeviceInfo, ip: Ipv4Addr) {
        self.seen.retain(|_, (_, at)| at.elapsed() < SEEN_FOR);
        let id = if let Some((phone, _)) = self.seen.get(&info.fingerprint) {
            phone.id
        } else {
            self.next_id += 1;
            self.next_id
        };
        let phone = Phone {
            id,
            alias: info.alias.clone(),
            ip,
            port: if info.port == 0 { PORT } else { info.port },
            https: info.protocol != "http",
        };
        self.seen
            .insert(info.fingerprint.clone(), (phone, Instant::now()));
    }

    /// The devices heard in the last [`SEEN_FOR`], most recent first, at most [`MAX_PHONES`].
    fn recent(&self) -> Vec<Phone> {
        let mut seen: Vec<_> = self
            .seen
            .values()
            .filter(|(_, at)| at.elapsed() < SEEN_FOR)
            .collect();
        seen.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        seen.into_iter()
            .take(MAX_PHONES)
            .map(|(phone, _)| phone.clone())
            .collect()
    }
}

fn lock(store: &Mutex<Store>) -> MutexGuard<'_, Store> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Discovery while the tray is open: the multicast listener and the `register` server run on their own threads until
/// this is dropped.
pub struct Discovery {
    me: DeviceInfo,
    socket: UdpSocket,
    store: Arc<Mutex<Store>>,
    stop: Arc<AtomicBool>,
}

impl Discovery {
    /// Joins the multicast group on the LAN address and starts the listener and the server.
    ///
    /// # Errors
    /// An `i18n` key: `clipboard.sendNoNetwork` or `clipboard.sendPortBusy`.
    pub fn start() -> Result<Self, &'static str> {
        let lan = lan_ip().ok_or(NO_NETWORK)?;
        // shortcut: no SO_REUSEADDR (std has none); fails when another LocalSend app on this PC holds 53317.
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT)).map_err(|_| PORT_BUSY)?;
        socket
            .join_multicast_v4(&GROUP, &lan)
            .map_err(|_| NO_NETWORK)?;
        socket
            .set_read_timeout(Some(READ_TIMEOUT))
            .map_err(|_| NO_NETWORK)?;
        let listener = TcpListener::bind((lan, 0)).map_err(|_| NO_NETWORK)?;
        listener.set_nonblocking(true).map_err(|_| NO_NETWORK)?;
        let port = listener.local_addr().map_err(|_| NO_NETWORK)?.port();
        let discovery = Self {
            me: identity(port).ok_or(NO_NETWORK)?,
            socket,
            store: Arc::default(),
            stop: Arc::default(),
        };
        discovery.spawn_threads(listener)?;
        log::info(
            "LOCALSEND",
            &format!("discovery on {lan}, http port {port}"),
        );
        Ok(discovery)
    }

    fn spawn_threads(&self, listener: TcpListener) -> Result<(), &'static str> {
        let udp = self.socket.try_clone().map_err(|_| NO_NETWORK)?;
        let fingerprint = self.me.fingerprint.clone();
        let (store, stop) = (Arc::clone(&self.store), Arc::clone(&self.stop));
        thread::Builder::new()
            .name("vnotch-localsend-udp".to_owned())
            .spawn(move || listen(&udp, &fingerprint, &store, &stop))
            .map_err(|_| NO_NETWORK)?;
        let me = self.me.clone();
        let (store, stop) = (Arc::clone(&self.store), Arc::clone(&self.stop));
        thread::Builder::new()
            .name("vnotch-localsend-http".to_owned())
            .spawn(move || server::run(&listener, &me, &store, &stop))
            .map_err(|_| NO_NETWORK)?;
        Ok(())
    }

    /// Announces this PC three times on a short thread; devices answer with `register`.
    pub fn announce(&self) {
        let me = DeviceInfo {
            announce: Some(true),
            ..self.me.clone()
        };
        let (Ok(json), Ok(socket)) = (serde_json::to_vec(&me), self.socket.try_clone()) else {
            log::info("LOCALSEND", "announce skipped: socket unavailable");
            return;
        };
        let spawned = thread::Builder::new()
            .name("vnotch-localsend-announce".to_owned())
            .spawn(move || {
                for pause in [100, 400, 0] {
                    if let Err(e) = socket.send_to(&json, (GROUP, PORT)) {
                        log::info("LOCALSEND", &format!("announce failed: {e}"));
                    }
                    thread::sleep(Duration::from_millis(pause));
                }
            });
        if let Err(e) = spawned {
            log::info("LOCALSEND", &format!("announce thread failed: {e}"));
        }
    }

    /// The devices to offer, most recently heard first.
    #[must_use]
    pub fn phones(&self) -> Vec<Phone> {
        lock(&self.store).recent()
    }

    /// This PC as LocalSend sees it.
    #[must_use]
    pub fn me(&self) -> DeviceInfo {
        self.me.clone()
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The IPv4 address the route to the multicast group leaves from; connecting a UDP socket sends nothing.
fn lan_ip() -> Option<Ipv4Addr> {
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    probe.connect((GROUP, PORT)).ok()?;
    match probe.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() => {
            Some(ip)
        }
        _ => None,
    }
}

/// This PC's device info on `port`, with a fresh random fingerprint.
fn identity(port: u16) -> Option<DeviceInfo> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    let alias = std::env::var("COMPUTERNAME")
        .ok()
        .filter(|a| !a.trim().is_empty())
        .unwrap_or_else(|| "V-Notch".to_owned());
    Some(DeviceInfo {
        alias,
        version: "2.1".to_owned(),
        device_model: Some("Windows".to_owned()),
        device_type: Some("desktop".to_owned()),
        fingerprint: token_hex(&bytes),
        port,
        protocol: "http".to_owned(),
        download: false,
        announce: None,
    })
}

/// The multicast listener: every datagram until `stop`.
fn listen(socket: &UdpSocket, me: &str, store: &Mutex<Store>, stop: &AtomicBool) {
    let mut buf = [0u8; 4096];
    while !stop.load(Ordering::Acquire) {
        match socket.recv_from(&mut buf) {
            Ok((n, from)) => handle_datagram(&buf[..n], from, me, store),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            // A reset after an ICMP error and the like: wait instead of spinning.
            Err(_) => thread::sleep(READ_TIMEOUT),
        }
    }
}

/// Records the device a datagram announces; ours, invalid JSON and non-IPv4 senders are ignored. Never answers.
fn handle_datagram(bytes: &[u8], from: SocketAddr, me: &str, store: &Mutex<Store>) {
    let SocketAddr::V4(from) = from else {
        return;
    };
    let Ok(info) = serde_json::from_slice::<DeviceInfo>(bytes) else {
        return;
    };
    if info.fingerprint.is_empty() || info.fingerprint == me {
        return;
    }
    lock(store).upsert(&info, *from.ip());
}

/// One thing to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// A file; `name` is the name the phone saves it under (`folder/sub/file` for a folder's files).
    File {
        path: PathBuf,
        name: String,
        size: u64,
    },
    /// A text message.
    Text(String),
}

/// What a send carries: the exported files (a folder's files one by one), or `text` when nothing was exported.
#[must_use]
pub fn items(exports: &[String], text: Option<&str>) -> Vec<Item> {
    let mut out = Vec::new();
    for export in exports {
        let path = Path::new(export);
        let Ok(meta) = fs::metadata(path) else {
            continue;
        };
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if meta.is_dir() {
            walk(path, &name, &mut out);
        } else {
            out.push(Item::File {
                path: path.to_path_buf(),
                name,
                size: meta.len(),
            });
        }
    }
    if exports.is_empty()
        && let Some(text) = text.filter(|t| !t.is_empty())
    {
        out.push(Item::Text(text.to_owned()));
    }
    out
}

/// The files under `dir`, named `prefix/relative/path`; unreadable entries and links are skipped.
fn walk(dir: &Path, prefix: &str, out: &mut Vec<Item>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = format!("{prefix}/{}", entry.file_name().to_string_lossy());
        let path = entry.path();
        if kind.is_dir() {
            walk(&path, &name, out);
        } else if kind.is_file()
            && let Ok(meta) = entry.metadata()
        {
            out.push(Item::File {
                path,
                name,
                size: meta.len(),
            });
        }
    }
}

/// What the folded pill shows of a send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendPill {
    /// The device's name.
    pub alias: String,
    /// Where the send is.
    pub state: SendState,
}

/// The stage of a send, for the folded pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendState {
    /// Waiting for the phone to accept.
    Waiting,
    /// Uploading, in percent.
    Progress(u8),
    /// Sent.
    Done,
    /// Declined or failed.
    Failed,
}

/// The send the folded pill shows, and when it was set.
static PILL: Mutex<Option<(SendPill, Instant)>> = Mutex::new(None);

/// The tray publishes its send for the folded pill (`None` clears it).
pub fn set_pill(pill: Option<SendPill>) {
    *PILL.lock().unwrap_or_else(PoisonError::into_inner) = pill.map(|p| (p, Instant::now()));
}

/// The send the folded pill shows; a finished or failed send goes away [`PILL_HOLD`] after it ended.
#[must_use]
pub fn pill_state() -> Option<SendPill> {
    current(
        &mut PILL.lock().unwrap_or_else(PoisonError::into_inner),
        Instant::now(),
    )
}

fn current(slot: &mut Option<(SendPill, Instant)>, now: Instant) -> Option<SendPill> {
    let expired = slot.as_ref().is_some_and(|(pill, at)| {
        matches!(pill.state, SendState::Done | SendState::Failed)
            && now.duration_since(*at) >= PILL_HOLD
    });
    if expired {
        *slot = None;
    }
    slot.as_ref().map(|(pill, _)| pill.clone())
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddrV4;

    use super::*;

    fn announcement(fingerprint: &str) -> Vec<u8> {
        format!(
            r#"{{"alias":"Pixel","version":"2.1","fingerprint":"{fingerprint}","port":53317,"protocol":"https","download":false,"announce":true}}"#
        )
        .into_bytes()
    }

    fn from() -> SocketAddr {
        SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 50), PORT))
    }

    #[test]
    fn an_announcement_adds_a_phone_and_keeps_its_id() {
        let store = Mutex::new(Store::default());
        handle_datagram(&announcement("a"), from(), "me", &store);
        let first = lock(&store).recent();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].ip, Ipv4Addr::new(192, 168, 1, 50));
        assert!(first[0].https);
        handle_datagram(&announcement("a"), from(), "me", &store);
        assert_eq!(lock(&store).recent(), first);
    }

    #[test]
    fn our_own_announcement_is_ignored() {
        let store = Mutex::new(Store::default());
        handle_datagram(&announcement("me"), from(), "me", &store);
        handle_datagram(b"not json", from(), "me", &store);
        assert_eq!(lock(&store).recent(), []);
    }

    #[test]
    fn a_finished_send_leaves_the_pill_after_three_seconds() {
        let start = Instant::now();
        let done = |state| {
            Some((
                SendPill {
                    alias: "Pixel".to_owned(),
                    state,
                },
                start,
            ))
        };
        let mut slot = done(SendState::Done);
        assert!(current(&mut slot, start + Duration::from_millis(2900)).is_some());
        assert!(current(&mut slot, start + PILL_HOLD).is_none());
        let mut slot = done(SendState::Progress(40));
        assert!(current(&mut slot, start + PILL_HOLD * 10).is_some());
    }

    #[test]
    fn items_walk_folders_and_fall_back_to_text() {
        let dir = std::env::temp_dir().join(format!("vnotch-ls-items-{}", std::process::id()));
        let sub = dir.join("Docs").join("a");
        fs::create_dir_all(&sub).expect("dirs");
        fs::write(sub.join("x.txt"), b"abc").expect("write");
        let items = items(
            &[dir.join("Docs").to_string_lossy().into_owned()],
            Some("t"),
        );
        assert_eq!(items.len(), 1);
        assert!(matches!(&items[0], Item::File { name, size: 3, .. } if name == "Docs/a/x.txt"));
        assert_eq!(
            super::items(&[], Some("hi")),
            vec![Item::Text("hi".to_owned())]
        );
        assert_eq!(super::items(&[], Some("")), []);
        let _ = fs::remove_dir_all(&dir);
    }
}
