//! Finding devices by asking every address of the local /24 directly, as the LocalSend app does when multicast
//! fails. It needs no inbound traffic, so it still works where the firewall blocks the announcements and the
//! `register` calls (a network Windows calls public, where the firewall rule only allows private ones).

use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use reqwest::blocking::Client;

use super::{DeviceInfo, PORT, Store, cert, lock, send};
use crate::log;

/// Threads that probe addresses at once.
const WORKERS: usize = 32;
/// How long an address has to accept a connection on the LocalSend port.
const PROBE_TIMEOUT: Duration = Duration::from_millis(400);
/// How long a device has to answer `register`.
const REGISTER_TIMEOUT: Duration = Duration::from_secs(3);

/// Scans the /24 of every address in `lans` on its own threads, unless a scan is already running (`busy`).
pub(super) fn spawn(
    lans: &[Ipv4Addr],
    me: DeviceInfo,
    store: Arc<Mutex<Store>>,
    stop: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
) {
    if busy.swap(true, Ordering::AcqRel) {
        return;
    }
    let hosts = hosts(lans);
    let busy2 = Arc::clone(&busy);
    let spawned = thread::Builder::new()
        .name("vnotch-localsend-scan".to_owned())
        .spawn(move || {
            run(hosts.into(), me, &store, &stop);
            busy2.store(false, Ordering::Release);
        });
    if let Err(e) = spawned {
        log::info("LOCALSEND", &format!("scan thread failed: {e}"));
        busy.store(false, Ordering::Release);
    }
}

/// Probes `hosts` on [`WORKERS`] threads and waits for them. HTTPS phones refuse a client without a certificate, so
/// the scan makes the certificate when none exists yet.
fn run(hosts: Arc<[Ipv4Addr]>, me: DeviceInfo, store: &Arc<Mutex<Store>>, stop: &Arc<AtomicBool>) {
    let cert = cert::load_or_create();
    let Ok(client) = send::client(cert.as_ref(), Some(REGISTER_TIMEOUT)) else {
        return;
    };
    let me = DeviceInfo {
        fingerprint: cert.map_or(me.fingerprint, |c| c.fingerprint),
        ..me
    };
    let next = Arc::new(AtomicUsize::new(0));
    let workers: Vec<_> = (0..WORKERS)
        .filter_map(|_| {
            let (hosts, next, client) = (Arc::clone(&hosts), Arc::clone(&next), client.clone());
            let (me, store, stop) = (me.clone(), Arc::clone(store), Arc::clone(stop));
            thread::Builder::new()
                .name("vnotch-localsend-probe".to_owned())
                .spawn(move || {
                    while !stop.load(Ordering::Acquire) {
                        let Some(&ip) = hosts.get(next.fetch_add(1, Ordering::AcqRel)) else {
                            return;
                        };
                        let _ = probe(&client, ip, &me, &store);
                    }
                })
                .ok()
        })
        .collect();
    for worker in workers {
        let _ = worker.join();
    }
}

/// Every other address of the /24 each of `lans` is on.
// shortcut: assumes a /24 like the LocalSend app; on a wider network only the phones in this PC's /24 are found.
fn hosts(lans: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let mut hosts: Vec<Ipv4Addr> = lans
        .iter()
        .flat_map(|lan| {
            let [a, b, c, _] = lan.octets();
            (1..=254).map(move |d| Ipv4Addr::new(a, b, c, d))
        })
        .filter(|ip| !lans.contains(ip))
        .collect();
    hosts.sort_unstable();
    hosts.dedup();
    hosts
}

/// Registers `me` with the one device at `ip` and returns whether it answered and was recorded.
pub(super) fn register_with(ip: Ipv4Addr, me: &DeviceInfo, store: &Mutex<Store>) -> bool {
    let cert = cert::load_or_create();
    let Ok(client) = send::client(cert.as_ref(), Some(REGISTER_TIMEOUT)) else {
        return false;
    };
    let me = DeviceInfo {
        fingerprint: cert.map_or_else(|| me.fingerprint.clone(), |c| c.fingerprint),
        ..me.clone()
    };
    probe(&client, ip, &me, store)
}

/// Registers with `ip` if it listens on the LocalSend port, over HTTPS (the default) then HTTP, and records the
/// device that answers. Returns whether one was recorded.
fn probe(client: &Client, ip: Ipv4Addr, me: &DeviceInfo, store: &Mutex<Store>) -> bool {
    if TcpStream::connect_timeout(&SocketAddr::from((ip, PORT)), PROBE_TIMEOUT).is_err() {
        return false;
    }
    for scheme in ["https", "http"] {
        let answer = client
            .post(format!("{scheme}://{ip}:{PORT}/api/localsend/v2/register"))
            .json(me)
            .send()
            .ok()
            .filter(|r| r.status().is_success())
            .and_then(|r| r.json::<DeviceInfo>().ok());
        if let Some(mut info) = answer {
            if info.fingerprint.is_empty() || info.fingerprint == me.fingerprint {
                return false;
            }
            // The answer carries no port or protocol: the device is where it was reached.
            info.port = PORT;
            scheme.clone_into(&mut info.protocol);
            log::info(
                "LOCALSEND",
                &format!("found {} at {ip} by scan", info.alias),
            );
            lock(store).upsert(&info, ip);
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_cover_each_slash_24_once_without_this_pc() {
        let lans = [
            Ipv4Addr::new(192, 168, 1, 225),
            Ipv4Addr::new(192, 168, 1, 7),
        ];
        let hosts = hosts(&lans);
        assert_eq!(hosts.len(), 252);
        assert!(!hosts.contains(&lans[0]) && !hosts.contains(&lans[1]));
        assert!(hosts.contains(&Ipv4Addr::new(192, 168, 1, 1)));
        assert!(!hosts.contains(&Ipv4Addr::new(192, 168, 1, 255)));
    }
}
