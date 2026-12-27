//! Synced lyrics for the track on screen: Spotify lyrics and `YouTube` subtitles. The shared M10 coordinator does
//! the provider order, cooldowns, single-flight and LRU caching; its results arrive as events on the media feed's
//! queue.

use std::sync::Arc;

#[cfg(windows)]
use serde_json::json;
use vnotch_core::lyrics::ParsedLyrics;
#[cfg(windows)]
use vnotch_core::media::heuristics::build_track_identity;
#[cfg(windows)]
use vnotch_core::media::platform::{MediaPlatform, is_junk_title};
use vnotch_core::settings::model::NotchSettings;
use vnotch_core::settings::normalize::{
    NetworkPrivacyFlags, SPOTIFY_CANVAS_CONSENT_VERSION, network_privacy_allows,
};
#[cfg(windows)]
use vnotch_rust::sys::m10::{LyricsSessionHost, MediaEvent, MediaSnapshot};

#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::ticks::TICKS_PER_SECOND;

/// `NetworkFeature.Subtitles`, the index the core's `network_privacy_allows` reads.
const FEATURE_SUBTITLES: i32 = 3;
/// Lyric results the coordinator keeps (its LRU capacity).
#[cfg(windows)]
const CACHE_CAPACITY: u32 = 32;

/// Lyrics settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsConfig {
    /// Spotify lyrics are fetched (Spotify lyrics and online lyrics on, local-only mode off).
    pub spotify: bool,
    /// Provider list from the settings (`LyricsProviderPriority`), empty for the default order.
    pub provider_order: String,
    /// `YouTube` subtitles are fetched (`EnableYouTubeSubtitles`, with network privacy allowing them).
    pub subtitles: bool,
    /// Subtitle languages in preference order (`SubtitlePriority`), handed to the host as given.
    pub subtitle_priority: String,
    /// Auto-generated caption tracks are a fallback (`!IgnoreYouTubeAutoSubtitles`).
    pub allow_auto_generated: bool,
    /// The folded pill shows lyrics, so subtitle lookups keep running with the Media page closed.
    pub subtitles_while_closed: bool,
}

impl LyricsConfig {
    /// Lyrics gate of the C# lyrics widget and subtitle gate of `FetchSubtitlesForTrack`.
    #[must_use]
    pub fn from_settings(cfg: &NotchSettings) -> Self {
        Self {
            spotify: cfg.enable_spotify_lyrics
                && cfg.enable_online_lyrics
                && !cfg.enable_local_only_mode,
            provider_order: cfg.lyrics_provider_priority.clone(),
            subtitles: cfg.enable_you_tube_subtitles && network_allows(cfg, FEATURE_SUBTITLES),
            subtitle_priority: cfg.subtitle_priority.clone(),
            allow_auto_generated: !cfg.ignore_you_tube_auto_subtitles,
            subtitles_while_closed: cfg.pill_lyrics,
        }
    }
}

/// Whether the privacy settings let the app fetch YouTube subtitles.
pub(crate) fn subtitles_allowed(cfg: &NotchSettings) -> bool {
    network_allows(cfg, FEATURE_SUBTITLES)
}

/// Whether the network privacy settings allow `feature` (C# `NetworkPrivacy.Allows`).
pub(crate) fn network_allows(cfg: &NotchSettings, feature: i32) -> bool {
    network_privacy_allows(
        feature,
        NetworkPrivacyFlags {
            enable_local_only_mode: cfg.enable_local_only_mode,
            enable_online_artwork_lookup: cfg.enable_online_artwork_lookup,
            enable_online_lyrics: cfg.enable_online_lyrics,
            allow_online_subtitles: cfg.allow_online_subtitles,
            allow_online_canvas: cfg.allow_online_canvas,
            enable_spotify_canvas: cfg.enable_spotify_canvas,
            canvas_consent_accepted: cfg.spotify_canvas_consent_version
                == SPOTIFY_CANVAS_CONSENT_VERSION,
            allow_online_weather: cfg.allow_online_weather,
            allow_online_ai: cfg.allow_online_ai,
        },
    )
}

/// Lyrics of the track on screen.
#[derive(Clone, Default)]
pub struct LyricsState {
    /// A lookup for this track is in flight.
    pub searching: bool,
    /// Parsed lines once a provider matched: the Spotify lyrics, else the `YouTube` subtitles.
    pub lines: Option<Arc<ParsedLyrics>>,
}

/// Starts lookups for the track on screen and collects their results.
#[cfg(windows)]
pub struct LyricsCoordinator {
    host: Arc<LyricsSessionHost>,
    config: LyricsConfig,
    track: String,
    /// The Spotify lyrics lookup of the track on screen.
    job: Option<u64>,
    /// The `YouTube` subtitle lookup of the video on screen.
    subtitle_job: Option<u64>,
    /// The video the subtitles were last requested for (empty for none).
    subtitle_video: String,
    /// Whether the Media page is open; subtitles are only fetched then (C# `CanFetchSyncedText`).
    visible: bool,
    /// The video on screen, whether or not its subtitles were requested.
    screen_video: String,
    spotify_lines: Option<Arc<ParsedLyrics>>,
    subtitle_lines: Option<Arc<ParsedLyrics>>,
    state: LyricsState,
}

