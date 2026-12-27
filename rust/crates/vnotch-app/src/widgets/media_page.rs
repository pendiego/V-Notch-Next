//! The Media page: album art, the title (or the lyric line sung now) and artist rows, the progress bar with
//! seek, and the transport buttons. Layout is measured from the C# build; coordinates are DIPs from the
//! notch's top-left corner. The rows, the bar and the buttons keep their animation state in
//! [`crate::media_text_model`], [`crate::media_progress_model`] and [`super::media_transport`].

use crate::widgets::canvas::shim::Result;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(not(windows))]
use crate::media_feed::TransportAction;
use vnotch_core::media::platform::MediaPlatform;
use vnotch_core::media::progress::{ProgressState, UiProgressFrame};
#[cfg(windows)]
use vnotch_rust::sys::m10::smtc::TransportAction;

use super::media_background::MediaBackground;
use super::media_progress::ProgressView;
use super::media_transport::Transport;
use super::pill_width::PillContent;
use crate::debug_samples;
use crate::draw::Color;
use crate::easing::{Ease, Motion, now_ms};
use crate::icons::PathPaint;
use crate::media_art::Artwork;
use crate::media_lyrics::{line_index_at, line_text};
use crate::media_feed::{EngineSnapshot, MediaConfig, MediaFeed, MediaState};
use crate::media_progress_model::{Frame, Media, Phase};
use crate::media_text_model::Row;
use crate::ticks::TICKS_PER_SECOND;
use crate::visualizer_math::should_be_compact;

const ART_SIZE: f32 = 102.0;
/// The cover's glow reaches this far past the cover's edge; `GLOW_INNER` is the cover's share of the glow box.
const GLOW_MARGIN: f32 = 14.0;
pub(crate) const GLOW_INNER: f32 = ART_SIZE / (ART_SIZE + 2.0 * GLOW_MARGIN);

const PIN_PATH: &str = "m235.32 81.37l-60.69-60.68a16 16 0 0 0-22.63 0l-53.63 53.8c-10.66-3.34-35-7.37-60.4 13.14a16 16 0 0 0-1.29 23.78L85 159.71l-42.66 42.63a8 8 0 0 0 11.32 11.32L96.29 171l48.29 48.29A16 16 0 0 0 155.9 224h1.13a15.93 15.93 0 0 0 11.64-6.33c19.64-26.1 17.75-47.32 13.19-60L235.33 104a16 16 0 0 0-.01-22.63M224 92.69l-57.27 57.46a8 8 0 0 0-1.49 9.22c9.46 18.93-1.8 38.59-9.34 48.62L48 100.08c12.08-9.74 23.64-12.31 32.48-12.31A40.1 40.1 0 0 1 96.81 91a8 8 0 0 0 9.25-1.51L163.32 32L224 92.68Z";
const PIN_IN_MS: f64 = 240.0;
const PIN_OUT_MS: f64 = 160.0;

/// The two text rows, made on the first frame so they start without a morph.
struct Rows {
    title: Row,
    artist: Row,
}

/// What the page saw of the media state at the last frame.
#[derive(Default)]
struct Seen {
    snapshot: Option<Arc<EngineSnapshot>>,
    track_generation: u64,
}

/// Drawing and input of the Media page, and the connection to the media worker.
pub struct MediaPage {
    feed: Rc<MediaFeed>,
    background: RefCell<MediaBackground>,
    progress: ProgressView,
    transport: Transport,
    rows: RefCell<Option<Rows>>,
    seen: RefCell<Seen>,
    pin: Cell<Motion>,
    pinned_seen: Cell<bool>,
    /// The track that last played and when: only that track keeps the pill for a while once paused.
    last_played: RefCell<Option<(String, Instant)>>,
    show_art_bg: Cell<bool>,
    /// The page was hidden since the last frame, so the bar catches up and the rows restart their scroll.
    refresh: Cell<bool>,
}

/// The lyric the folded pill draws.
pub(crate) struct LyricNow {
    /// The line sung now; `None` in an instrumental gap.
    pub line: Option<String>,
    /// Time to the next line's start.
    pub next_in: Duration,
}

impl MediaPage {
    /// Takes the shared media feed; `blur_effects` is `EnableBlurEffects`.
    #[must_use]
    pub fn new(blur_effects: bool) -> Self {
        Self {
            feed: crate::media_feed::shared(),
            background: RefCell::new(MediaBackground::default()),
            progress: ProgressView::new(blur_effects),
            transport: Transport::new(),
            rows: RefCell::new(None),
            seen: RefCell::new(Seen::default()),
            pin: Cell::new(Motion::at(0.0)),
            pinned_seen: Cell::new(false),
            last_played: RefCell::new(None),
            show_art_bg: Cell::new(true),
            refresh: Cell::new(false),
        }
    }

    /// Applies the `EnableBlurEffects` setting.
    pub fn set_blur_effects(&self, on: bool) {
        self.progress.set_blur_effects(on);
    }

