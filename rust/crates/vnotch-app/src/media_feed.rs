//! The media session shown by the notch. The shared M10 `MediaEngineHost` picks the session (scoring,
//! hysteresis, pinning, browser window titles and URLs, `YouTube` ads) and runs the progress engine; this
//! module drains its events on a worker thread, loads the album art, drives the lyrics lookups and sends
//! transport commands.

#[cfg(windows)]
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use std::thread;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use serde_json::json;
use vnotch_core::media::platform::MediaPlatform;
#[cfg(windows)]
use vnotch_core::media::platform::classify_app_id;
use vnotch_core::media::progress::UiProgressFrame;
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use vnotch_rust::events::EventQueue;
#[cfg(windows)]
pub use vnotch_rust::sys::m10::smtc::TransportAction;
#[cfg(windows)]
use vnotch_rust::sys::m10::smtc::{SmtcDirtyFlags, WinRtSmtcAdapter};
#[cfg(windows)]
use vnotch_rust::sys::m10::{
    BrowserTabAction, MediaEngineHost, MediaEvent, acquire_media_event_session,
    create_media_event_session, destroy_media_event_session,
};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
};

#[cfg(windows)]
pub use vnotch_rust::sys::m10::MediaSnapshot as EngineSnapshot;

use crate::log;
use crate::media_art::Artwork;
#[cfg(windows)]
use crate::media_art::{self, DecodeOptions};
#[cfg(windows)]
use crate::media_display::{DisplayUpdate, TrackText, TrackTracker, artist_line};
use crate::media_favicon;
#[cfg(windows)]
use crate::media_lyrics::LyricsCoordinator;
use crate::media_lyrics::{LyricsConfig, LyricsState};
use crate::media_online_art;
use crate::settings_ui::live;
#[cfg(windows)]
use crate::ticks::TICKS_PER_SECOND;

/// A seek lands this far before the end of the track so the player does not skip to the next one.
#[cfg(windows)]
const END_SEEK_MARGIN_TICKS: i64 = 3 * TICKS_PER_SECOND / 2;
/// Sleep used when the OS refused an event, so the waits poll instead of spinning.
#[cfg(windows)]
const FALLBACK_TICK: Duration = Duration::from_millis(50);
/// Events handled per drain.
#[cfg(windows)]
const DRAIN_LIMIT: usize = 64;
/// When the engine has published nothing after this long, the feed counts as polled (nothing plays).
#[cfg(windows)]
const FIRST_POLL_GRACE: Duration = Duration::from_millis(1500);
/// SMTC often attaches the thumbnail after the metadata; a missing one is read again this many times.
#[cfg(windows)]
const ART_ATTEMPTS: u32 = 4;
#[cfg(windows)]
const ART_RETRY: Duration = Duration::from_millis(700);

/// Media settings the worker reads.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one toggle per media setting the worker reads"
)]
pub struct MediaConfig {
    /// UIA browser address-bar inspection for `YouTube` video ids (`EnableBrowserUrlInspection`).
    pub browser_url_inspection: bool,
    /// A pinned session stays pinned when its track changes (`KeepMediaPinnedOnTrackChange`).
    pub keep_pinned_on_track_change: bool,
    /// Lyrics lookups.
    pub lyrics: LyricsConfig,
    /// Lets the smart-crop model choose the artwork square (`EnableSmartCrop`).
    pub smart_crop: bool,
    /// Finds the artwork subject for the blurred backdrop (`EnableSubjectBlur`).
    pub subject_blur: bool,
    /// Fetches a `YouTube` thumbnail when the player gives none (`EnableOnlineArtworkLookup`, never in local-only mode).
    pub online_artwork: bool,
    /// Spotify Canvas lookups: `NetworkPrivacy.Allows(Canvas)` with the Spotify lyrics on.
    pub canvas: bool,
}

impl MediaConfig {
    /// The media settings of `cfg`.
    #[must_use]
    pub fn from_settings(cfg: &NotchSettings) -> Self {
        Self {
            browser_url_inspection: cfg.enable_browser_url_inspection,
            keep_pinned_on_track_change: cfg.keep_media_pinned_on_track_change,
            smart_crop: cfg.enable_smart_crop,
            subject_blur: cfg.enable_subject_blur,
            online_artwork: cfg.enable_online_artwork_lookup && !cfg.enable_local_only_mode,
            canvas: Self::canvas_allowed(cfg),
            lyrics: LyricsConfig::from_settings(cfg),
        }
    }

    fn canvas_allowed(cfg: &NotchSettings) -> bool {
        crate::media_lyrics::network_allows(cfg, crate::media_canvas::FEATURE_CANVAS)
            && cfg.enable_spotify_lyrics
            && cfg.enable_online_lyrics
    }

