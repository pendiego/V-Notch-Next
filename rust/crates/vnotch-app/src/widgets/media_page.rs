//! The Media page: album art, the title (or the lyric line sung now) and artist rows, the progress bar with
//! seek, and the transport buttons. Layout is measured from the C# build; coordinates are DIPs from the
//! notch's top-left corner. The rows, the bar and the buttons keep their animation state in
//! [`crate::media_text_model`], [`crate::media_progress_model`] and [`super::media_transport`].

#[cfg(not(windows))]
use crate::widgets::canvas::shim::Result;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::media::platform::MediaPlatform;
use vnotch_core::media::progress::{ProgressState, UiProgressFrame};
#[cfg(windows)]
use vnotch_rust::sys::m10::smtc::TransportAction;
#[cfg(not(windows))]
use crate::media_feed::TransportAction;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

use super::art::{ArtCache, ArtShape};
use super::media_background::MediaBackground;
use super::media_progress::ProgressView;
use super::media_transport::Transport;
use super::pill_width::PillContent;
#[cfg(windows)]
use super::shell::{NotchSpace, text};
use crate::debug_samples;
use crate::draw::{Anchor, Color};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::easing::{Ease, Motion, now_ms};
use crate::i18n;
use crate::icon_data;
use crate::icons::PathPaint;
use crate::media_art::Artwork;
use crate::media_feed::{EngineSnapshot, MediaConfig, MediaFeed, MediaState};
use crate::media_lyrics::line_at;
use crate::media_progress_model::{Frame, Media, Phase};
use crate::media_text_model::Row;
use crate::ticks::{TICKS_PER_SECOND, now_ticks};
use crate::visualizer_math::{THUMB_RADIUS, THUMB_SIZE, should_be_compact};

const WHITE_DIM: Color = Color(255, 255, 255, 115);

const ART_LEFT: f32 = 12.0;
const ART_TOP: f32 = 32.0;
const ART_SIZE: f32 = 102.0;
const ART_RADIUS: f32 = 14.0;
const ART_CENTER: (f32, f32) = (63.0, 83.0);
/// The cover's glow reaches this far past the cover's edge; `GLOW_INNER` is the cover's share of the glow box.
const GLOW_MARGIN: f32 = 14.0;
pub(crate) const GLOW_INNER: f32 = ART_SIZE / (ART_SIZE + 2.0 * GLOW_MARGIN);

const TEXT_LEFT: f32 = 122.0;
const TEXT_WIDTH: f32 = 179.0;
const TITLE_Y: f32 = 42.0;
const TITLE_SIZE: f32 = 16.0;
const ARTIST_Y: f32 = 62.0;
const ARTIST_SIZE: f32 = 12.0;
/// Height of the clip a text row scrolls and slides in.
const ROW_HEIGHT: f32 = 22.0;

const READY_TIMEOUT: Duration = Duration::from_secs(6);
const READY_POLL: Duration = Duration::from_millis(100);
const PIN_PATH: &str = "M6,3 Q5,3 5,4 Q5,5 6,5 L7,5 L7,9 L4.5,11.5 Q4,12 4,13 L9,13 L9,17 L10,19 L11,17 L11,13 L16,13 Q16,12 15.5,11.5 L13,9 L13,5 L14,5 Q15,5 15,4 Q15,3 14,3 Z";
const PIN_IN_MS: f64 = 240.0;
const PIN_OUT_MS: f64 = 160.0;

/// What a row of text is drawn with.
#[derive(Debug, Clone, Copy)]
struct RowStyle {
    y: f32,
    size: f32,
    color: Color,
}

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
    feed: MediaFeed,
    art: ArtCache,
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