    /// The page left the screen (another tab, or the notch collapsed): animations stop and the bar
    /// catches up with the track the next time the page shows.
    pub fn hidden(&self) {
        self.progress.hidden();
        self.transport.leave();
        if let Some(rows) = self.rows.borrow_mut().as_mut() {
            rows.title.stop();
            rows.artist.stop();
        }
        self.refresh.set(true);
    }

    /// What the compact pill shows: the identity of the track (empty when the compact content is not
    /// wanted) and whether it plays.
    #[must_use]
    pub fn compact_state(&self) -> (String, bool) {
        self.feed.with_state(|st| {
            let playing = st.is_playing();
            let signature = st.signature();
            let mut last = self.last_played.borrow_mut();
            if playing {
                *last = Some((signature.clone(), Instant::now()));
            }
            let recent = playing
                || paused_recently(
                    &signature,
                    last.as_ref().map(|(sig, at)| (sig.as_str(), at.elapsed())),
                );
            let wanted = recent && should_be_compact(st.is_any_media_playing(), st.has_track());
            let track = if wanted {
                st.signature()
            } else {
                String::new()
            };
            (track, st.is_playing())
        })
    }

    /// The source app id of the session the pill shows: the key the volume wheel finds its audio session by
    /// (C# `GetCurrentSourceAppId`).
    #[must_use]
    pub fn session_source(&self) -> String {
        self.feed.with_state(|st| {
            st.snapshot
                .as_ref()
                .map_or_else(String::new, |s| s.source_app_id.clone())
        })
    }

    /// Applies changed media settings.
    pub fn configure(&self, config: MediaConfig) {
        self.feed.configure(config);
    }

    /// The artwork the compact pill shows: the snapshot's sample while it forces the Music pill, else the live art.
    fn compact_art(&self) -> Option<Arc<Artwork>> {
        if debug_samples::pill_sample() == Some(PillContent::Music) {
            return Some(super::music_pill::sample_artwork());
        }
        self.feed.with_state(|st| st.artwork.clone())
    }

    fn sync_pin(&self, pinned: bool) {
        if self.pinned_seen.replace(pinned) != pinned {
            let mut m = self.pin.get();
            let ms = if pinned { PIN_IN_MS } else { PIN_OUT_MS };
            m.retarget(
                now_ms(),
                if pinned { 1.0 } else { 0.0 },
                (ms, Ease::CubicOut),
            );
            self.pin.set(m);
        }
    }

    fn pin_reveal(&self) -> f32 {
        self.pin.get().value(now_ms()).clamp(0.0, 1.0) as f32
    }

    /// The artwork the folded pill's thumbnail shows (the Slint notch draws it as an image), if any.
    pub(crate) fn pill_art(&self) -> Option<Arc<Artwork>> {
        self.compact_art()
    }

    /// How far the thumbnail's pin badge has revealed, `0..=1`: it follows the session's pinned state.
    pub(crate) fn pill_pin_reveal(&self) -> f32 {
        let pinned = self
            .feed
            .with_state(|st| st.snapshot.as_ref().is_some_and(|s| s.is_pinned));
        self.sync_pin(pinned);
        self.pin_reveal()
    }

    /// Plays or pauses the session shown (middle click on the notch, C# `TogglePlayPauseInstantAsync`).
    pub fn toggle_play_pause(&self) {
        self.feed.send(TransportAction::TogglePlayPause);
    }

    /// Skips to the next or previous track (the pill's swipe, C# `ExecuteGestureSwipe*Async`).
    pub fn skip(&self, next: bool) {
        if next {
            self.progress.prepare_next();
            self.feed.send(TransportAction::Next);
        } else {
            let frame = self.feed.progress(crate::ticks::now_ticks()).as_ref().map(engine_frame);
            self.progress.prepare_previous(frame);
            self.feed.send(TransportAction::Previous);
        }
    }

    /// The accent of the artwork in use, which tints the compact bars and the pill's edge; `None` without artwork.
    pub fn wave_tint(&self) -> Option<Color> {
        if debug_samples::pill_sample() == Some(PillContent::Music) {
            return Some(super::music_pill::SAMPLE_TINT);
        }
        let art = self.compact_art()?;
        let mut bg = self.background.borrow_mut();
        bg.sync(Some(art.as_ref()));
        Some(bg.colors().accent)
    }

    /// The synced lyric line sung now; `None` without synced lyrics.
    pub(crate) fn lyric_now(&self) -> Option<LyricNow> {
        let lines = self.feed.with_state(|st| st.lyrics.lines.clone())?;
        let position = self.feed.progress(crate::ticks::now_ticks())?.position_ticks;
        let index = line_index_at(&lines, position);
        let next = index.map_or(0, |i| i + 1);
        Some(LyricNow {
            line: index.and_then(|i| line_text(&lines, i)).map(str::to_owned),
            next_in: lines.lines.get(next).map_or(Duration::from_secs(1), |line| {
                let ticks = (line.start_ticks - position).max(0);
                Duration::from_secs_f64(ticks as f64 / TICKS_PER_SECOND as f64)
            }),
        })
    }
}