    /// The config the feed may act on while the settings window previews unsaved changes: the network lookups
    /// (Canvas) need both the preview and the saved settings to allow them, so cancelling cannot undo one already made.
    #[must_use]
    pub fn gated(preview: &NotchSettings, committed: &NotchSettings) -> Self {
        Self {
            canvas: Self::canvas_allowed(preview) && Self::canvas_allowed(committed),
            ..Self::from_settings(preview)
        }
    }
}

/// Title and artist lines of the track on screen, resolved like the C# `MediaDisplayController`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayText {
    /// Title line.
    pub title: String,
    /// Artist line (artist, or the source label, or "Unknown Artist").
    pub artist: String,
}

/// Everything the media UI draws, copied out of the worker.
#[derive(Clone, Default)]
pub struct MediaState {
    /// The session shown; `None` when nothing plays and no track is published.
    pub snapshot: Option<Arc<EngineSnapshot>>,
    /// Platform of the shown session (stabilized across browser label flicker).
    pub platform: MediaPlatform,
    /// Source label shown for the session (`Spotify`, `YouTube`, …).
    pub source: String,
    /// Title and artist lines.
    pub display: DisplayText,
    /// Album art of the shown track, square-cropped.
    pub artwork: Option<Arc<Artwork>>,
    /// Album art of the shown track is being read.
    pub artwork_pending: bool,
    /// The engine has published, or had the time to publish, its first session.
    pub polled: bool,
    /// Bumps whenever the shown track identity changes.
    pub track_generation: u64,
    /// Lyrics of the shown track.
    pub lyrics: LyricsState,
    /// The shown Spotify track's downloaded Canvas video.
    pub canvas: Option<Arc<str>>,
    art_key: String,
}

impl MediaState {
    /// Whether a track title is published (C# `HasRealTrack`).
    #[must_use]
    pub fn has_track(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| !s.track.is_empty())
    }

    /// Whether the session plays.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.is_playing)
    }

    /// C# `IsAnyMediaPlaying`: playback runs or a track is published.
    #[must_use]
    pub fn is_any_media_playing(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|s| s.is_playing || !s.track.is_empty())
    }

    /// C# `MediaInfo.GetSignature()`: identity of what plays, including the pending-metadata state.
    #[must_use]
    pub fn signature(&self) -> String {
        self.snapshot.as_ref().map_or_else(String::new, |s| {
            let pending = if s.is_metadata_pending {
                "|pending"
            } else {
                ""
            };
            format!("{}|{}|{}{pending}", s.track, s.artist, s.media_source)
        })
    }

    /// Whether the timeline is finite and seekable (C# `CanSeekTimeline`).
    #[must_use]
    pub fn can_seek(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|s| s.is_seek_enabled && !s.is_indeterminate && s.duration_ticks > 0)
    }
}

/// A command for the worker.
#[cfg(windows)]
enum Command {
    /// A transport action aimed at the session shown when it was issued.
    Transport {
        session_key: String,
        action: TransportAction,
        position_ticks: i64,
    },
    /// Pins or unpins the session shown.
    TogglePin { session_key: String },
    /// New settings.
    Configure(MediaConfig),
    /// The Media page opened or closed.
    LyricsVisible(bool),
}

type Shared = Arc<Mutex<MediaState>>;

/// A Win32 auto-reset event that wakes a thread blocked in one of its waits; `ring` wakes it once.
#[cfg(windows)]
pub(crate) struct Doorbell(isize);

#[cfg(windows)]
impl Doorbell {
    /// Creates an unsignalled event. When the OS refuses, waits sleep instead of blocking.
    pub(crate) fn new() -> Self {
        // SAFETY: an anonymous auto-reset event without security attributes or a name; the returned value owns
        // the handle and closes it on drop.
        let handle = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if handle.is_null() {
            log::error("WAIT", "event creation failed; waits fall back to a timer");
        }
        Self(handle as isize)
    }

    /// Signals the event. A ring that comes before a wait wakes that wait.
    pub(crate) fn ring(&self) {
        if self.0 != 0 {
            // SAFETY: `self.0` is the live event this value owns.
            unsafe { SetEvent(self.0 as HANDLE) };
        }
    }

    /// Blocks until the event rings or `timeout` passes (`None` waits without limit).
    pub(crate) fn wait(&self, timeout: Option<Duration>) {
        self.block(None, timeout);
    }

    /// Blocks until the event rings, `queue` has an event, or `timeout` passes (`None` waits without limit).
    /// Callers re-check their sources after each return, so an early or stale wakeup costs one pass.
    pub(crate) fn wait_with<E>(&self, queue: &EventQueue<E>, timeout: Option<Duration>) {
        match queue.ensure_wake_handle() {
            Ok(handle) => self.block(Some(handle), timeout),
            Err(_) => thread::sleep(FALLBACK_TICK),
        }
    }

