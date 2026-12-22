//! The Linux media session source: MPRIS players on the session bus (`org.mpris.MediaPlayer2.*`).
//!
//! A worker polls the players, picks the one to show (pinned, else the one already shown while it plays, else the
//! first that plays, else the shown or first paused one with a title), publishes it into the feed's shared state, feeds
//! its timeline to a [`ProgressEngine`] and runs transport commands against it.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use vnotch_core::media::platform::{MediaPlatform, classify_app_id};
use vnotch_core::media::progress::{ProgressEngine, ProgressSnapshot, UiProgressFrame};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::{
    DisplayText, EngineSnapshot, MediaConfig, Shared, TransportAction, no_media_text, update,
};
use crate::log;
use crate::media_art::{self, DecodeOptions};
use crate::media_display::artist_line;
use crate::ticks::now_ticks;

const BUS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES_IFACE: &str = "org.freedesktop.DBus.Properties";
/// How often the players are read.
const POLL: Duration = Duration::from_millis(400);
/// MPRIS times are microseconds; the engine counts 100 ns ticks.
const TICKS_PER_MICROSECOND: i64 = 10;
/// A seek lands this far before the end of the track so the player does not skip to the next one.
const END_SEEK_MARGIN_TICKS: i64 = 15_000_000;
/// Artwork larger than this is not downloaded.
const MAX_ART_BYTES: &str = "8M";

/// A command for the worker.
pub(super) enum Command {
    /// A transport action for the shown player; the position is used by `Seek`.
    Transport(TransportAction, i64),
    /// Pins the shown player, or unpins it.
    TogglePin,
    /// Brings the shown player's window to the front (`Raise`).
    Raise,
    /// New media settings.
    Configure(MediaConfig),
}

/// The running MPRIS worker.
pub(super) struct Backend {
    commands: Sender<Command>,
    progress: Arc<Mutex<ProgressEngine>>,
}

impl Backend {
    /// Connects to the session bus and starts the worker; the error says why there is no bus.
    pub(super) fn start(shared: Shared, config: MediaConfig) -> Result<Self, String> {
        let conn = Connection::session().map_err(|e| format!("session bus unavailable: {e}"))?;
        let (commands, inbox) = mpsc::channel();
        let progress = Arc::new(Mutex::new(ProgressEngine::new()));
        let worker = Worker {
            conn,
            shared,
            progress: Arc::clone(&progress),
            config,
            identities: HashMap::new(),
            shown: None,
            pinned: None,
            sequence: 0,
        };
        thread::Builder::new()
            .name("vn-media-mpris".to_owned())
            .spawn(move || worker.run(&inbox))
            .map_err(|e| format!("mpris thread failed: {e}"))?;
        Ok(Self { commands, progress })
    }

    /// Queues `command` for the worker.
    pub(super) fn post(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// The smoothed timeline at `now_utc_ticks`.
    pub(super) fn progress(&self, now_utc_ticks: i64) -> UiProgressFrame {
        self.progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ui_frame(now_utc_ticks)
    }
}

/// Playback state of a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Playing,
    Paused,
    Stopped,
}

/// What one read of a player returns.
#[derive(Debug, Clone)]
struct Player {
    bus: String,
    identity: String,
    desktop_entry: String,
    status: Status,
    title: String,
    artists: Vec<String>,
    album: String,
    length_us: i64,
    position_us: i64,
    rate: f64,
    can_seek: bool,
    track_id: Option<OwnedObjectPath>,
    art_url: String,
}

/// The player shown and what identifies its track.
#[derive(Debug, Clone)]
struct Shown {
    bus: String,
    track: (String, String),
    art_url: String,
}

struct Worker {
    conn: Connection,
    shared: Shared,
    progress: Arc<Mutex<ProgressEngine>>,
    config: MediaConfig,
    /// `Identity` and `DesktopEntry` per bus name; they do not change while the name is owned.
    identities: HashMap<String, (String, String)>,
    shown: Option<Shown>,
    pinned: Option<String>,
    sequence: i64,
}