#[cfg(windows)]
impl LyricsCoordinator {
    /// A coordinator whose results are pushed to the media event queue `session`.
    #[must_use]
    pub fn new(config: LyricsConfig, session: i64) -> Self {
        let coordinator = Self {
            host: Arc::new(LyricsSessionHost::new(session, CACHE_CAPACITY)),
            config,
            track: String::new(),
            job: None,
            subtitle_job: None,
            subtitle_video: String::new(),
            visible: false,
            screen_video: String::new(),
            spotify_lines: None,
            subtitle_lines: None,
            state: LyricsState::default(),
        };
        coordinator.apply_subtitle_config();
        coordinator
    }

    /// Applies changed settings; the next track change uses them. Changed subtitle settings are sent to the host
    /// and the video on screen is requested again.
    pub fn configure(&mut self, config: LyricsConfig) {
        if self.config.spotify && !config.spotify {
            // Local-only mode or "online lyrics" off: no result of a running lookup may arrive and the lines shown go.
            self.job = None;
            self.spotify_lines = None;
            self.state.searching = false;
            self.publish();
        }
        let subtitles_changed = self.config.subtitles != config.subtitles
            || self.config.subtitle_priority != config.subtitle_priority
            || self.config.allow_auto_generated != config.allow_auto_generated
            || (config.subtitles_while_closed && !self.config.subtitles_while_closed);
        self.config = config;
        if !subtitles_changed {
            return;
        }
        self.apply_subtitle_config();
        self.subtitle_video.clear();
        self.subtitle_job = None;
        self.subtitle_lines = None;
        self.publish();
        self.request_subtitles();
    }