    fn block(&self, queue: Option<isize>, timeout: Option<Duration>) {
        if self.0 == 0 {
            thread::sleep(FALLBACK_TICK);
            return;
        }
        let mut handles = [self.0 as HANDLE, std::ptr::null_mut()];
        let count = match queue {
            Some(handle) => {
                handles[1] = handle as HANDLE;
                2
            }
            None => 1,
        };
        let millis = timeout.map_or(INFINITE, |t| {
            u32::try_from(t.as_millis()).unwrap_or(INFINITE - 1)
        });
        // SAFETY: the first `count` handles are live: this value owns the event, and the queue's wake event belongs
        // to the queue that `wait_with` borrowed. The array outlives the call.
        unsafe { WaitForMultipleObjects(count, handles.as_ptr(), 0, millis) };
    }
}

#[cfg(windows)]
impl Drop for Doorbell {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: `self.0` is an event this value created and has not closed.
            unsafe { CloseHandle(self.0 as HANDLE) };
        }
    }
}

/// The feed the folded pill and the Media page share, so one engine reads the session and decodes each cover once.
/// Both live on the Slint thread; the feed stops when its last owner goes.
pub(crate) fn shared() -> Rc<MediaFeed> {
    thread_local! {
        static FEED: RefCell<Weak<MediaFeed>> = const { RefCell::new(Weak::new()) };
    }
    FEED.with_borrow_mut(|slot| {
        slot.upgrade().unwrap_or_else(|| {
            let feed = Rc::new(MediaFeed::start(MediaConfig::gated(
                &live::current(),
                &live::baseline(),
            )));
            *slot = Rc::downgrade(&feed);
            feed
        })
    })
}

/// The shown media session, refreshed by the engine's events on a worker thread.
#[cfg(windows)]
pub struct MediaFeed {
    shared: Shared,
    host: Option<Arc<MediaEngineHost>>,
    commands: Sender<Command>,
    bell: Arc<Doorbell>,
}

#[cfg(windows)]
impl MediaFeed {
    /// Starts the engine and its worker threads.
    #[must_use]
    pub fn start(config: MediaConfig) -> Self {
        let shared = Shared::default();
        let (commands, inbox) = mpsc::channel();
        let bell = Arc::new(Doorbell::new());
        let host = match start_engine(&config) {
            Ok(engine) => {
                let worker = Worker::new(Arc::clone(&shared), &engine, config);
                let host = Arc::clone(&engine.host);
                let worker_bell = Arc::clone(&bell);
                thread::Builder::new()
                    .name("vn-media-feed".to_owned())
                    .spawn(move || worker.run(&engine, &inbox, &worker_bell))
                    .map_err(|e| log::error("MEDIA", &format!("feed thread failed: {e}")))
                    .ok()
                    .map(|_| host)
            }
            Err(e) => {
                log::error("MEDIA", &format!("media engine unavailable: {e}"));
                if let Ok(mut st) = shared.lock() {
                    st.polled = true;
                }
                None
            }
        };
        Self {
            shared,
            host,
            commands,
            bell,
        }
    }

    /// Runs `f` on the current state without copying it.
    pub fn with_state<T>(&self, f: impl FnOnce(&MediaState) -> T) -> T {
        match self.shared.lock() {
            Ok(state) => f(&state),
            Err(poisoned) => f(&poisoned.into_inner()),
        }
    }

    /// The engine's progress frame at `now_utc_ticks`; `None` when the engine did not start.
    #[must_use]
    pub fn progress(&self, now_utc_ticks: i64) -> Option<UiProgressFrame> {
        self.host.as_ref().map(|h| h.progress_tick(now_utc_ticks))
    }

    /// Sends a play/pause, next or previous command to the session shown now.
    pub fn send(&self, action: TransportAction) {
        self.transport(action, 0);
    }

    /// Seeks the session shown now to `position_ticks` from the start of its timeline.
    pub fn seek(&self, position_ticks: i64) {
        let duration = self.with_state(|st| st.snapshot.as_ref().map_or(0, |s| s.duration_ticks));
        let latest_seek = (duration - END_SEEK_MARGIN_TICKS).max(0);
        self.transport(TransportAction::Seek, position_ticks.clamp(0, latest_seek));
    }

    fn transport(&self, action: TransportAction, position_ticks: i64) {
        let Some(session_key) = self.shown_session() else {
            return;
        };
        self.post(Command::Transport {
            session_key,
            action,
            position_ticks,
        });
    }

    /// Pins the session shown so the engine keeps showing it, or unpins it.
    pub fn toggle_pin(&self) {
        if let Some(session_key) = self.shown_session() {
            self.post(Command::TogglePin { session_key });
        }
    }

    /// Brings the browser window or tab the engine tracks to the front, off the calling thread (C#
    /// `TryActivateCurrentMediaWindow`). Does nothing when the engine did not start.
    pub fn activate_browser(&self) {
        let Some(host) = self.host.clone() else {
            return;
        };
        let spawned = thread::Builder::new()
            .name("vn-media-activate".to_owned())
            .spawn(move || {
                if !host.browser_tab_action(BrowserTabAction::Activate) {
                    log::info("MEDIA", "no browser window to activate");
                }
            });
        if let Err(e) = spawned {
            log::error("MEDIA", &format!("activate thread failed: {e}"));
        }
    }

