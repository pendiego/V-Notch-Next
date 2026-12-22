//! Status for the folded pill: Steam, Hydra and browser downloads (shown as the download card), the shelf of
//! dropped files (a count beside the clock), OBS recording and streaming, and a Windows VPN connection. Each source
//! is switched on separately in the settings (all off by default; the shelf is on when files are on it) and is polled
//! on a worker thread only while it is on. The UI thread reads the newest chips without waiting on any of them.

mod card;
mod downloads;
mod glance;
mod hydra;
mod obs;
mod shelf_chip;
mod steam;
mod vpn;

pub use card::draw as draw_download;
pub use shelf_chip::draw as draw_shelf;
pub use shelf_chip::reach as shelf_reach;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::pill_status::shelf::Shelf;
use vnotch_core::pill_status::{Chip, Transfer};
use vnotch_core::settings::model::NotchSettings;

use crate::log;
use crate::widgets::canvas::shim::{RectF, Result};

/// Pause of the workers between checks of what is switched on.
const CHECK_EVERY: Duration = Duration::from_millis(500);
/// How often Steam's library and manifests are read.
const STEAM_EVERY: Duration = Duration::from_secs(4);
/// How often Hydra's database is read.
const HYDRA_EVERY: Duration = Duration::from_secs(4);
/// How often the Downloads folder is read.
const DOWNLOADS_EVERY: Duration = Duration::from_secs(2);
/// How often the VPN connections are listed.
const VPN_EVERY: Duration = Duration::from_secs(6);

/// Which sources are switched on, and how to reach OBS.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one switch per chip source, read as a set"
)]
struct Wanted {
    steam: bool,
    hydra: bool,
    downloads: bool,
    obs: bool,
    vpn: bool,
    port: u16,
    password: String,
}

impl Wanted {
    fn from_settings(cfg: &NotchSettings) -> Self {
        Self {
            steam: cfg.pill_status_steam,
            hydra: cfg.pill_status_hydra,
            downloads: cfg.pill_status_downloads,
            obs: cfg.pill_status_obs,
            vpn: cfg.pill_status_vpn,
            port: u16::try_from(cfg.obs_websocket_port).unwrap_or(4455),
            password: cfg.obs_websocket_password.clone().unwrap_or_default(),
        }
    }
}

/// What the workers last found. The OBS recording keeps the instant it was seen running and the seconds it had
/// then, so the shown time keeps counting between polls.
#[derive(Debug, Default)]
struct Snapshot {
    steam: Option<Chip>,
    hydra: Option<Chip>,
    downloads: Option<Chip>,
    vpn: Option<Chip>,
    recording: Option<(Instant, u64)>,
    streaming: bool,
}

/// The status chips and the workers that feed them.
pub struct PillStatus {
    wanted: Arc<Mutex<Wanted>>,
    shared: Arc<Mutex<Snapshot>>,
    changed: Arc<AtomicBool>,
    applied: std::cell::RefCell<Wanted>,
    shelf: Arc<Shelf>,
}

impl PillStatus {
    /// Starts the workers. They idle until a source is switched on.
    #[must_use]
    pub fn start(cfg: &NotchSettings) -> Self {
        let status = Self {
            wanted: Arc::new(Mutex::new(Wanted::from_settings(cfg))),
            shared: Arc::new(Mutex::new(Snapshot::default())),
            changed: Arc::new(AtomicBool::new(true)),
            applied: std::cell::RefCell::new(Wanted::from_settings(cfg)),
            shelf: Arc::new(Shelf::default()),
        };
        status.spawn("pill-status", |w, s, c| poll_worker(&w, &s, &c));
        status.spawn("pill-obs", |w, s, c| obs::worker(&w, &s, &c));
        status
    }