pub(crate) fn draw_pin_badge(
    cx: &dyn super::canvas::Canvas,
    (right, bottom): (f32, f32),
    edge_dip: f32,
    reveal: f32,
) -> Result<()> {
    if reveal <= 0.001 || edge_dip < 12.0 {
        return Ok(());
    }
    let s = cx.scale();
    let t = ((edge_dip - 22.0) / 80.0).clamp(0.0, 1.0);
    let diameter = 12.0 + 6.0 * t;
    let offset = (2.0 + t) * s;
    let scale = (0.8 + 0.2 * reveal) * (diameter / 256.0) * s;
    let angle = 35.0 - 12.0 * (1.0 - reveal);
    let matrix = super::canvas::shim::Matrix3x2::translation(-128.0, -128.0)
        * super::canvas::shim::Matrix3x2::scale(scale, scale)
        * super::canvas::shim::Matrix3x2::rotation(angle)
        * super::canvas::shim::Matrix3x2::translation(right - offset, bottom - offset);
    let paint = PathPaint {
        fill: Some(Color(255, 255, 255, (reveal * 255.0) as u8)),
        stroke: None,
    };
    cx.path(PIN_PATH, matrix, &paint)
}

/// The bar model's media update for the state on screen.
pub(crate) fn media_of(st: &MediaState) -> Media<'_> {
    let Some(s) = st.snapshot.as_deref() else {
        return Media {
            source_app: "",
            session_key: "",
            track: "",
            artist: "",
            playing: false,
            position: 0.0,
            duration: 0.0,
            indeterminate: false,
            browser_source: false,
            browser_platform: false,
            rate: 1.0,
        };
    };
    Media {
        source_app: &s.source_app_id,
        session_key: &s.session_key,
        track: &s.track,
        artist: &s.artist,
        playing: s.is_playing,
        position: seconds(s.position_ticks),
        duration: seconds(s.duration_ticks),
        indeterminate: s.is_indeterminate,
        browser_source: is_browser_source(s, st.platform),
        browser_platform: matches!(
            st.platform,
            MediaPlatform::Browser | MediaPlatform::YouTube | MediaPlatform::SoundCloud
        ),
        rate: s.playback_rate,
    }
}

/// C# `MediaProgressHelpers.IsLikelyBrowserProgressSource`.
fn is_browser_source(s: &EngineSnapshot, platform: MediaPlatform) -> bool {
    const APPS: [&str; 6] = ["youtube", "chrome", "msedge", "firefox", "brave", "opera"];
    if matches!(
        platform,
        MediaPlatform::YouTube | MediaPlatform::SoundCloud | MediaPlatform::Browser
    ) || !s.youtube_video_id.trim().is_empty()
    {
        return true;
    }
    let app = s.source_app_id.to_ascii_lowercase();
    APPS.iter().any(|name| app.contains(name))
}

/// The bar model's view of the engine's progress frame.
pub(crate) fn engine_frame(frame: &UiProgressFrame) -> Frame {
    Frame {
        position: seconds(frame.position_ticks),
        duration: seconds(frame.duration_ticks),
        phase: match frame.state {
            ProgressState::Playing => Phase::Playing,
            ProgressState::Seeking => Phase::Seeking,
            _ => Phase::Other,
        },
        indeterminate: frame.show_indeterminate,
        duration_just_changed: frame.duration_just_changed,
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Track positions in seconds are far inside f64's exact range"
)]
fn seconds(ticks: i64) -> f64 {
    ticks as f64 / TICKS_PER_SECOND as f64
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "A position in seconds times the tick rate fits an i64 for any track length"
)]
pub(crate) fn ticks_of(seconds: f64) -> i64 {
    (seconds * TICKS_PER_SECOND as f64) as i64
}

/// How long a paused track keeps the folded pill in its music layout; the pill's exit debounce
/// (`EXIT_DEBOUNCE_MS`, 1.5 s) comes on top, so it leaves about 21.5 s after the pause.
const PAUSED_GRACE: Duration = Duration::from_secs(20);

/// Whether the paused track `current` still counts: it must be the track that last played, `since` ago. A track
/// that never played (a browser tab left paused, a stale session at startup, or the one the user switched to
/// while another played) does not hold the pill in its music layout.
fn paused_recently(current: &str, last: Option<(&str, Duration)>) -> bool {
    last.is_some_and(|(sig, since)| sig == current && since < PAUSED_GRACE)
}

#[cfg(test)]
mod paused_tests {
    use super::*;

    #[test]
    fn paused_track_leaves_the_pill_after_the_grace() {
        assert!(!paused_recently("a", None));
        assert!(paused_recently("a", Some(("a", Duration::from_secs(5)))));
        assert!(!paused_recently("a", Some(("a", PAUSED_GRACE))));
    }

    #[test]
    fn other_paused_track_does_not_inherit_the_grace() {
        // A was playing a second ago, the user switched to B, which is paused.
        assert!(!paused_recently("b", Some(("a", Duration::from_secs(1)))));
    }

    #[test]
    fn total_time_on_the_pill_is_grace_plus_debounce() {
        let total = PAUSED_GRACE.as_secs_f64() * 1000.0 + crate::visualizer_math::EXIT_DEBOUNCE_MS;
        assert!((total - 21_500.0).abs() < f64::EPSILON);
    }
}