    /// Applies changed media settings.
    pub fn configure(&self, config: MediaConfig) {
        self.post(Command::Configure(config));
    }

    /// Tells the worker whether the Media page is open, which gates the subtitle lookups.
    pub fn set_lyrics_visible(&self, visible: bool) {
        self.post(Command::LyricsVisible(visible));
    }

    fn shown_session(&self) -> Option<String> {
        self.with_state(|st| st.snapshot.as_ref().map(|s| s.session_key.clone()))
    }

    /// Queues `command` for the worker and wakes it.
    fn post(&self, command: Command) {
        let _ = self.commands.send(command);
        self.bell.ring();
    }
}

#[cfg(windows)]
impl Drop for MediaFeed {
    fn drop(&mut self) {
        // Replacing the sender disconnects the inbox; the ring wakes the worker so it sees that.
        self.commands = mpsc::channel().0;
        self.bell.ring();
    }
}

/// The started engine and the event queue it publishes to.
#[cfg(windows)]
struct Engine {
    host: Arc<MediaEngineHost>,
    session: i64,
}

#[cfg(windows)]
impl Drop for Engine {
    fn drop(&mut self) {
        self.host.stop();
        let _ = destroy_media_event_session(self.session);
    }
}

#[cfg(windows)]
fn start_engine(config: &MediaConfig) -> Result<Engine, String> {
    let session = create_media_event_session(0).map_err(|e| format!("event queue: {e:?}"))?;
    let body = json!({ "enableBrowserUrlInspection": config.browser_url_inspection });
    let host = serde_json::to_vec(&body)
        .map_err(|e| e.to_string())
        .and_then(|bytes| MediaEngineHost::new(session, &bytes).map_err(|e| format!("{e:?}")));
    let host = match host {
        Ok(host) => Arc::new(host),
        Err(e) => {
            let _ = destroy_media_event_session(session);
            return Err(e);
        }
    };
    let engine = Engine { host, session };
    engine
        .host
        .start()
        .map_err(|e| format!("engine start: {e:?}"))?;
    Ok(engine)
}
fn update(shared: &Shared, f: impl FnOnce(&mut MediaState)) {
    if let Ok(mut state) = shared.lock() {
        f(&mut state);
    }
}

/// An album art read for one track.
#[cfg(windows)]
struct ArtRequest {
    key: String,
    source_app_id: String,
    decode: DecodeOptions,
    /// Allowed to look the cover up on the network when the player has none.
    online: bool,
    title: String,
    artist: String,
    /// The active browser tab's site origin, when URL inspection found one.
    browser_origin: String,
    /// Address of the page that plays the track, when URL inspection found it.
    browser_page: String,
}

/// State of the event thread.
#[cfg(windows)]
struct Worker {
    shared: Shared,
    config: MediaConfig,
    tracker: TrackTracker,
    lyrics: LyricsCoordinator,
    canvas: crate::media_canvas::CanvasCoordinator,
    art: Sender<ArtRequest>,
    art_key: String,
}

#[cfg(windows)]
impl Worker {
    fn new(shared: Shared, engine: &Engine, config: MediaConfig) -> Self {
        let (art, art_inbox) = mpsc::channel();
        let art_shared = Arc::clone(&shared);
        if let Err(e) = thread::Builder::new()
            .name("vn-media-art".to_owned())
            .spawn(move || run_art(&art_shared, &art_inbox))
        {
            log::error("MEDIA", &format!("artwork thread failed: {e}"));
        }
        Self {
            canvas: crate::media_canvas::CanvasCoordinator::new(config.canvas, engine.session),
            lyrics: LyricsCoordinator::new(config.lyrics.clone(), engine.session),
            shared,
            config,
            tracker: TrackTracker::default(),
            art,
            art_key: String::new(),
        }
    }