    fn spawn(
        &self,
        name: &str,
        body: impl FnOnce(Arc<Mutex<Wanted>>, Arc<Mutex<Snapshot>>, Arc<AtomicBool>) + Send + 'static,
    ) {
        let (wanted, shared, changed) = (
            Arc::clone(&self.wanted),
            Arc::clone(&self.shared),
            Arc::clone(&self.changed),
        );
        if let Err(err) = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || body(wanted, shared, changed))
        {
            log::error("PILL", &format!("{name} thread not started: {err}"));
        }
    }

    /// Applies the settings. Turning a source off drops its chip at once.
    pub fn sync(&self, cfg: &NotchSettings) {
        let next = Wanted::from_settings(cfg);
        if *self.applied.borrow() == next {
            return;
        }
        *self.applied.borrow_mut() = next.clone();
        if let Ok(mut wanted) = self.wanted.lock() {
            *wanted = next.clone();
        }
        if !next.steam {
            steam::reset();
        }
        if let Ok(mut shared) = self.shared.lock() {
            if !next.steam {
                shared.steam = None;
            }
            if !next.hydra {
                shared.hydra = None;
            }
            if !next.downloads {
                shared.downloads = None;
            }
            if !next.vpn {
                shared.vpn = None;
            }
            if !next.obs {
                shared.recording = None;
                shared.streaming = false;
            }
        }
        self.changed.store(true, Ordering::Relaxed);
    }

    /// Whether the chips changed since the last call; the shell repaints when it did.
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::Relaxed)
    }

    /// The chips to show, most important first: recording, streaming, Steam, Hydra, browser downloads, VPN.
    #[must_use]
    pub fn chips(&self) -> Vec<Chip> {
        let Ok(shared) = self.shared.lock() else {
            return Vec::new();
        };
        let mut chips = Vec::new();
        if let Some((since, base)) = shared.recording {
            chips.push(Chip::Recording {
                elapsed_secs: base + since.elapsed().as_secs(),
            });
        }
        if shared.streaming {
            chips.push(Chip::Streaming);
        }
        chips.extend(shared.steam.iter().cloned());
        chips.extend(shared.hydra.iter().cloned());
        chips.extend(shared.downloads.iter().cloned());
        chips.extend(shared.vpn.iter().cloned());
        chips
    }

    /// The download the pill shows as its card: the first download in progress, Steam's before Hydra's before the
    /// browser's.
    #[must_use]
    pub fn download(&self) -> Option<Transfer> {
        self.chips().into_iter().find_map(|chip| match chip {
            Chip::Download(transfer) => Some(transfer),
            _ => None,
        })
    }

    /// The files on the shelf; the shelf takes drops from the folded pill.
    #[must_use]
    pub fn shelf(&self) -> &Arc<Shelf> {
        &self.shelf
    }

    /// Reach of the chip [`draw_first`](Self::draw_first) would draw from the pill's left end, inset included, in
    /// DIPs; 0 when no chip is showing.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` call.
    pub fn first_reach(
        &self,
        cx: &dyn crate::widgets::canvas::Canvas,
    ) -> Result<f32> {
        let chips = self.chips();
        let Some(chip) = chips.iter().find(|c| !matches!(c, Chip::Download(_))) else {
            return Ok(0.0);
        };
        glance::reach(cx, chip)
    }

    /// Draws the first chip that is not a download in the folded pill `area`, which takes the place of the weather
    /// glance. Returns `false` when no such chip is showing.
    ///
    /// # Errors
    /// Returns the failing painter call.
    pub fn draw_first(&self, cx: &dyn crate::widgets::canvas::Canvas, area: RectF) -> Result<bool> {
        let chips = self.chips();
        let Some(chip) = chips.iter().find(|c| !matches!(c, Chip::Download(_))) else {
            return Ok(false);
        };
        glance::draw(cx, area, chip)?;
        Ok(true)
    }

    /// Whether an OBS recording is running, so its elapsed time is redrawn on each clock tick.
    #[must_use]
    pub fn counting(&self) -> bool {
        self.shared.lock().is_ok_and(|s| s.recording.is_some())
    }
}

/// Stores `chip` into `slot`, flagging the change only when it differs.
fn store(slot: &mut Option<Chip>, chip: Option<Chip>, changed: &AtomicBool) {
    if *slot != chip {
        *slot = chip;
        changed.store(true, Ordering::Relaxed);
    }
}

fn due(last: &mut Option<Instant>, every: Duration, now: Instant) -> bool {
    match last {
        Some(at) if now.duration_since(*at) < every => false,
        _ => {
            *last = Some(now);
            true
        }
    }
}

/// Polls the file and process sources while they are switched on.
fn poll_worker(wanted: &Mutex<Wanted>, shared: &Mutex<Snapshot>, changed: &AtomicBool) {
    let mut watch = downloads::Watch::default();
    let mut watch_hydra = crate::pill_status::hydra::Watch::default();
    let (mut steam_at, mut hydra_at, mut downloads_at, mut vpn_at) = (None, None, None, None);
    loop {
        thread::sleep(CHECK_EVERY);
        let Ok(want) = wanted.lock().map(|w| w.clone()) else {
            continue;
        };
        let now = Instant::now();
        if want.steam && due(&mut steam_at, STEAM_EVERY, now) {
            let found = steam::poll();
            if let Ok(mut s) = shared.lock()
                && wanted.lock().is_ok_and(|w| w.steam)
            {
                store(&mut s.steam, found, changed);
            }
        } else if !want.steam {
            steam::reset();
        }
        if want.hydra && due(&mut hydra_at, HYDRA_EVERY, now) {
            let found = watch_hydra.poll(now);
            if let Ok(mut s) = shared.lock()
                && wanted.lock().is_ok_and(|w| w.hydra)
            {
                store(&mut s.hydra, found.map(Chip::Download), changed);
            }
        }
        if want.downloads && due(&mut downloads_at, DOWNLOADS_EVERY, now) {
            let found = downloads::user_downloads().and_then(|dir| watch.poll(&dir, now));
            if let Ok(mut s) = shared.lock()
                && wanted.lock().is_ok_and(|w| w.downloads)
            {
                store(&mut s.downloads, found.map(Chip::Download), changed);
            }
        }
        if want.vpn && due(&mut vpn_at, VPN_EVERY, now) {
            let found = vpn::active_connection().map(|name| Chip::Vpn { name });
            if let Ok(mut s) = shared.lock()
                && wanted.lock().is_ok_and(|w| w.vpn)
            {
                store(&mut s.vpn, found, changed);
            }
        }
    }
}