    /// The Media page opened or closed. Opening it requests the video on screen again (C# expand path).
    pub fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible {
            self.subtitle_video.clear();
            self.request_subtitles();
        }
    }

    /// The media on screen changed (`None` when nothing plays); starts lookups for a new track and for a new video.
    pub fn on_media(&mut self, snapshot: Option<&MediaSnapshot>, platform: MediaPlatform) {
        let track =
            snapshot.map_or_else(String::new, |s| build_track_identity(&s.track, &s.artist));
        if track != self.track {
            self.track = track;
            self.job = None;
            self.spotify_lines = None;
            self.subtitle_video.clear();
            self.subtitle_job = None;
            self.subtitle_lines = None;
            self.state = LyricsState::default();
            if let Some(s) = snapshot.filter(|s| self.wants_lyrics(s, platform)) {
                self.start_lookup(s);
            }
        }
        self.screen_video = snapshot.map_or_else(String::new, |s| s.youtube_video_id.clone());
        self.request_subtitles();
    }

    /// Starts the Spotify lyrics lookup of the track on screen.
    fn start_lookup(&mut self, s: &MediaSnapshot) {
        match self.request(s) {
            Ok(job) => {
                log::info(
                    "LYRICS",
                    &format!("lookup '{}' by '{}' (job {job})", s.track, s.artist),
                );
                self.job = Some(job);
                self.state.searching = true;
            }
            Err(e) => log::error("LYRICS", &format!("lookup rejected: {e}")),
        }
    }

    fn request(&self, s: &MediaSnapshot) -> Result<u64, String> {
        let body = json!({
            "title": s.track,
            "artist": s.artist,
            "album": s.album,
            "durationSeconds": s.duration_ticks / TICKS_PER_SECOND,
            "providerOrder": self.config.provider_order,
            "findWordTiming": true,
        });
        let bytes = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
        self.host
            .fetch_lyrics_async(&bytes)
            .map_err(|e| format!("{e:?}"))
    }

    /// Starts the `YouTube` subtitle lookup once for the video on screen, while the Media page is open or the folded
    /// pill shows lyrics (C# `FetchSubtitlesForTrack`, gated by `CanFetchSyncedText`).
    fn request_subtitles(&mut self) {
        if !self.config.subtitles || (!self.visible && !self.config.subtitles_while_closed) {
            return;
        }
        if self.screen_video == self.subtitle_video {
            return;
        }
        let video = self.screen_video.clone();
        self.subtitle_video.clone_from(&video);
        self.subtitle_job = None;
        self.subtitle_lines = None;
        self.publish();
        if video.is_empty() {
            return;
        }
        match self.host.fetch_subtitles_async(&video, false) {
            Ok(job) => self.subtitle_job = Some(job),
            Err(e) => log::error("LYRICS", &format!("subtitle lookup rejected: {e:?}")),
        }
    }

    /// Sends the subtitle preferences to the host (C# `YouTubeSubtitleService.SetMode` and
    /// `SetIgnoreAutoGenerated`).
    fn apply_subtitle_config(&self) {
        let body = json!({
            "preferredLanguage": self.config.subtitle_priority,
            "allowAutoGenerated": self.config.allow_auto_generated,
        });
        let result = serde_json::to_vec(&body)
            .map_err(|e| e.to_string())
            .and_then(|bytes| {
                self.host
                    .configure_subtitles(&bytes)
                    .map_err(|e| format!("{e:?}"))
            });
        if let Err(e) = result {
            log::error("LYRICS", &format!("subtitle settings rejected: {e}"));
        }
    }

    /// The C# lyrics widget only runs for Spotify tracks with a known length; Spotify's ads ("Advertisement")
    /// and placeholder titles have no lyrics.
    fn wants_lyrics(&self, s: &MediaSnapshot, platform: MediaPlatform) -> bool {
        self.config.spotify
            && platform == MediaPlatform::Spotify
            && s.duration_ticks > 0
            && !is_junk_title(&s.track, &s.artist)
    }

    /// Applies a finished lookup; returns whether the event was a lyrics or subtitle result.
    pub fn on_event(&mut self, event: &MediaEvent) -> bool {
        match event {
            MediaEvent::LyricsCompleted {
                job_id,
                provider,
                lyrics,
            } => {
                self.lyrics_done(*job_id, provider, lyrics.as_ref());
                true
            }
            MediaEvent::LyricsPreview {
                job_id,
                provider,
                lyrics,
            } => {
                self.lyrics_preview(*job_id, provider, lyrics.as_ref());
                true
            }
            MediaEvent::SubtitlesCompleted { job_id, lyrics, .. } => {
                self.subtitles_done(*job_id, lyrics.as_ref());
                true
            }
            _ => false,
        }
    }

    /// A line-synced result shown while the word-timed lookup goes on (C# `lyricsPreview`).
    fn lyrics_preview(&mut self, job_id: u64, provider: &str, lyrics: Option<&ParsedLyrics>) {
        if self.job != Some(job_id) {
            return;
        }
        let Some(parsed) = non_empty(lyrics) else {
            return;
        };
        log::info("LYRICS", &format!("preview from '{provider}'"));
        self.state.searching = false;
        self.spotify_lines = Some(parsed);
        self.publish();
    }

    fn lyrics_done(&mut self, job_id: u64, provider: &str, lyrics: Option<&ParsedLyrics>) {
        if self.job != Some(job_id) {
            return;
        }
        self.job = None;
        let lines = non_empty(lyrics);
        match &lines {
            Some(parsed) => log::info(
                "LYRICS",
                &format!("provider '{provider}' matched {} lines", parsed.lines.len()),
            ),
            None => log::info("LYRICS", "no provider matched"),
        }
        self.state.searching = false;
        self.spotify_lines = lines;
        self.publish();
    }

    fn subtitles_done(&mut self, job_id: u64, lyrics: Option<&ParsedLyrics>) {
        if self.subtitle_job != Some(job_id) {
            return;
        }
        self.subtitle_job = None;
        self.subtitle_lines = non_empty(lyrics);
        self.publish();
    }

    /// Shows the Spotify lyrics when there are any, else the `YouTube` subtitles.
    fn publish(&mut self) {
        self.state.lines = self
            .spotify_lines
            .clone()
            .or_else(|| self.subtitle_lines.clone());
    }

    /// Lyrics of the track on screen.
    #[must_use]
    pub const fn state(&self) -> &LyricsState {
        &self.state
    }
}

/// The parsed lyrics as shared, unless they have no lines.
#[cfg(windows)]
fn non_empty(lyrics: Option<&ParsedLyrics>) -> Option<Arc<ParsedLyrics>> {
    lyrics
        .filter(|parsed| !parsed.lines.is_empty())
        .map(|parsed| Arc::new(parsed.clone()))
}

/// Index of the lyric line sung at `position_ticks`: the last line that has started.
#[must_use]
pub fn line_index_at(lyrics: &ParsedLyrics, position_ticks: i64) -> Option<usize> {
    lyrics
        .lines
        .partition_point(|line| line.start_ticks <= position_ticks)
        .checked_sub(1)
}

/// Text of line `index`; `None` on a blank line.
#[must_use]
pub fn line_text(lyrics: &ParsedLyrics, index: usize) -> Option<&str> {
    let line = lyrics.lines.get(index)?;
    let start = usize::try_from(line.utf8_offset).ok()?;
    let end = start.checked_add(usize::try_from(line.utf8_len).ok()?)?;
    lyrics.text.get(start..end).filter(|t| !t.trim().is_empty())
}

/// Word timings of line `index`: `(start_ticks, end_ticks, byte_start, byte_end)` within the line text.
#[must_use]
pub fn line_words(lyrics: &ParsedLyrics, index: usize) -> Vec<(i64, i64, usize, usize)> {
    let Some(line) = lyrics.lines.get(index) else {
        return Vec::new();
    };
    let first = line.word_offset as usize;
    lyrics
        .words
        .get(first..first + line.word_count as usize)
        .unwrap_or_default()
        .iter()
        .map(|w| {
            let a = w.utf8_offset as usize;
            (w.start_ticks, w.end_ticks, a, a + w.utf8_len as usize)
        })
        .collect()
}