    fn run(mut self, engine: &Engine, inbox: &Receiver<Command>, bell: &Doorbell) {
        let Some(queue) = acquire_media_event_session(engine.session) else {
            log::error("MEDIA", "event queue vanished");
            return;
        };
        let started = Instant::now();
        let mut events = Vec::with_capacity(DRAIN_LIMIT);
        let mut polled = false;
        loop {
            // Events and commands wake this wait; until the first-poll grace ends, a timeout marks the poll as done.
            bell.wait_with(&queue, FIRST_POLL_GRACE.checked_sub(started.elapsed()));
            events.clear();
            queue.drain_into(&mut events, DRAIN_LIMIT);
            let mut published = !events.is_empty();
            for event in events.drain(..) {
                self.handle(event);
            }
            if !polled && started.elapsed() >= FIRST_POLL_GRACE {
                polled = true;
                published = true;
                update(&self.shared, |st| st.polled = true);
            }
            loop {
                match inbox.try_recv() {
                    Ok(command) => {
                        self.execute(&engine.host, command);
                        published = true;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            if published {
                crate::notch::wake();
            }
        }
    }

    fn handle(&mut self, event: MediaEvent) {
        match event {
            MediaEvent::SnapshotChanged { snapshot } => {
                if snapshot.is_playing || !snapshot.track.is_empty() {
                    self.apply(Arc::new(snapshot));
                } else {
                    self.clear();
                }
            }
            other => {
                if self.lyrics.on_event(&other) {
                    let lyrics = self.lyrics.state().clone();
                    update(&self.shared, |st| st.lyrics = lyrics);
                } else if self.canvas.on_event(&other) {
                    let canvas = self.canvas.canvas();
                    update(&self.shared, |st| st.canvas = canvas);
                }
            }
        }
    }

    /// Nothing plays and no track is published.
    fn clear(&mut self) {
        self.tracker.clear();
        self.lyrics.on_media(None, MediaPlatform::Unknown);
        self.canvas.on_media(None, MediaPlatform::Unknown);
        self.art_key.clear();
        let lyrics = self.lyrics.state().clone();
        update(&self.shared, |st| {
            *st = MediaState {
                polled: true,
                track_generation: st.track_generation,
                display: no_media_text(),
                lyrics,
                ..MediaState::default()
            };
        });
        log::info("MEDIA", "no session published");
    }

    /// Applies a published snapshot: display text, track identity, art, lyrics.
    fn apply(&mut self, s: Arc<EngineSnapshot>) {
        let pending = s.is_metadata_pending;
        let text = TrackText {
            title: if pending { "\u{2026}" } else { &s.track },
            artist: if pending { "" } else { &s.artist },
            source: &s.media_source,
        };
        let shown = self.tracker.update(text, |label| {
            MediaPlatform::parse(label) == MediaPlatform::Browser
        });
        let platform = platform_of(&s, &shown);
        self.lyrics.on_media(Some(&s), platform);
        self.canvas.on_media(Some(&s), platform);
        let art_request = self.art_request(&s, platform);
        if shown.is_new_track {
            log::info(
                "MEDIA",
                &format!(
                    "{} '{}' by '{}' playing={} pinned={}",
                    s.source_app_id, s.track, s.artist, s.is_playing, s.is_pinned
                ),
            );
        }
        let published = Published {
            display: display_text(&s, &shown, pending),
            snapshot: s,
            platform,
            shown,
            lyrics: self.lyrics.state().clone(),
            canvas: self.canvas.canvas(),
            art_key: self.art_key.clone(),
            art_requested: art_request.is_some(),
        };
        update(&self.shared, |st| published.store(st));
        if let Some(request) = art_request {
            let _ = self.art.send(request);
        }
    }

    /// The art read for `s` when its art key changed (C# `{source}|{track}|{artist}`).
    fn art_request(&mut self, s: &EngineSnapshot, platform: MediaPlatform) -> Option<ArtRequest> {
        let key = if s.track.is_empty() || s.is_metadata_pending {
            String::new()
        } else {
            format!(
                "{}|{}|{}|{}",
                s.source_app_id, s.track, s.artist, s.browser_page
            )
        };
        if key == self.art_key {
            return None;
        }
        self.art_key.clone_from(&key);
        (!key.is_empty()).then(|| ArtRequest {
            key,
            source_app_id: s.source_app_id.clone(),
            online: self.config.online_artwork
                && (matches!(platform, MediaPlatform::YouTube | MediaPlatform::Browser)
                    || !s.browser_page.is_empty()),
            title: s.track.clone(),
            artist: s.artist.clone(),
            browser_origin: s.browser_origin.clone(),
            browser_page: s.browser_page.clone(),
            decode: DecodeOptions {
                keep_framing: platform == MediaPlatform::SoundCloud,
                smart_crop: self.config.smart_crop,
                subject_blur: self.config.subject_blur,
            },
        })
    }

    fn execute(&mut self, host: &MediaEngineHost, command: Command) {
        match command {
            Command::Transport {
                session_key,
                action,
                position_ticks,
            } => transport(host, &self.shared, (&session_key, action, position_ticks)),
            Command::TogglePin { session_key } => {
                let pinned = host.toggle_pin(&session_key, self.config.keep_pinned_on_track_change);
                log::info("MEDIA", &format!("pinned={pinned}"));
                update(&self.shared, |st| {
                    if let Some(s) = st.snapshot.as_mut()
                        && s.session_key == session_key
                    {
                        Arc::make_mut(s).is_pinned = pinned;
                    }
                });
            }
            Command::Configure(config) => {
                host.set_browser_url_inspection(config.browser_url_inspection);
                self.lyrics.configure(config.lyrics.clone());
                self.canvas.configure(config.canvas);
                let canvas = self.canvas.canvas();
                let lyrics = self.lyrics.state().clone();
                update(&self.shared, |st| {
                    st.canvas = canvas;
                    st.lyrics = lyrics;
                });
                self.config = config;
            }
            Command::LyricsVisible(visible) => {
                self.lyrics.set_visible(visible);
                self.canvas.set_visible(visible);
            }
        }
    }
}

/// Sends a transport command if the session it was aimed at is still the one shown.
#[cfg(windows)]
fn transport(host: &MediaEngineHost, shared: &Shared, command: (&str, TransportAction, i64)) {
    let (session_key, action, position_ticks) = command;
    let shown = shared.lock().is_ok_and(|st| {
        st.snapshot
            .as_ref()
            .is_some_and(|s| s.session_key == session_key)
    });
    if !shown {
        log::info("MEDIA", "transport dropped: the shown session changed");
        return;
    }
    match host.transport(action, position_ticks) {
        Ok(true) => log::info("MEDIA", &format!("{action:?} sent")),
        Ok(false) => log::error("MEDIA", &format!("{action:?} rejected by the player")),
        Err(e) => log::error("MEDIA", &format!("{action:?} failed: {e:?}")),
    }
}

/// The platform of the session: its rendered source label, else its app id.
#[cfg(windows)]
fn platform_of(s: &EngineSnapshot, shown: &DisplayUpdate) -> MediaPlatform {
    match MediaPlatform::parse(&shown.source) {
        MediaPlatform::Unknown => classify_app_id(&s.source_app_id).platform,
        platform => platform,
    }
}

/// Title and artist lines (C# `ResolveDisplayText`, with the pending-metadata placeholder).
#[cfg(windows)]
fn display_text(s: &EngineSnapshot, shown: &DisplayUpdate, pending: bool) -> DisplayText {
    if pending {
        return DisplayText {
            title: "\u{2026}".to_owned(),
            artist: String::new(),
        };
    }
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
            &shown.source,
            &crate::i18n::tr("media.unknownArtist"),
        ),
    }
}

/// The placeholder lines shown when nothing plays.
fn no_media_text() -> DisplayText {
    DisplayText {
        title: crate::i18n::tr("media.noMedia"),
        artist: crate::i18n::tr("media.artistName"),
    }
}

/// C# `MediaUpdateQueue.SameTrack`: same title (ignoring case) in the same session.
#[cfg(windows)]
fn same_track(a: &EngineSnapshot, b: &EngineSnapshot) -> bool {
    a.track.to_lowercase() == b.track.to_lowercase()
        && (a.session_key.is_empty() || b.session_key.is_empty() || a.session_key == b.session_key)
}

/// What one applied snapshot writes into the shared state.
#[cfg(windows)]
struct Published {
    snapshot: Arc<EngineSnapshot>,
    platform: MediaPlatform,
    shown: DisplayUpdate,
    display: DisplayText,
    lyrics: LyricsState,
    canvas: Option<Arc<str>>,
    art_key: String,
    art_requested: bool,
}

#[cfg(windows)]
impl Published {
    /// Stores the snapshot; the art of the previous track stays while the same track's art reloads.
    fn store(self, st: &mut MediaState) {
        let same = st
            .snapshot
            .as_ref()
            .is_some_and(|old| same_track(old, &self.snapshot));
        if st.art_key != self.art_key {
            if !same {
                st.artwork = None;
            }
            st.artwork_pending = self.art_requested;
            st.art_key = self.art_key;
        }
        if self.shown.is_new_track {
            st.track_generation += 1;
        }
        st.snapshot = Some(self.snapshot);
        st.platform = self.platform;
        st.source = self.shown.source;
        st.display = self.display;
        st.lyrics = self.lyrics;
        st.canvas = self.canvas;
        st.polled = true;
    }
}

/// The art thread's runtime and SMTC connection.
#[cfg(windows)]
fn connect_art() -> Result<(tokio::runtime::Runtime, WinRtSmtcAdapter), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| format!("artwork runtime failed: {e}"))?;
    let adapter = runtime
        .block_on(WinRtSmtcAdapter::connect(Arc::new(SmtcDirtyFlags::new())))
        .map_err(|e| format!("artwork SMTC unavailable: {e:?}"))?;
    Ok((runtime, adapter))
}

