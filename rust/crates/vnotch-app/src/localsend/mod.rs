//! LocalSend (protocol v2) with phones and PCs that run the LocalSend app, with no LocalSend installed on this PC:
//! multicast discovery, the server devices answer an announcement with (`register`) and send files to (the receive
//! side lives in [`vnotch_core::localsend`]), the /24 scan in [`scan`] for when the firewall drops both, and the
//! upload in [`send`].

mod cert;
mod dto;
pub mod hub;
pub mod incoming;
mod scan;
pub mod send;
mod server;

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub use dto::DeviceInfo;
use vnotch_core::agents::endpoint::token_hex;
use vnotch_core::clipboard::model::DEFAULT_MAX_IMPORT_ITEMS;

use socket2::{Domain, Protocol, SockRef, Socket, Type};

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
    /// What kind of device it says it is.
    pub kind: DeviceKind,
    /// Its model name, when it tells.
    pub model: Option<String>,
}

/// The kind of device, from LocalSend's `deviceType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Mobile,
    Desktop,
    Web,
    Headless,
    Server,
    Unknown,
}

impl DeviceKind {
    /// The kind a `deviceType` names; anything else (or nothing) is [`Self::Unknown`].
    fn parse(device_type: Option<&str>) -> Self {
        match device_type {
            Some("mobile") => Self::Mobile,
            Some("desktop") => Self::Desktop,
            Some("web") => Self::Web,
            Some("headless") => Self::Headless,
            Some("server") => Self::Server,
            _ => Self::Unknown,
        }
    }
}

/// The next device id, never reused while the process runs.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Devices heard, by fingerprint, with when they were last heard.
#[derive(Default)]
struct Store {
    seen: HashMap<String, (Phone, Instant)>,
}