impl Worker {
    fn run(mut self, inbox: &Receiver<Command>) {
        log::info("MEDIA", "mpris feed started");
        loop {
            let players = self.read_players();
            self.publish(&players);
            match inbox.recv_timeout(POLL) {
                Ok(command) => {
                    self.handle(command, &players);
                    while let Ok(next) = inbox.try_recv() {
                        self.handle(next, &players);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Every MPRIS player on the bus, in bus order; players that fail to answer are skipped.
    fn read_players(&mut self) -> Vec<Player> {
        let names = match zbus::blocking::fdo::DBusProxy::new(&self.conn)
            .map_err(zbus::fdo::Error::from)
            .and_then(|p| p.list_names())
        {
            Ok(names) => names,
            Err(e) => {
                log::error("MEDIA", &format!("mpris list failed: {e}"));
                return Vec::new();
            }
        };
        let buses: Vec<String> = names
            .into_iter()
            .map(|n| n.to_string())
            .filter(|n| n.starts_with(BUS_PREFIX))
            .collect();
        self.identities.retain(|bus, _| buses.contains(bus));
        buses
            .iter()
            .filter_map(|bus| self.read_player(bus))
            .collect()
    }

    fn read_player(&mut self, bus: &str) -> Option<Player> {
        let props = self.get_all(bus, PLAYER_IFACE)?;
        let (identity, desktop_entry) = match self.identities.get(bus) {
            Some(known) => known.clone(),
            None => {
                let root = self.get_all(bus, ROOT_IFACE).unwrap_or_default();
                let known = (
                    string(root.get("Identity")),
                    string(root.get("DesktopEntry")),
                );
                self.identities.insert(bus.to_owned(), known.clone());
                known
            }
        };
        let status = match string(props.get("PlaybackStatus")).as_str() {
            "Playing" => Status::Playing,
            "Paused" => Status::Paused,
            _ => Status::Stopped,
        };
        let meta: HashMap<String, OwnedValue> = props
            .get("Metadata")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| HashMap::try_from(v).ok())
            .unwrap_or_default();
        Some(Player {
            bus: bus.to_owned(),
            identity,
            desktop_entry,
            status,
            title: string(meta.get("xesam:title")),
            artists: meta
                .get("xesam:artist")
                .and_then(|v| v.try_clone().ok())
                .and_then(|v| Vec::<String>::try_from(v).ok())
                .unwrap_or_default(),
            album: string(meta.get("xesam:album")),
            length_us: integer(meta.get("mpris:length")),
            position_us: integer(props.get("Position")),
            rate: props
                .get("Rate")
                .and_then(|v| f64::try_from(v).ok())
                .unwrap_or(1.0),
            can_seek: props
                .get("CanSeek")
                .and_then(|v| bool::try_from(v).ok())
                .unwrap_or(false),
            track_id: meta
                .get("mpris:trackid")
                .and_then(|v| v.try_clone().ok())
                .and_then(|v| OwnedObjectPath::try_from(v).ok()),
            art_url: string(meta.get("mpris:artUrl")),
        })
    }

    fn get_all(&self, bus: &str, interface: &str) -> Option<HashMap<String, OwnedValue>> {
        let proxy = Proxy::new(&self.conn, bus, OBJECT_PATH, PROPERTIES_IFACE).ok()?;
        proxy.call("GetAll", &(interface,)).ok()
    }

    /// The player to show (see the module docs).
    fn choose<'p>(&self, players: &'p [Player]) -> Option<&'p Player> {
        let by_bus = |bus: &str| players.iter().find(|p| p.bus == bus);
        if let Some(pinned) = self.pinned.as_deref().and_then(by_bus) {
            return Some(pinned);
        }
        let shown = self.shown.as_ref().and_then(|s| by_bus(&s.bus));
        if let Some(p) = shown.filter(|p| p.status == Status::Playing) {
            return Some(p);
        }
        players
            .iter()
            .find(|p| p.status == Status::Playing)
            .or_else(|| shown.filter(|p| !p.title.is_empty()))
            .or_else(|| {
                players
                    .iter()
                    .find(|p| p.status == Status::Paused && !p.title.is_empty())
            })
    }

    /// Writes the chosen player into the shared state and its timeline into the progress engine.
    fn publish(&mut self, players: &[Player]) {
        if self
            .pinned
            .as_ref()
            .is_some_and(|bus| !players.iter().any(|p| &p.bus == bus))
        {
            self.pinned = None;
        }
        let Some(player) = self.choose(players).cloned() else {
            if self.shown.take().is_some() {
                log::info("MEDIA", "no mpris player");
                self.lock_progress().reset();
            }
            update(&self.shared, |st| {
                st.snapshot = None;
                st.artwork = None;
                st.artwork_pending = false;
                st.art_key.clear();
                st.source.clear();
                st.platform = MediaPlatform::Unknown;
                st.display = no_media_text();
                st.polled = true;
            });
            return;
        };
        let track = (player.title.clone(), player.artists.join(", "));
        let same_bus = self.shown.as_ref().is_some_and(|s| s.bus == player.bus);
        let new_track = !same_bus || self.shown.as_ref().is_some_and(|s| s.track != track);
        if !same_bus {
            self.lock_progress().reset();
            log::info("MEDIA", &format!("mpris player {}", player.bus));
        }
        let art_changed = !same_bus
            || self
                .shown
                .as_ref()
                .is_some_and(|s| s.art_url != player.art_url);
        if new_track {
            log::info(
                "MEDIA",
                &format!("track \"{}\" by \"{}\"", track.0, track.1),
            );
        }
        self.shown = Some(Shown {
            bus: player.bus.clone(),
            track,
            art_url: player.art_url.clone(),
        });
        self.feed_progress(&player);
        let snapshot = self.snapshot_of(&player);
        let source = source_label(&player);
        let platform = match MediaPlatform::parse(&source) {
            MediaPlatform::Unknown => classify_app_id(&player.desktop_entry).platform,
            platform => platform,
        };
        let display = display_text(&snapshot, &source);
        let art_url = player.art_url.clone();
        update(&self.shared, |st| {
            if new_track {
                st.track_generation += 1;
            }
            if art_changed {
                st.artwork = None;
                st.art_key.clone_from(&art_url);
                st.artwork_pending = !art_url.is_empty();
            }
            st.snapshot = Some(Arc::new(snapshot));
            st.platform = platform;
            st.source = source;
            st.display = display;
            st.polled = true;
        });
        if art_changed && !art_url.is_empty() {
            self.load_art(art_url);
        }
    }

    fn snapshot_of(&self, p: &Player) -> EngineSnapshot {
        EngineSnapshot {
            session_key: p.bus.clone(),
            source_app_id: p.desktop_entry.clone(),
            media_source: source_label(p),
            track: p.title.clone(),
            artist: p.artists.join(", "),
            album: p.album.clone(),
            youtube_video_id: String::new(),
            browser_origin: String::new(),
            browser_page: String::new(),
            playback_rate: p.rate,
            is_playing: p.status == Status::Playing,
            is_seek_enabled: p.can_seek,
            duration_ticks: p.length_us.saturating_mul(TICKS_PER_MICROSECOND),
            position_ticks: p.position_us.saturating_mul(TICKS_PER_MICROSECOND),
            is_pinned: self.pinned.as_deref() == Some(p.bus.as_str()),
            is_picture_in_picture: false,
            is_indeterminate: p.length_us <= 0,
            is_metadata_pending: false,
        }
    }

    fn feed_progress(&mut self, p: &Player) {
        self.sequence += 1;
        let now = now_ticks();
        let snapshot = ProgressSnapshot {
            position_ticks: p.position_us.saturating_mul(TICKS_PER_MICROSECOND),
            duration_ticks: p.length_us.saturating_mul(TICKS_PER_MICROSECOND),
            is_playing: p.status == Status::Playing,
            is_youtube: false,
            playback_rate: p.rate,
            is_seek_enabled: p.can_seek,
            is_indeterminate: p.length_us <= 0,
            timestamp_utc_ticks: now,
            sequence_number: self.sequence,
        };
        self.lock_progress().on_media_snapshot(snapshot, now);
    }

    fn lock_progress(&self) -> std::sync::MutexGuard<'_, ProgressEngine> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads the cover off the worker thread; a newer track's cover wins over a late one.
    fn load_art(&self, url: String) {
        let shared = Arc::clone(&self.shared);
        let options = DecodeOptions {
            keep_framing: false,
            smart_crop: self.config.smart_crop,
            subject_blur: self.config.subject_blur,
        };
        let spawned = thread::Builder::new()
            .name("vn-media-art".to_owned())
            .spawn(move || {
                let art = read_art(&url).and_then(|bytes| media_art::decode_with(&bytes, options));
                match &art {
                    Some(a) => log::info("MEDIA", &format!("artwork {}x{}", a.width, a.height)),
                    None => log::error("MEDIA", &format!("artwork unreadable: {url}")),
                }
                update(&shared, |st| {
                    if st.art_key == url {
                        st.artwork = art.map(Arc::new);
                        st.artwork_pending = false;
                    }
                });
            });
        if let Err(e) = spawned {
            log::error("MEDIA", &format!("artwork thread failed: {e}"));
        }
    }

    fn handle(&mut self, command: Command, players: &[Player]) {
        let shown = self
            .shown
            .as_ref()
            .and_then(|s| players.iter().find(|p| p.bus == s.bus))
            .cloned();
        match command {
            Command::Transport(action, position_ticks) => {
                if let Some(player) = shown {
                    self.transport(&player, action, position_ticks);
                } else {
                    log::info("MEDIA", "transport dropped: no player shown");
                }
            }
            Command::TogglePin => {
                self.pinned = match (&self.pinned, shown) {
                    (Some(_), _) | (None, None) => None,
                    (None, Some(p)) => Some(p.bus),
                };
                log::info("MEDIA", &format!("pinned {:?}", self.pinned));
            }
            Command::Raise => {
                if let Some(player) = shown {
                    self.call(&player.bus, ROOT_IFACE, "Raise", &());
                }
            }
            Command::Configure(config) => self.config = config,
        }
    }

    fn transport(&self, player: &Player, action: TransportAction, position_ticks: i64) {
        let ok = match action {
            TransportAction::TogglePlayPause => {
                self.call(&player.bus, PLAYER_IFACE, "PlayPause", &())
            }
            TransportAction::Next => self.call(&player.bus, PLAYER_IFACE, "Next", &()),
            TransportAction::Previous => self.call(&player.bus, PLAYER_IFACE, "Previous", &()),
            TransportAction::Seek => {
                let target_us = position_ticks / TICKS_PER_MICROSECOND;
                self.lock_progress()
                    .notify_user_seek(position_ticks, None, now_ticks());
                match &player.track_id {
                    Some(track) => self.call(
                        &player.bus,
                        PLAYER_IFACE,
                        "SetPosition",
                        &(track, target_us),
                    ),
                    None => self.call(
                        &player.bus,
                        PLAYER_IFACE,
                        "Seek",
                        &(target_us - player.position_us),
                    ),
                }
            }
        };
        if ok {
            log::info("MEDIA", &format!("{action:?} sent to {}", player.bus));
        }
    }

    fn call<B>(&self, bus: &str, interface: &str, method: &str, body: &B) -> bool
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        let result = Proxy::new(&self.conn, bus, OBJECT_PATH, interface)
            .and_then(|p| p.call_method(method, body));
        match result {
            Ok(_) => true,
            Err(e) => {
                log::error("MEDIA", &format!("{method} on {bus} failed: {e}"));
                false
            }
        }
    }
}

/// Clamps a seek target so it stays inside a track of `duration_ticks`.
pub(super) fn clamp_seek(position_ticks: i64, duration_ticks: i64) -> i64 {
    position_ticks.clamp(0, (duration_ticks - END_SEEK_MARGIN_TICKS).max(0))
}

/// The label shown for the player's source: its `Identity`, else the bus name's suffix.
fn source_label(p: &Player) -> String {
    if p.identity.is_empty() {
        let suffix = p.bus.trim_start_matches(BUS_PREFIX);
        suffix.split('.').next().unwrap_or(suffix).to_owned()
    } else {
        p.identity.clone()
    }
}

/// Title and artist lines, as the Windows feed resolves them.
fn display_text(s: &EngineSnapshot, source: &str) -> DisplayText {
    if s.track.is_empty() {
        return no_media_text();
    }
    let artist_is_platform = matches!(
        MediaPlatform::parse(&s.artist),
        MediaPlatform::YouTube | MediaPlatform::Browser | MediaPlatform::Spotify
    );
    DisplayText {
        title: s.track.clone(),
        artist: artist_line(
            &s.artist,
            artist_is_platform,
            source,
            &crate::i18n::tr("media.unknownArtist"),
        ),
    }
}

/// The cover bytes behind `url`: a local file (`file://`) or a download (`http(s)://`, through `curl`).
fn read_art(url: &str) -> Option<Vec<u8>> {
    if let Some(path) = url.strip_prefix("file://") {
        let path = percent_decode(path);
        return std::fs::read(path).ok();
    }
    if url.starts_with("https://") || url.starts_with("http://") {
        let out = std::process::Command::new("curl")
            .args([
                "-sfL",
                "--max-time",
                "8",
                "--max-filesize",
                MAX_ART_BYTES,
                "--",
                url,
            ])
            .output()
            .ok()?;
        return out.status.success().then_some(out.stdout);
    }
    None
}

/// Decodes `%XX` escapes of a `file://` path.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn string(v: Option<&OwnedValue>) -> String {
    v.and_then(|v| v.try_clone().ok())
        .and_then(|v| String::try_from(v).ok())
        .unwrap_or_default()
}

/// An `x` or `t` integer property (players disagree on `mpris:length`).
fn integer(v: Option<&OwnedValue>) -> i64 {
    let Some(v) = v else {
        return 0;
    };
    i64::try_from(v)
        .ok()
        .or_else(|| {
            u64::try_from(v)
                .ok()
                .map(|u| i64::try_from(u).unwrap_or(i64::MAX))
        })
        .or_else(|| i32::try_from(v).ok().map(i64::from))
        .unwrap_or(0)
}