/// The art thread: reads thumbnails through its own SMTC connection.
#[cfg(windows)]
fn run_art(shared: &Shared, inbox: &Receiver<ArtRequest>) {
    let _com = ArtCom::init();
    let (runtime, adapter) = match connect_art() {
        Ok(connected) => connected,
        Err(e) => {
            log::error("MEDIA", &e);
            while inbox.recv().is_ok() {
                update(shared, |st| st.artwork_pending = false);
                crate::notch::wake();
            }
            return;
        }
    };
    let mut generation = 0_u64;
    while let Ok(mut request) = inbox.recv() {
        while let Ok(newer) = inbox.try_recv() {
            request = newer;
        }
        let art = read_art(&runtime, &adapter, shared, &request);
        let art = art.map(|mut art| {
            generation += 1;
            art.generation = generation;
            Arc::new(art)
        });
        update(shared, |st| {
            if st.art_key == request.key {
                if art.is_some() || st.artwork.is_none() {
                    st.artwork = art;
                }
                st.artwork_pending = false;
            }
        });
        crate::notch::wake();
    }
}

/// Reads and decodes the thumbnail of `request`, retrying while SMTC has not attached it yet.
#[cfg(windows)]
fn read_art(
    runtime: &tokio::runtime::Runtime,
    adapter: &WinRtSmtcAdapter,
    shared: &Shared,
    request: &ArtRequest,
) -> Option<Artwork> {
    if media_online_art::has_channel_path(&request.browser_page)
        && let Some(art) = page_art(request)
    {
        return Some(art);
    }
    if let Some(art) = known_video_art(shared, request) {
        return Some(art);
    }
    for attempt in 0..ART_ATTEMPTS {
        if attempt > 0 {
            thread::sleep(ART_RETRY);
        }
        if !shared.lock().is_ok_and(|st| st.art_key == request.key) {
            return None;
        }
        match runtime.block_on(adapter.thumbnail_bytes(
            &request.source_app_id,
            &request.title,
            &request.artist,
        )) {
            Ok(Some(bytes)) => {
                if let Some(art) = browser_icon_art(request, &bytes) {
                    return Some(art);
                }
                return decode_logged(&bytes, request.decode);
            }
            Ok(None) => {}
            Err(e) => log::error("MEDIA", &format!("artwork failed: {e:?}")),
        }
    }
    online_art(shared, request)
}