impl Store {
    /// Records `info` heard from `ip`: a known fingerprint keeps its id, a new one gets the next.
    fn upsert(&mut self, info: &DeviceInfo, ip: Ipv4Addr) {
        self.seen.retain(|_, (_, at)| at.elapsed() < SEEN_FOR);
        let id = self.seen.get(&info.fingerprint).map_or_else(
            || NEXT_ID.fetch_add(1, Ordering::Relaxed),
            |(phone, _)| phone.id,
        );
        let phone = Phone {
            id,
            alias: info.alias.clone(),
            ip,
            port: if info.port == 0 { PORT } else { info.port },
            https: info.protocol != "http",
            kind: DeviceKind::parse(info.device_type.as_deref()),
            model: info.device_model.clone().filter(|m| !m.trim().is_empty()),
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
    /// The private IPv4 addresses the group was joined on and announcements leave from.
    lans: Vec<Ipv4Addr>,
    store: Arc<Mutex<Store>>,
    stop: Arc<AtomicBool>,
    /// Stops the multicast listener of the current network alone; [`Self::renew`] replaces it.
    udp_stop: Arc<AtomicBool>,
    scanning: Arc<AtomicBool>,
}

impl Discovery {
    /// Joins the multicast group on the LAN address and starts the listener and the server.
    ///
    /// # Errors
    /// An `i18n` key: `clipboard.sendNoNetwork` or `clipboard.sendPortBusy`.
    pub fn start() -> Result<Self, &'static str> {
        let lans = lan_ips();
        if lans.is_empty() {
            return Err(NO_NETWORK);
        }
        let socket = bind_group(&lans)?;
        // The well-known port lets a phone's own subnet scan or a typed address find this PC.
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))
            .or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)))
            .map_err(|_| NO_NETWORK)?;
        listener.set_nonblocking(true).map_err(|_| NO_NETWORK)?;
        let port = listener.local_addr().map_err(|_| NO_NETWORK)?.port();
        let (me, tls) = identity(port).ok_or(NO_NETWORK)?;
        let discovery = Self {
            me,
            socket,
            lans,
            store: Arc::default(),
            stop: Arc::default(),
            udp_stop: Arc::default(),
            scanning: Arc::default(),
        };
        discovery.spawn_threads(listener, tls)?;
        log::info(
            "LOCALSEND",
            &format!(
                "discovery on {:?}, {} port {port}",
                discovery.lans, discovery.me.protocol
            ),
        );
        Ok(discovery)
    }

    fn spawn_threads(
        &self,
        listener: TcpListener,
        tls: Option<native_tls::TlsAcceptor>,
    ) -> Result<(), &'static str> {
        self.spawn_listen()?;
        let server = server::Server::new(self.me.clone(), Arc::clone(&self.store), tls);
        let stop = Arc::clone(&self.stop);
        thread::Builder::new()
            .name("vnotch-localsend-http".to_owned())
            .spawn(move || server::run(&listener, &server, &stop))
            .map_err(|_| NO_NETWORK)?;
        Ok(())
    }

    fn spawn_listen(&self) -> Result<(), &'static str> {
        let udp = self.socket.try_clone().map_err(|_| NO_NETWORK)?;
        let fingerprint = self.me.fingerprint.clone();
        let (store, stop) = (Arc::clone(&self.store), Arc::clone(&self.udp_stop));
        thread::Builder::new()
            .name("vnotch-localsend-udp".to_owned())
            .spawn(move || listen(&udp, &fingerprint, &store, &stop))
            .map_err(|_| NO_NETWORK)?;
        Ok(())
    }

    /// Moves discovery to this PC's current networks: joins the group there and forgets the devices heard. The
    /// `register` server keeps running, so it keeps its port.
    ///
    /// # Errors
    /// An `i18n` key: `clipboard.sendNoNetwork` or `clipboard.sendPortBusy`.
    pub fn renew(&mut self) -> Result<(), &'static str> {
        let lans = lan_ips();
        if lans.is_empty() {
            return Err(NO_NETWORK);
        }
        let socket = bind_group(&lans)?;
        self.udp_stop.store(true, Ordering::Release);
        self.udp_stop = Arc::default();
        self.socket = socket;
        self.lans = lans;
        *lock(&self.store) = Store::default();
        self.spawn_listen()?;
        log::info("LOCALSEND", &format!("discovery moved to {:?}", self.lans));
        Ok(())
    }

    /// Announces this PC three times on a short thread and scans the local /24; devices answer with `register`.
    pub fn announce(&self) {
        scan::spawn(
            &self.lans,
            self.me.clone(),
            Arc::clone(&self.store),
            Arc::clone(&self.stop),
            Arc::clone(&self.scanning),
        );
        let me = DeviceInfo {
            announce: Some(true),
            ..self.me.clone()
        };
        let (Ok(json), Ok(socket)) = (serde_json::to_vec(&me), self.socket.try_clone()) else {
            log::info("LOCALSEND", "announce skipped: socket unavailable");
            return;
        };
        let lans = self.lans.clone();
        let spawned = thread::Builder::new()
            .name("vnotch-localsend-announce".to_owned())
            .spawn(move || {
                let sock = SockRef::from(&socket);
                for pause in [100, 400, 0] {
                    // One copy per network: a copy leaves from the interface chosen, wherever the default route points.
                    for lan in &lans {
                        let sent = sock
                            .set_multicast_if_v4(lan)
                            .and_then(|()| socket.send_to(&json, (GROUP, PORT)).map(|_| ()));
                        if let Err(e) = sent {
                            log::info("LOCALSEND", &format!("announce on {lan} failed: {e}"));
                        }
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

    /// The address to type on a phone to add this PC by hand: every LAN address, with the port when it is not [`PORT`].
    #[must_use]
    pub fn address(&self) -> String {
        let port = if self.me.port == PORT {
            String::new()
        } else {
            format!(":{}", self.me.port)
        };
        let ips: Vec<String> = self.lans.iter().map(|ip| format!("{ip}{port}")).collect();
        ips.join(", ")
    }

    /// The address a phone opens (the QR code) to make this PC and the phone list each other; "" without a LAN.
    #[must_use]
    pub fn pair_url(&self) -> String {
        pair_ip(&self.lans, default_route_ip())
            .map_or_else(String::new, |ip| format!("http://{ip}:{}/", self.me.port))
    }

    /// This PC as LocalSend sees it.
    #[must_use]
    pub fn me(&self) -> DeviceInfo {
        self.me.clone()
    }

    /// Whether this PC's private addresses changed since discovery started (another Wi-Fi), which leaves its group
    /// joins and scan range stale.
    #[must_use]
    pub fn moved(&self) -> bool {
        lan_ips() != self.lans
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.udp_stop.store(true, Ordering::Release);
    }
}

/// The private IPv4 addresses of this PC. A VPN adapter (Radmin, Hamachi) can own the default multicast route, so the
/// route alone would pick a network no phone is on; the route's address is only the fallback.
fn lan_ips() -> Vec<Ipv4Addr> {
    let host = std::env::var("COMPUTERNAME").unwrap_or_default();
    let mut ips: Vec<Ipv4Addr> = (host.as_str(), 0)
        .to_socket_addrs()
        .map(|found| {
            found
                .filter_map(|a| match a.ip() {
                    IpAddr::V4(ip) if ip.is_private() => Some(ip),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    ips.sort_unstable();
    ips.dedup();
    if ips.is_empty() {
        ips.extend(route_ip());
    }
    ips
}

fn pair_ip(lans: &[Ipv4Addr], preferred: Option<Ipv4Addr>) -> Option<Ipv4Addr> {
    preferred.filter(|ip| lans.contains(ip)).or_else(|| lans.first().copied())
}

/// The IPv4 address the route to the multicast group leaves from; connecting a UDP socket sends nothing.
fn route_ip() -> Option<Ipv4Addr> {
    route_ip_to(SocketAddr::from((GROUP, PORT)))
}

fn default_route_ip() -> Option<Ipv4Addr> {
    route_ip_to(SocketAddr::from((Ipv4Addr::new(1, 1, 1, 1), 80)))
}

/// The local IPv4 address the route to `target` leaves from; connecting a UDP socket sends nothing.
fn route_ip_to(target: SocketAddr) -> Option<Ipv4Addr> {
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    probe.connect(target).ok()?;
    match probe.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() => {
            Some(ip)
        }
        _ => None,
    }
}

/// The multicast socket on the LocalSend port, joined on every address in `lans` (a failed join is skipped).
/// The address is shared, so another LocalSend app on this PC does not block it.
fn bind_group(lans: &[Ipv4Addr]) -> Result<UdpSocket, &'static str> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).map_err(|_| NO_NETWORK)?;
    socket.set_reuse_address(true).map_err(|_| PORT_BUSY)?;
    socket
        .bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)).into())
        .map_err(|_| PORT_BUSY)?;
    let joined = lans
        .iter()
        .filter(|lan| socket.join_multicast_v4(&GROUP, lan).is_ok())
        .count();
    if joined == 0 {
        return Err(NO_NETWORK);
    }
    let socket: UdpSocket = socket.into();
    socket
        .set_read_timeout(Some(READ_TIMEOUT))
        .map_err(|_| NO_NETWORK)?;
    Ok(socket)
}

/// This PC's device info on `port`, and the TLS acceptor that serves its certificate. With a usable certificate this
/// PC announces HTTPS and its fingerprint is that certificate's SHA-256, which a phone checks against the certificate
/// the acceptor serves; without one it announces plain HTTP with a random fingerprint.
fn identity(port: u16) -> Option<(DeviceInfo, Option<native_tls::TlsAcceptor>)> {
    let secure = cert::load().and_then(|cert| Some((server::acceptor(&cert)?, cert.fingerprint)));
    let (fingerprint, tls) = if let Some((tls, fingerprint)) = secure {
        (fingerprint, Some(tls))
    } else {
        // Made off this thread, so the next start announces HTTPS.
        let _ = thread::Builder::new()
            .name("vnotch-localsend-cert".to_owned())
            .spawn(|| drop(cert::load_or_create()));
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).ok()?;
        (token_hex(&bytes), None)
    };
    let alias = std::env::var("COMPUTERNAME")
        .ok()
        .filter(|a| !a.trim().is_empty())
        .unwrap_or_else(|| "V-Notch".to_owned());
    let protocol = if tls.is_some() { "https" } else { "http" };
    Some((
        DeviceInfo {
            alias,
            version: "2.1".to_owned(),
            device_model: Some("Windows".to_owned()),
            device_type: Some("desktop".to_owned()),
            fingerprint,
            port,
            protocol: protocol.to_owned(),
            download: false,
            announce: None,
        },
        tls,
    ))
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
    let limit = usize::try_from(DEFAULT_MAX_IMPORT_ITEMS).unwrap_or(512);
    let mut out = Vec::new();
    for export in exports {
        if out.len() >= limit {
            break;
        }
        let path = Path::new(export);
        let Ok(meta) = fs::metadata(path) else {
            continue;
        };
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if meta.is_dir() {
            walk(path, &name, &mut out, limit);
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

fn walk(dir: &Path, prefix: &str, out: &mut Vec<Item>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= limit {
            return;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = format!("{prefix}/{}", entry.file_name().to_string_lossy());
        let path = entry.path();
        if kind.is_dir() {
            walk(&path, &name, out, limit);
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

/// The files among `paths` as items, named by their file name; folders and unreadable paths are skipped.
#[must_use]
pub fn items_from_paths(paths: &[PathBuf]) -> Vec<Item> {
    paths
        .iter()
        .filter_map(|path| {
            let meta = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
            let name = path.file_name()?.to_string_lossy().into_owned();
            Some(Item::File {
                path: path.clone(),
                name,
                size: meta.len(),
            })
        })
        .collect()
}

/// What the folded pill shows of a send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendPill {
    /// Whether this PC sends to the device or the device sends to this PC.
    pub direction: Direction,
    /// The device's name.
    pub alias: String,
    /// Where the send is.
    pub state: SendState,
}

/// Which way a transfer on the folded pill goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// This PC sends.
    Send,
    /// This PC receives.
    Receive,
}

/// The stage of a transfer, for the folded pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendState {
    /// Receive only: the device's offer waits for the user to accept or decline.
    Asking,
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

/// The hub publishes its send for the folded pill (`None` clears it).
fn set_pill(pill: Option<SendPill>) {
    *PILL.lock().unwrap_or_else(PoisonError::into_inner) = pill.map(|p| (p, Instant::now()));
    crate::notch::wake();
}

fn clear_pill(direction: Direction) {
    let mut slot = PILL.lock().unwrap_or_else(PoisonError::into_inner);
    if slot
        .as_ref()
        .is_some_and(|(pill, _)| pill.direction == direction)
    {
        *slot = None;
        drop(slot);
        crate::notch::wake();
    }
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
                    direction: Direction::Send,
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
    fn pairing_uses_the_default_route_land_address_when_it_is_one() {
        let lans = [Ipv4Addr::new(10, 0, 0, 5), Ipv4Addr::new(192, 168, 1, 20)];
        assert_eq!(pair_ip(&lans, Some(Ipv4Addr::new(192, 168, 1, 20))), Some(lans[1]));
        assert_eq!(pair_ip(&lans, Some(Ipv4Addr::new(172, 16, 0, 1))), Some(lans[0]));
        assert_eq!(pair_ip(&lans, None), Some(lans[0]));
        assert_eq!(pair_ip(&[], Some(lans[1])), None);
    }

    #[test]
    fn a_folder_walk_stops_at_the_item_limit() {
        let dir = std::env::temp_dir().join(format!("vnotch-ls-cap-{}", std::process::id()));
        let sub = dir.join("Many");
        fs::create_dir_all(&sub).expect("dir");
        for i in 0..5 {
            fs::write(sub.join(format!("f{i}.txt")), b"x").expect("write");
        }
        let mut out = Vec::new();
        walk(&sub, "Many", &mut out, 3);
        assert_eq!(out.len(), 3);
        let _ = fs::remove_dir_all(&dir);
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

    #[cfg(windows)]
    #[test]
    fn renew_keeps_the_register_server_on_its_port() {
        use std::io::{Read, Write};
        let mut discovery = Discovery::start().expect("discovery starts on a PC with a network");
        let port = discovery.me.port;
        discovery.renew().expect("renew");
        assert_eq!(discovery.me.port, port);
        let mut stream = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .expect("server still listening");
        stream
            .write_all(b"GET /api/localsend/v2/info HTTP/1.1\r\n\r\n")
            .expect("write");
        let mut reply = String::new();
        let _ = stream.read_to_string(&mut reply);
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    }
}