impl MediaPage {
    /// Starts the media worker with the media settings `config`; `blur_effects` is `EnableBlurEffects`.
    #[must_use]
    pub fn new(config: MediaConfig, blur_effects: bool) -> Self {
        Self {
            feed: MediaFeed::start(config),
            art: ArtCache::default(),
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

    /// Applies the `ShowMediaArtBackground` setting.
    pub fn set_show_art_background(&self, on: bool) {
        self.show_art_bg.set(on);
    }

    /// Waits until the worker has polled and its art and lyrics lookups have settled; the offscreen
    /// snapshot tool draws once this returns.
    pub fn wait_ready(&self) {
        let deadline = Instant::now() + READY_TIMEOUT;
        while Instant::now() < deadline {
            if self.feed.with_state(settled) {
                return;
            }
            thread::sleep(READY_POLL);
        }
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

    /// The generation of the track shown; it changes with each new track.
    #[must_use]
    pub fn track_generation(&self) -> u64 {
        self.feed.with_state(|st| st.track_generation)
    }

    /// Whether the progress bar is being dragged (C# `BufferingChanged`).
    #[must_use]
    pub fn is_seeking(&self) -> bool {
        self.progress.is_dragging()
    }

    /// Applies changed media settings.
    pub fn configure(&self, config: MediaConfig) {
        self.feed.configure(config);
    }

    /// Tells the feed whether the Media page is open (gates the subtitle lookups).
    pub fn set_lyrics_visible(&self, visible: bool) {
        self.feed.set_lyrics_visible(visible);
    }

    /// The artwork the compact pill shows: the snapshot's sample while it forces the Music pill, else the live art.
    fn compact_art(&self) -> Option<Arc<Artwork>> {
        if debug_samples::pill_sample() == Some(PillContent::Music) {
            return Some(super::music_pill::sample_artwork());
        }
        self.feed.with_state(|st| st.artwork.clone())
    }

    #[cfg(windows)]
    /// Draws the album art thumbnail of the compact pill with its top-left corner at `at` (pixels).
    ///
    /// # Errors
    /// Returns the failing Direct2D call.
    pub fn draw_compact_thumb(&self, cx: &DrawCx<'_>, at: (f32, f32)) -> Result<()> {
        let Some(art) = self.compact_art() else {
            // Browser tabs often have no artwork: keep the slot filled so the pill does not look half empty.
            let size = THUMB_SIZE * cx.scale;
            cx.rounded_rect(
                (at.0, at.1, size, size),
                THUMB_RADIUS * cx.scale,
                Color(255, 255, 255, 0x1F),
            )?;
            let glyph = size * 0.55;
            let inset = (size - glyph) / 2.0;
            return cx.icon(
                icon_data::THUMBNAIL_FALLBACK,
                (at.0 + inset, at.1 + inset, glyph, glyph),
                Color(255, 255, 255, 0x99),
            );
        };
        let size = THUMB_SIZE * cx.scale;
        let shape = ArtShape {
            rect: D2D_RECT_F {
                left: at.0,
                top: at.1,
                right: at.0 + size,
                bottom: at.1 + size,
            },
            radius: THUMB_RADIUS * cx.scale,
            opacity: 1.0,
        };
        let right = at.0 + size;
        let bottom = at.1 + size;
        self.art.fill(cx, shape, &art)?;
        let pinned = self
            .feed
            .with_state(|st| st.snapshot.as_ref().is_some_and(|s| s.is_pinned));
        self.sync_pin(pinned);
        draw_pin_badge(cx, (right, bottom), THUMB_SIZE, self.pin_reveal())
    }

    #[cfg(windows)]
    /// Draws the ambient blurred album-art backdrop behind the expanded Media page.
    ///
    /// # Errors
    /// Returns the failing Direct2D call.
    pub fn draw_backdrop(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        size_dip: (f32, f32),
    ) -> Result<()> {
        if !self.show_art_bg.get() {
            return Ok(());
        }
        self.feed.with_state(|st| {
            let mut bg = self.background.borrow_mut();
            bg.sync(st.artwork.as_deref());
            bg.draw(cx, space, size_dip)
        })
    }

    #[cfg(windows)]
    /// Draws the page's left part into the notch.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub fn draw(&self, cx: &DrawCx<'_>, space: &NotchSpace) -> Result<()> {
        self.feed.with_state(|st| self.draw_state(cx, space, st))
    }

    #[cfg(windows)]
    fn draw_state(&self, cx: &DrawCx<'_>, space: &NotchSpace, st: &MediaState) -> Result<()> {
        let frame = self.feed.progress(now_ticks());
        let engine = frame.as_ref().map(engine_frame);
        self.sync(st, engine);
        self.sync_pin(st.snapshot.as_ref().is_some_and(|s| s.is_pinned));
        let mut bg = self.background.borrow_mut();
        bg.sync(st.artwork.as_deref());
        let colors = bg.colors();
        drop(bg);
        self.transport.present(st.is_playing());
        self.draw_art(cx, space, st.artwork.as_deref())?;
        let title = title_row(st, frame.as_ref());
        self.draw_rows((cx, space), (st, title), (colors.title, colors.artist))?;
        self.progress
            .draw(cx, space, (colors.accent, colors.progress_dark))?;
        self.transport
            .draw(cx, space, self.progress.controls_look())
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

    /// Feeds the bar the media update (when the snapshot changed) and the engine's frame.
    fn sync(&self, st: &MediaState, frame: Option<Frame>) {
        let now = now_ms();
        let changed = {
            let mut seen = self.seen.borrow_mut();
            let same = match (&seen.snapshot, &st.snapshot) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            seen.snapshot.clone_from(&st.snapshot);
            !same
        };
        if changed {
            self.progress.on_media(&media_of(st), true);
        }
        if self.refresh.replace(false) {
            self.progress.catch_up(frame);
            if let Some(rows) = self.rows.borrow_mut().as_mut() {
                let visible = f64::from(TEXT_WIDTH);
                rows.title.restart_scroll(visible, now);
                rows.artist.restart_scroll(visible, now);
            }
        }
        self.progress.render(frame);
    }

    #[cfg(windows)]
    fn draw_art(&self, cx: &DrawCx<'_>, space: &NotchSpace, art: Option<&Artwork>) -> Result<()> {
        match art {
            Some(art) => {
                let (left, top, width, height) =
                    space.rect((ART_LEFT, ART_TOP), (ART_SIZE, ART_SIZE));
                let rect = D2D_RECT_F {
                    left,
                    top,
                    right: left + width,
                    bottom: top + height,
                };
                let shape = ArtShape {
                    rect,
                    radius: ART_RADIUS * cx.scale,
                    opacity: 1.0,
                };
                let glow = space.rect(
                    (ART_LEFT - GLOW_MARGIN, ART_TOP - GLOW_MARGIN),
                    (ART_SIZE + 2.0 * GLOW_MARGIN, ART_SIZE + 2.0 * GLOW_MARGIN),
                );
                self.background.borrow().draw_glow(cx, glow)?;
                self.art.fill(cx, shape, art)?;
                draw_pin_badge(cx, (rect.right, rect.bottom), ART_SIZE, self.pin_reveal())
            }
            None => cx.icon(
                icon_data::THUMBNAIL_FALLBACK,
                space.centered(ART_CENTER, (24.0, 24.0)),
                Color(255, 255, 255, 0x66),
            ),
        }
    }

    #[cfg(windows)]
    /// Moves the title and artist rows to the text of the frame and draws them.
    fn draw_rows(
        &self,
        (cx, space): (&DrawCx<'_>, &NotchSpace),
        (st, (title, dim)): (&MediaState, (String, bool)),
        (title_color, artist_color): (Color, Color),
    ) -> Result<()> {
        let artist = st.display.artist.as_str();
        let new_track = std::mem::replace(
            &mut self.seen.borrow_mut().track_generation,
            st.track_generation,
        ) != st.track_generation;
        let mut slot = self.rows.borrow_mut();
        let rows = match slot.as_mut() {
            Some(rows) => {
                update_rows(cx, rows, (&title, artist), new_track);
                rows
            }
            None => slot.insert(Rows {
                title: Row::new(&title, row_width(cx, &title, TITLE_SIZE)),
                artist: Row::new(artist, row_width(cx, artist, ARTIST_SIZE)),
            }),
        };
        let title_style = RowStyle {
            y: TITLE_Y,
            size: TITLE_SIZE,
            color: if dim { WHITE_DIM } else { title_color },
        };
        let artist_style = RowStyle {
            y: ARTIST_Y,
            size: ARTIST_SIZE,
            color: artist_color,
        };
        draw_row(cx, space, &rows.title, title_style)?;
        draw_row(cx, space, &rows.artist, artist_style)
    }

    /// Right-click on the album art toggles session pinning (C# `Thumbnail_MouseRightButtonUp`).
    pub fn right_click(&self, x: f32, y: f32) -> bool {
        if Self::on_art(x, y) && self.feed.with_state(MediaState::has_track) {
            self.feed.toggle_pin();
            return true;
        }
        false
    }

    /// Left click on the album art opens the browser window of a playing session (C#
    /// `ThumbnailBorder_MouseLeftButtonDown`). The art takes the click either way.
    pub fn press_art(&self, x: f32, y: f32) -> bool {
        if !Self::on_art(x, y) {
            return false;
        }
        if self.feed.with_state(MediaState::is_any_media_playing) {
            self.feed.activate_browser();
        }
        true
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

    /// Whether `(x, y)` is on the album art.
    fn on_art(x: f32, y: f32) -> bool {
        (ART_LEFT..=ART_LEFT + ART_SIZE).contains(&x) && (ART_TOP..=ART_TOP + ART_SIZE).contains(&y)
    }

    #[cfg(windows)]
    /// Plays and sends the transport button under `(x, y)` to the session shown; returns whether one was hit.
    pub fn press_transport(&self, x: f32, y: f32) -> bool {
        let Some(button) = Transport::hit(x, y) else {
            return false;
        };
        self.transport.press(button);
        let frame = self.feed.progress(now_ticks()).as_ref().map(engine_frame);
        match button.action() {
            TransportAction::Previous => self.progress.prepare_previous(frame),
            TransportAction::Next => self.progress.prepare_next(),
            _ => {}
        }
        self.feed.send(button.action());
        true
    }

    /// Starts a seek press when `(x, y)` is on the progress bar of a seekable track; returns whether it did.
    pub fn begin_drag(&self, x: f32, y: f32) -> bool {
        let seekable = self.feed.with_state(MediaState::can_seek);
        self.progress.press(x, y, seekable)
    }

    /// Whether a press on the bar is held.
    pub fn is_dragging(&self) -> bool {
        self.progress.is_pressed()
    }

    /// Moves the held press to `x`.
    pub fn drag_to(&self, x: f32) {
        self.progress.drag(x);
    }

    /// Ends a held press at `(x, y)` and seeks there; returns whether a press was held.
    pub fn end_drag(&self, x: f32, y: f32) -> bool {
        let held = self.progress.is_pressed();
        if let Some(seconds) = self.progress.release(x, y) {
            self.feed.seek(ticks_of(seconds));
        }
        held
    }

    /// The press was lost without a release; returns whether one was held.
    pub fn cancel_press(&self) -> bool {
        let held = self.progress.is_pressed();
        if held {
            self.progress.cancel();
        }
        held
    }

    /// Pointer movement over the page; returns whether a hover changed.
    pub fn hover(&self, x: f32, y: f32) -> bool {
        let bar = self.progress.hover(x, y);
        let button = self.transport.hover(x, y);
        bar || button
    }

    /// The pointer left the notch; returns whether a hover was cleared.
    pub fn leave(&self) -> bool {
        let bar = self.progress.leave();
        let button = self.transport.leave();
        bar || button
    }
}

/// Whether the worker has polled and the art and lyrics lookups it started have finished.
fn settled(st: &MediaState) -> bool {
    st.polled && !st.artwork_pending && !st.lyrics.searching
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
    let scale = (0.8 + 0.2 * reveal) * (diameter / 24.0) * s;
    let angle = 35.0 - 12.0 * (1.0 - reveal);
    let matrix = super::canvas::shim::Matrix3x2::translation(-10.0, -10.0)
        * super::canvas::shim::Matrix3x2::scale(scale, scale)
        * super::canvas::shim::Matrix3x2::rotation(angle)
        * super::canvas::shim::Matrix3x2::translation(right - offset, bottom - offset);
    let paint = PathPaint {
        fill: Some(Color(255, 255, 255, (reveal * 255.0) as u8)),
        stroke: None,
    };
    cx.path(PIN_PATH, matrix, &paint)
}

/// The title row: the lyric line sung now, the searching notice, or the track title; the flag is set
/// for the dimmed notice.
pub(crate) fn title_row(st: &MediaState, frame: Option<&UiProgressFrame>) -> (String, bool) {
    let lyrics = &st.lyrics;
    if let Some(parsed) = lyrics.lines.as_deref() {
        let position = frame.map_or(0, |f| f.position_ticks);
        if let Some(line) = line_at(parsed, position) {
            return (line.to_owned(), false);
        }
    } else if lyrics.searching {
        return (i18n::tr("lyrics.searching"), true);
    }
    (st.display.title.clone(), false)
}

#[cfg(windows)]
/// Moves both rows to the text on screen: at once on a track change, otherwise with the throttled morph.
fn update_rows(cx: &DrawCx<'_>, rows: &mut Rows, (title, artist): (&str, &str), new_track: bool) {
    let (visible, now) = (f64::from(TEXT_WIDTH), now_ms());
    rows.title.tick(visible, now);
    rows.artist.tick(visible, now);
    for (row, text, size) in [
        (&mut rows.title, title, TITLE_SIZE),
        (&mut rows.artist, artist, ARTIST_SIZE),
    ] {
        if row.text() == text {
            continue;
        }
        let width = row_width(cx, text, size);
        if new_track {
            row.transition(text, width, visible, now);
        } else {
            row.update(text, width, visible, now);
        }
    }
}

#[cfg(windows)]
/// Width in DIPs of `text` at `size` DIPs.
fn row_width(cx: &DrawCx<'_>, text_line: &str, size: f32) -> f64 {
    let block = text(text_line, size, Color::WHITE, cx);
    f64::from(cx.text_width(&block).unwrap_or(0.0) / cx.scale)
}

#[cfg(windows)]
/// Draws the layers of `row` (a morph's two texts) clipped to the row's rectangle.
fn draw_row(cx: &DrawCx<'_>, space: &NotchSpace, row: &Row, style: RowStyle) -> Result<()> {
    let now = now_ms();
    let (left, top, width, height) = space.rect(
        (TEXT_LEFT, style.y - ROW_HEIGHT / 2.0),
        (TEXT_WIDTH, ROW_HEIGHT),
    );
    let clip = D2D_RECT_F {
        left,
        top,
        right: left + width,
        bottom: top + height,
    };
    cx.clipped(clip, || {
        for layer in row.layers(now) {
            if layer.opacity <= 0.0 || layer.text.is_empty() {
                continue;
            }
            let faded = cx.faded(layer.opacity as f32);
            let block = text(layer.text, style.size, style.color, &faded);
            let at = (space.x(TEXT_LEFT + layer.offset as f32), space.y(style.y));
            faded.text_anchored(&block, at, Anchor::Left)?;
        }
        Ok(())
    })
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