/// The `YouTube` thumbnail of a browser track whose video id the engine already resolved, preferred over an SMTC
/// thumbnail that can be just the browser's own icon (Brave reports its logo for some YouTube videos).
#[cfg(windows)]
fn known_video_art(shared: &Shared, request: &ArtRequest) -> Option<Artwork> {
    if !request.online {
        return None;
    }
    let video_id = {
        let guard = shared.lock().ok()?;
        let snapshot = guard.snapshot.as_ref()?;
        if snapshot.track != request.title || snapshot.artist != request.artist {
            return None;
        }
        snapshot.youtube_video_id.clone()
    };
    let bytes = media_online_art::fetch_video(&video_id)?;
    decode_logged(&bytes, request.decode)
}

#[cfg(windows)]
fn online_art(shared: &Shared, request: &ArtRequest) -> Option<Artwork> {
    if !request.online {
        return None;
    }
    if !request.browser_page.is_empty() {
        return page_art(request).or_else(|| favicon_art(request));
    }
    let video_id = shared
        .lock()
        .ok()?
        .snapshot
        .as_ref()
        .map(|s| s.youtube_video_id.clone())
        .unwrap_or_default();
    if let Some(bytes) = media_online_art::fetch(&video_id, &request.title, &request.artist) {
        return decode_logged(&bytes, request.decode);
    }
    favicon_art(request)
}

/// A browser track whose SMTC thumbnail is just the browser's own icon gets the page's cover or the site icon.
#[cfg(windows)]
fn browser_icon_art(request: &ArtRequest, smtc: &[u8]) -> Option<Artwork> {
    if !request.online
        || request.browser_origin.is_empty()
        || !media_favicon::matches_browser_icon(smtc, &request.source_app_id)
    {
        return None;
    }
    page_art(request).or_else(|| favicon_art(request))
}

/// The cover named by the page that plays the track.
#[cfg(windows)]
fn page_art(request: &ArtRequest) -> Option<Artwork> {
    if !request.online || request.browser_page.is_empty() {
        return None;
    }
    let bytes = media_online_art::fetch_page(&request.browser_page)?;
    log::info("MEDIA", "cover from the web page");
    decode_logged(&bytes, request.decode)
}

/// The site favicon of the active browser tab, when the network lookup is allowed.
#[cfg(windows)]
fn favicon_art(request: &ArtRequest) -> Option<Artwork> {
    if !request.online || request.browser_origin.is_empty() {
        return None;
    }
    let bytes = media_favicon::fetch(&request.browser_origin)?;
    decode_logged(&bytes, request.decode)
}

/// Initializes COM on the artwork worker thread for shell icon extraction.
#[cfg(windows)]
struct ArtCom {
    active: bool,
}

#[cfg(windows)]
impl ArtCom {
    fn init() -> Self {
        // SAFETY: initializes COM for this worker thread only; balanced by Drop.
        let hr = unsafe {
            windows_sys::Win32::System::Com::CoInitializeEx(
                std::ptr::null(),
                windows_sys::Win32::System::Com::COINIT_MULTITHREADED.cast_unsigned(),
            )
        };
        Self { active: hr >= 0 }
    }
}

#[cfg(windows)]
impl Drop for ArtCom {
    fn drop(&mut self) {
        if self.active {
            // SAFETY: balances the successful CoInitializeEx above on this thread.
            unsafe { windows_sys::Win32::System::Com::CoUninitialize() };
        }
    }
}

#[cfg(windows)]
fn decode_logged(bytes: &[u8], options: DecodeOptions) -> Option<Artwork> {
    let art = media_art::decode_with(bytes, options);
    match &art {
        Some(art) => log::info("MEDIA", &format!("artwork {}x{}", art.width, art.height)),
        None => log::error("MEDIA", "artwork is not a readable image"),
    }
    art
}

/// Linux stand-in for the M10 `TransportAction`: the media engine is not ported to this platform yet.
#[cfg(not(windows))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportAction {
    TogglePlayPause,
    Next,
    Previous,
    Seek,
}

/// Linux stand-in for the M10 `MediaSnapshot`, with the same fields.
#[cfg(not(windows))]
#[derive(Debug, Clone, Default)]
pub struct EngineSnapshot {
    pub session_key: String,
    pub source_app_id: String,
    pub media_source: String,
    pub track: String,
    pub artist: String,
    pub album: String,
    pub youtube_video_id: String,
    pub browser_origin: String,
    pub browser_page: String,
    pub playback_rate: f64,
    pub is_playing: bool,
    pub is_seek_enabled: bool,
    pub duration_ticks: i64,
    pub position_ticks: i64,
    pub is_pinned: bool,
    pub is_picture_in_picture: bool,
    pub is_indeterminate: bool,
    pub is_metadata_pending: bool,
}

#[cfg(not(windows))]
mod mpris;

/// The Linux feed: the shown MPRIS player (see [`mpris`]).
#[cfg(not(windows))]
pub struct MediaFeed {
    shared: Shared,
    backend: Option<mpris::Backend>,
}

#[cfg(not(windows))]
impl MediaFeed {
    /// Starts the MPRIS worker. Without a session bus the feed counts as polled and shows no media.
    #[must_use]
    pub fn start(config: MediaConfig) -> Self {
        let shared = Shared::default();
        let backend = match mpris::Backend::start(Arc::clone(&shared), config) {
            Ok(backend) => Some(backend),
            Err(e) => {
                log::error("MEDIA", &format!("media feed unavailable: {e}"));
                update(&shared, |st| st.polled = true);
                None
            }
        };
        Self { shared, backend }
    }

    /// Runs `f` on the current state without copying it.
    pub fn with_state<T>(&self, f: impl FnOnce(&MediaState) -> T) -> T {
        match self.shared.lock() {
            Ok(state) => f(&state),
            Err(poisoned) => f(&poisoned.into_inner()),
        }
    }

    /// The smoothed timeline at `now_utc_ticks`; `None` when no player is shown.
    #[must_use]
    pub fn progress(&self, now_utc_ticks: i64) -> Option<UiProgressFrame> {
        let backend = self.backend.as_ref()?;
        self.with_state(|st| st.snapshot.is_some())
            .then(|| backend.progress(now_utc_ticks))
    }

    /// Sends a play/pause, next or previous command to the player shown now.
    pub fn send(&self, action: TransportAction) {
        self.post(mpris::Command::Transport(action, 0));
    }

    /// Seeks the player shown now to `position_ticks` from the start of its track.
    pub fn seek(&self, position_ticks: i64) {
        let duration = self.with_state(|st| st.snapshot.as_ref().map_or(0, |s| s.duration_ticks));
        self.post(mpris::Command::Transport(
            TransportAction::Seek,
            mpris::clamp_seek(position_ticks, duration),
        ));
    }

    /// Pins the player shown so the feed keeps showing it, or unpins it.
    pub fn toggle_pin(&self) {
        self.post(mpris::Command::TogglePin);
    }

    /// Brings the shown player's window to the front (MPRIS `Raise`).
    pub fn activate_browser(&self) {
        self.post(mpris::Command::Raise);
    }

    /// Applies changed media settings.
    pub fn configure(&self, config: MediaConfig) {
        self.post(mpris::Command::Configure(config));
    }

    /// Lyrics lookups run in the Windows engine worker; the MPRIS feed has none yet.
    pub fn set_lyrics_visible(&self, _visible: bool) {}

    fn post(&self, command: mpris::Command) {
        if let Some(backend) = &self.backend {
            backend.post(command);
        }
    }
}

#[cfg(test)]
mod gated_tests {
    use super::*;

    fn canvas_on() -> NotchSettings {
        NotchSettings {
            enable_spotify_canvas: true,
            allow_online_canvas: true,
            spotify_canvas_consent_version:
                vnotch_core::settings::normalize::SPOTIFY_CANVAS_CONSENT_VERSION,
            enable_spotify_lyrics: true,
            enable_online_lyrics: true,
            ..NotchSettings::default()
        }
    }

    #[test]
    fn canvas_lookups_need_the_preview_and_the_saved_settings() {
        let (on, off) = (canvas_on(), NotchSettings::default());
        assert!(MediaConfig::gated(&on, &on).canvas);
        assert!(!MediaConfig::gated(&on, &off).canvas);
        assert!(!MediaConfig::gated(&off, &on).canvas);
    }
}
