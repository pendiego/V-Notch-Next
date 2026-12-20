//! The Media page on Slint (`ui/notch/pages/media.slint`): album art with its backdrop and halo, the title (or the lyric
//! line sung now) and artist rows, the progress bar with seek, the transport buttons, the volume row and the widget slot
//! (calendar strip or a clock face). The behaviour is the former page's (`widgets/media_page.rs` and its parts): the
//! models, curves and timings are the ones those files use, and `sync` pushes their values to [`MediaBridge`] on every
//! tick the shell gives the page.
//!
//! Not on the Slint page yet: the blur and drop shadow the controls had, and the folded pill's use of the media worker
//! (the pill agent owns that). The system monitor, AI usage and weather slots are in [`slots`].

mod art;
mod canvas;
#[cfg(windows)]
mod canvas_video;
mod face;
mod karaoke;
mod lyrics;
mod measure;
mod sample;
mod slots;

pub(crate) use self::slots::set_weather;

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::media_feed::TransportAction;
use slint::{ComponentHandle, Image, Model, ModelRc, Timer, TimerMode, VecModel, Weak as SlintWeak};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::settings::model::NotchSettings;

use self::face::{Analog, MonthRoll, Slot};
use self::measure::Measure;
use super::{NotchPage, PageCx};
use crate::draw::{Color, LocalTime};
use crate::easing::{Ease, Motion, now_ms};
use vnotch_core::media::progress::UiProgressFrame;

use crate::media_feed::{EngineSnapshot, MediaConfig, MediaFeed, MediaState};
use crate::media_progress_model::Frame;
use crate::media_text_model::Row;
use crate::media_tint::{self, PRIMARY_MASK, SECONDARY_MASK};
use crate::notch_ui::bridge::{FrameRequest, Wake};
use crate::settings_ui::live;
use crate::slint_ui::generated::{
    KaraokeRow, MediaArrow, MediaBox, MediaBridge, MediaDay, MediaGlyph, MediaLayer, NotchBridge,
    NotchWindow,
};
use crate::ticks::now_ticks;
use crate::widgets::calendar_strip::{self, CalendarStrip, DAYS, TODAY_INDEX, shifted};
use crate::widgets::media_page::{engine_frame, media_of, ticks_of};
use crate::widgets::media_progress::ProgressView;
use crate::widgets::media_transport::{Button, Transport};
use crate::widgets::media_volume::{MediaVolume, bar_value};
use crate::widgets::volume_hud::VolumeHud;
use crate::{i18n, icon_data};

/// Width of the clip a text row scrolls and slides in (the board's middle column).
const TEXT_WIDTH: f64 = 195.0;
const TITLE_SIZE: f32 = 14.0;
const ARTIST_SIZE: f32 = 12.0;
/// `LyricsBlurBackground`'s resting opacity (`FadeInLyricsBlurBackgroundIfActive` ends at 0.55).
const LYRICS_BLUR_OPACITY: f32 = 0.55;
const PIN_PATH: &str = "m235.32 81.37l-60.69-60.68a16 16 0 0 0-22.63 0l-53.63 53.8c-10.66-3.34-35-7.37-60.4 13.14a16 16 0 0 0-1.29 23.78L85 159.71l-42.66 42.63a8 8 0 0 0 11.32 11.32L96.29 171l48.29 48.29A16 16 0 0 0 155.9 224h1.13a15.93 15.93 0 0 0 11.64-6.33c19.64-26.1 17.75-47.32 13.19-60L235.33 104a16 16 0 0 0-.01-22.63M224 92.69l-57.27 57.46a8 8 0 0 0-1.49 9.22c9.46 18.93-1.8 38.59-9.34 48.62L48 100.08c12.08-9.74 23.64-12.31 32.48-12.31A40.1 40.1 0 0 1 96.81 91a8 8 0 0 0 9.25-1.51L163.32 32L224 92.68Z";
const PIN_IN_MS: f64 = 240.0;
const PIN_OUT_MS: f64 = 160.0;
/// The badge's size and centre in the 92 DIP cover's own coordinates (board `Badge/Pin`).
const PIN_DIAMETER: f32 = 14.0;
const PIN_CENTER: (f32, f32) = (79.0, 13.0);
/// The progress and volume models keep the legacy columns (bar x 122, 179 wide, centre y 85.5; volume bar x 359,
/// 100 wide); the page draws them in the board's (bar x 128, 195 wide, centre y 72; volume x 148, 175 wide).
const LEGACY_BAR: (f32, f32, f32) = (122.0, 179.0, 85.5);
const BOARD_BAR: (f32, f32, f32) = (128.0, 195.0, 77.0);
const LEGACY_VOLUME: (f32, f32) = (359.0, 100.0);
const BOARD_VOLUME: (f32, f32) = (148.0, 175.0);
/// The time labels' centre y on the board (the model's 100.5).
const BOARD_TIMES_Y: f32 = 91.0;
/// DIPs the Media page is taller than the shared default, so the six rows beside the cover can breathe.
const EXTRA_HEIGHT: f64 = 12.0;

/// Board x on the progress bar → the model's x.
fn bar_to_legacy(x: f32) -> f32 {
    LEGACY_BAR.0 + (x - BOARD_BAR.0) * LEGACY_BAR.1 / BOARD_BAR.1
}

/// The model's x on the progress bar → board x.
fn bar_to_board(x: f32) -> f32 {
    BOARD_BAR.0 + (x - LEGACY_BAR.0) * BOARD_BAR.1 / LEGACY_BAR.1
}

/// How far the board's bar sits below the model's.
const BAR_DY: f32 = BOARD_BAR.2 - LEGACY_BAR.2;

/// Board x on the volume slider → the model's x.
fn volume_to_legacy(x: f32) -> f32 {
    LEGACY_VOLUME.0 + (x - BOARD_VOLUME.0) * LEGACY_VOLUME.1 / BOARD_VOLUME.1
}

/// A page that was not synced for this long was hidden (another tab, or the notch collapsed).
const HIDDEN_AFTER: Duration = Duration::from_millis(800);
/// How often an idle page looks at the media worker again.
const IDLE_POLL: Duration = Duration::from_millis(200);
/// The tick of what moves steadily but slowly: the analog clock's sweeping second hand and the playing track's bar.
/// Each step is far below a pixel, so ticking at the display rate drew the same picture several times over.
const SWEEP: Duration = Duration::from_millis(33);
/// One wheel notch is 60 logical pixels in Slint and 120 in the window message the models take.
const WHEEL_RAW_PER_PIXEL: f32 = 2.0;
/// A horizontal swipe of this many DIPs cycles the widget; a press inside the tap distance is a tap (C#
/// `WidgetDragSwitchThreshold`, `WidgetTapThreshold`).
const WIDGET_SWIPE_DIP: f32 = 22.0;
const WIDGET_TAP_DIP: f32 = 6.0;

/// The Media page.
pub(crate) struct Media {
    state: Rc<RefCell<State>>,
}

impl Default for Media {
    fn default() -> Self {
        Self {
            state: State::new(),
        }
    }
}

/// What a callback asks the window to do once the page's own state is released.
enum Forward {
    /// A click on the notch body at page point `(x, y)`: the shell collapses the notch, as for any press no control took.
    Click(f32, f32),
    /// A click on the Timer tab.
    TimerTab,
}

/// The widget slot press in flight.
struct WidgetPress {
    start: (f32, f32),
    moved: bool,
    switched: bool,
}

/// The two text rows, made on the first frame so they start without a morph.
struct Rows {
    title: Row,
    artist: Row,
}

/// Everything the cover, backdrop and halo showed at the last push, so unchanged bitmaps are not rebuilt.
#[derive(Default, PartialEq)]
struct ArtKey {
    generation: Option<u64>,
}

#[derive(Default, PartialEq)]
struct BackdropKey {
    generation: Option<u64>,
    shown: bool,
    lyrics: bool,
    page: (u32, u32),
}

/// The page's model: the media worker and the state of every part.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of the page's parts, each with its own meaning"
)]
struct State {
    ui: Option<SlintWeak<NotchWindow>>,
    me: Weak<RefCell<Self>>,
    feed: MediaFeed,
    background: crate::widgets::media_background::MediaBackground,
    progress: ProgressView,
    transport: Transport,
    speaker: MediaVolume,
    /// The notch's one volume HUD, shared with the folded pill's wheel.
    volume: Rc<VolumeHud>,
    calendar: CalendarStrip,
    measure: Measure,
    rows: Option<Rows>,
    rows_scale: f32,
    lyrics: lyrics::Lyrics,
    /// The karaoke rows of the two lyric layers, updated in place.
    lyric_rows: [Rc<VecModel<KaraokeRow>>; 2],
    /// The Spotify Canvas video behind the lyrics column.
    canvas: canvas::Canvas,
    /// A Canvas bitmap is on the bridge.
    canvas_set: bool,
    seen_snapshot: Option<Arc<EngineSnapshot>>,
    track_generation: u64,
    volume_track: u64,
    pin: Motion,
    pinned_seen: bool,
    pin_shown: f32,
    hovered: Option<Button>,
    /// The seek press found no seekable track: its release is a click on the notch body.
    bar_forward: bool,
    widget: Option<WidgetPress>,
    forward: Option<Forward>,
    /// The page was hidden since the last frame: the bar catches up and the rows restart their scroll.
    refresh: bool,
    /// The page has been synced since it was last hidden.
    live: bool,
    show_art_bg: bool,
    cfg: Option<Arc<vnotch_core::settings::model::NotchSettings>>,
    slot: Slot,
    /// The system monitor, AI usage and weather slot widgets.
    slots: slots::Slots,
    clock_face: Slot,
    slot_dirty: bool,
    analog: Analog,
    days: Rc<VecModel<MediaDay>>,
    days_key: Option<(i32, i32, i32)>,
    month: MonthRoll,
    month_key: Option<(i32, i32, i32)>,
    month_text: String,
    clock_key: Option<(i32, i32)>,
    art_key: ArtKey,
    backdrop_key: BackdropKey,
    hide_timer: Timer,
    frames: Option<FrameRequest>,
    /// The fixed track of the snapshot tool (`VNOTCH_MEDIA_SAMPLE=1`), shown instead of the live session.
    sample: Option<MediaState>,
    /// The widget the snapshot tool forces (`VNOTCH_MEDIA_SLOT`), in place of the setting.
    slot_override: Option<String>,
}

impl State {
    #[allow(
        clippy::too_many_lines,
        reason = "one initializer of every part of the page"
    )]
    fn new() -> Rc<RefCell<Self>> {
        let cfg = live::current();
        let sample = sample::enabled().then(sample::state);
        let state = Rc::new(RefCell::new(Self {
            ui: None,
            me: Weak::new(),
            feed: MediaFeed::start(MediaConfig::gated(&cfg, &live::baseline())),
            background: crate::widgets::media_background::MediaBackground::default(),
            progress: ProgressView::new(cfg.enable_blur_effects),
            transport: Transport::new(),
            speaker: MediaVolume::default(),
            volume: crate::notch_ui::overlay::volume(),
            calendar: CalendarStrip::new(),
            measure: Measure::new(),
            rows: None,
            rows_scale: 1.0,
            lyrics: lyrics::Lyrics::new(),
            lyric_rows: [Rc::new(VecModel::default()), Rc::new(VecModel::default())],
            canvas: canvas::Canvas::default(),
            canvas_set: false,
            seen_snapshot: None,
            track_generation: 0,
            volume_track: 0,
            pin: Motion::at(if sample.is_some() { 1.0 } else { 0.0 }),
            pinned_seen: sample.is_some(),
            pin_shown: -1.0,
            hovered: None,
            bar_forward: false,
            widget: None,
            forward: None,
            refresh: false,
            live: false,
            show_art_bg: true,
            cfg: None,
            slot: Slot::Calendar,
            slots: slots::Slots::default(),
            clock_face: Slot::Clock,
            slot_dirty: true,
            analog: Analog::new(),
            days: Rc::new(VecModel::default()),
            days_key: None,
            month: MonthRoll::default(),
            month_key: None,
            month_text: String::new(),
            clock_key: None,
            art_key: ArtKey::default(),
            backdrop_key: BackdropKey::default(),
            hide_timer: Timer::default(),
            frames: None,
            sample,
            slot_override: sample::slot_override(),
        }));
        state.borrow_mut().me = Rc::downgrade(&state);
        state
    }

    // --- settings and worker --------------------------------------------------------------------------------

    fn apply_feed_settings(&self, cfg: &NotchSettings) {
        self.feed
            .configure(MediaConfig::gated(cfg, &live::baseline()));
    }

    /// Applies the settings that changed since the last tick.
    fn apply_settings(&mut self) {
        let cfg = live::current();
        if self.cfg.as_ref().is_some_and(|c| Arc::ptr_eq(c, &cfg)) {
            return;
        }
        self.progress.set_blur_effects(cfg.enable_blur_effects);
        self.show_art_bg = cfg.show_media_art_background;
        self.apply_feed_settings(&cfg);
        self.slot = Slot::of(
            self.slot_override
                .as_deref()
                .unwrap_or(&cfg.expanded_widget),
        );
        self.clock_face = Slot::clock_face(&cfg.clock_page_style);
        self.slot_dirty = true;
        self.clock_key = None;
        self.month_key = None;
        self.cfg = Some(cfg);
    }

    /// The source app id of the session shown: the key the volume row finds its audio session by.
    fn source(&self) -> String {
        self.feed.with_state(|st| {
            st.snapshot
                .as_ref()
                .map_or_else(String::new, |s| s.source_app_id.clone())
        })
    }

    /// The page left the screen (another tab, or the notch collapsed): animations stop, the strip glides home and the
    /// bar catches up with the track the next time the page shows.
    fn hide(&mut self) {
        if !self.live {
            return;
        }
        self.live = false;
        self.progress.hidden();
        self.transport.leave();
        self.hovered = None;
        self.speaker.hover_icon(false, now_ms());
        self.calendar.reset(now_ms());
        self.widget = None;
        self.slots.hide();
        if let Some(rows) = self.rows.as_mut() {
            rows.title.stop();
            rows.artist.stop();
        }
        self.refresh = true;
        self.feed.set_lyrics_visible(false);
        self.canvas.hide();
    }

    /// The page shows (first tick after it was hidden): lyrics may be fetched and the volume row reads the session.
    fn show(&mut self) {
        if self.live {
            return;
        }
        self.live = true;
        self.feed.set_lyrics_visible(true);
        self.volume.page_sync(&self.source());
    }

    /// Re-arms the timer that notices the page stopped being ticked.
    fn arm_hide_timer(&self) {
        if self.hide_timer.running() {
            self.hide_timer.restart();
            return;
        }
        let me = self.me.clone();
        self.hide_timer
            .start(TimerMode::SingleShot, HIDDEN_AFTER, move || {
                if let Some(me) = me.upgrade()
                    && let Ok(mut st) = me.try_borrow_mut()
                {
                    st.hide();
                }
            });
    }

    // --- the tick ---------------------------------------------------------------------------------------------

    /// Pushes the whole page and returns when it wants its next tick.
    #[allow(clippy::too_many_lines, reason = "one tick pushes every part in order")]
    fn sync(&mut self, ui: &NotchWindow) -> Wake {
        let now = now_ms();
        self.apply_settings();
        self.show();
        self.arm_hide_timer();
        let bridge = ui.global::<MediaBridge<'_>>();
        let state = self
            .sample
            .clone()
            .unwrap_or_else(|| self.feed.with_state(Clone::clone));
        let frame = if self.sample.is_some() {
            Some(sample::frame())
        } else {
            self.feed.progress(now_ticks())
        };
        let engine = frame.as_ref().map(engine_frame);
        self.sync_bar(&state, engine, now);
        self.sync_pin(state.snapshot.as_ref().is_some_and(|s| s.is_pinned), now);
        self.background.sync(state.artwork.as_deref());
        self.transport.present(state.is_playing());
        let (page_w, page_h) = page_size(ui);
        self.push_art(&bridge, &state, (page_w, page_h));
        let rows_busy = self.push_rows(&bridge, &state, now);
        let lyrics_busy = self.push_lyrics(ui, &bridge, &state, frame.as_ref(), now);
        let bar_busy = self.push_bar(&bridge, now);
        let transport_busy = self.push_transport(&bridge, now);
        let volume_busy = self.push_volume(&bridge, now);
        let slot_wake = self.push_slot(&bridge, now);
        let pin_busy = self.push_pin(&bridge, now);
        let (canvas_fading, canvas_running) = self.push_canvas(ui, &bridge, &state, now);
        let busy = rows_busy
            || lyrics_busy
            || bar_busy
            || transport_busy
            || volume_busy
            || pin_busy
            || canvas_fading;
        let slot_wake = if canvas_running {
            slot_wake.min(Wake::After(canvas::TICK))
        } else {
            slot_wake
        };
        if busy {
            Wake::Frame
        } else if state.is_playing() {
            slot_wake.min(Wake::After(SWEEP))
        } else {
            slot_wake.min(Wake::After(IDLE_POLL))
        }
    }

    /// The Spotify Canvas behind the lyrics column, while the lyrics show; returns whether it fades and whether its
    /// video runs (C# `IsSpotifyCanvasSurfaceVisible` gates the presenter the same way).
    fn push_canvas(
        &mut self,
        ui: &NotchWindow,
        bridge: &MediaBridge<'_>,
        st: &MediaState,
        now: f64,
    ) -> (bool, bool) {
        let brightness = self
            .cfg
            .as_ref()
            .map_or(0.7, |c| c.spotify_canvas_brightness);
        let want = st
            .canvas
            .as_ref()
            .filter(|_| self.lyrics.active())
            .map(|path| {
                let (w, h) = page_size(ui);
                let r = canvas::canvas_box(media_tint::footprint(f64::from(w), f64::from(h)).lyrics);
                bridge.set_canvas_box(MediaBox {
                    x: r.x as f32,
                    y: r.y as f32,
                    w: r.width.ceil() as f32,
                    h: r.height.ceil() as f32,
                });
                bridge.set_canvas_radius(ui.global::<NotchBridge<'_>>().get_radius());
                let scale = f64::from(ui.window().scale_factor());
                let px = |v: f64| ((v * scale).ceil() as u32).max(1);
                (Arc::clone(path), (px(r.width), px(r.height)), brightness)
            });
        let view = self
            .canvas
            .sync(want, st.is_playing(), ui.get_snapshot(), now);
        if let Some(image) = view.image {
            bridge.set_canvas(image);
            self.canvas_set = true;
        } else if view.clear && std::mem::take(&mut self.canvas_set) {
            bridge.set_canvas(Image::default());
        }
        bridge.set_canvas_alpha(view.alpha);
        bridge.set_lyric_bg_mix(view.blur);
        (view.busy, view.running)
    }

    /// Feeds the bar the media update (when the snapshot changed) and the engine's frame.
    fn sync_bar(&mut self, st: &MediaState, frame: Option<Frame>, now: f64) {
        let same = match (&self.seen_snapshot, &st.snapshot) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.progress.on_media(&media_of(st), true);
            self.seen_snapshot.clone_from(&st.snapshot);
        }
        if std::mem::take(&mut self.refresh) {
            self.progress.catch_up(frame);
            if let Some(rows) = self.rows.as_mut() {
                rows.title.restart_scroll(TEXT_WIDTH, now);
                rows.artist.restart_scroll(TEXT_WIDTH, now);
            }
            self.volume.page_sync(&self.source());
        }
        self.progress.render(frame);
        if self.volume_track != st.track_generation {
            self.volume_track = st.track_generation;
            self.volume.page_sync(&self.source());
        }
        self.volume.tick(now);
    }

    fn sync_pin(&mut self, pinned: bool, now: f64) {
        if std::mem::replace(&mut self.pinned_seen, pinned) != pinned {
            let ms = if pinned { PIN_IN_MS } else { PIN_OUT_MS };
            self.pin
                .retarget(now, if pinned { 1.0 } else { 0.0 }, (ms, Ease::CubicOut));
        }
    }

    // --- pushes -----------------------------------------------------------------------------------------------

    /// The cover, its halo and the backdrop: rebuilt only when the artwork, the setting or the page size changed.
    fn push_art(&mut self, bridge: &MediaBridge<'_>, st: &MediaState, page: (f32, f32)) {
        let generation = st.artwork.as_deref().map(|a| a.generation);
        let key = ArtKey { generation };
        if self.art_key != key {
            bridge.set_has_art(st.artwork.is_some());
            let tint = st.artwork.as_deref().and_then(art::dominant_tint);
            bridge.set_has_tint(tint.is_some());
            if let Some([r, g, b]) = tint {
                bridge.set_art_tint(slint::Color::from_rgb_u8(r, g, b));
            }
            if let Some(art) = st.artwork.as_deref() {
                bridge.set_art(art::image_of(art));
                if let Some(glow) = self.background.glow() {
                    bridge.set_glow(art::image_of(glow));
                }
            } else {
                bridge.set_art(Image::default());
                bridge.set_glow(Image::default());
            }
            self.art_key = key;
        }
        let backdrop = BackdropKey {
            generation,
            shown: self.show_art_bg,
            lyrics: self.lyrics.active(),
            page: (page.0 as u32, page.1 as u32),
        };
        if self.backdrop_key == backdrop {
            return;
        }
        self.push_backdrop(bridge, page);
        self.backdrop_key = backdrop;
    }

    #[allow(clippy::too_many_lines, reason = "two layers and the dim set together")]
    fn push_backdrop(&self, bridge: &MediaBridge<'_>, (w, h): (f32, f32)) {
        let layers = self
            .background
            .blurred()
            .filter(|_| self.show_art_bg && self.background.backdrop_opacity() > 0.001);
        let Some(blurred) = layers else {
            bridge.set_backdrop_a(Image::default());
            bridge.set_backdrop_b(Image::default());
            bridge.set_lyric_bg(Image::default());
            bridge.set_dim(0.0);
            return;
        };
        let footprint = media_tint::footprint(f64::from(w), f64::from(h));
        let opacity = self.background.backdrop_opacity();
        let place = |r: media_tint::Rect| MediaBox {
            x: r.x as f32,
            y: r.y as f32,
            w: r.width.ceil() as f32,
            h: r.height.ceil() as f32,
        };
        bridge.set_backdrop_a(art::backdrop_layer(
            blurred,
            footprint.primary,
            (PRIMARY_MASK, opacity),
        ));
        bridge.set_backdrop_a_box(place(footprint.primary));
        bridge.set_backdrop_b(art::backdrop_layer(
            blurred,
            footprint.secondary,
            (SECONDARY_MASK, opacity * 0.85),
        ));
        bridge.set_backdrop_b_box(place(footprint.secondary));
        if self.lyrics.active() {
            bridge.set_lyric_bg(art::backdrop_layer(
                blurred,
                footprint.lyrics,
                (media_tint::LYRICS_MASK, opacity * LYRICS_BLUR_OPACITY),
            ));
            bridge.set_lyric_bg_box(place(footprint.lyrics));
        } else {
            bridge.set_lyric_bg(Image::default());
        }
        let dim = self.background.dim_opacity();
        bridge.set_dim(if dim > 0.001 {
            dim.clamp(0.0, 1.0)
        } else {
            0.0
        });
    }

    /// The title and artist rows; returns whether they still move.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "the tick's state, frame, colours and clock all feed the two rows"
    )]
    fn push_rows(
        &mut self,
        bridge: &MediaBridge<'_>,
        st: &MediaState,
        now: f64,
    ) -> bool {
        let (title, artist) = if st.has_track() {
            (st.display.title.clone(), st.display.artist.clone())
        } else {
            (i18n::tr("media.nothingPlaying"), String::new())
        };
        let artist = artist.as_str();
        let new_track = std::mem::replace(&mut self.track_generation, st.track_generation)
            != st.track_generation;
        let text_scale = crate::theme::look().text_scale;
        if self.rows_scale != text_scale {
            self.rows_scale = text_scale;
            self.rows = None;
        }
        let measure = &self.measure;
        let title_size = TITLE_SIZE * text_scale;
        let artist_size = ARTIST_SIZE * text_scale;
        let rows = self.rows.get_or_insert_with(|| Rows {
            title: Row::new(&title, measure.width(&title, title_size, true)),
            artist: Row::new(artist, measure.width(artist, artist_size, false)),
        });
        rows.title.tick(TEXT_WIDTH, now);
        rows.artist.tick(TEXT_WIDTH, now);
        for (row, text, size, bold) in [
            (&mut rows.title, title.as_str(), title_size, true),
            (&mut rows.artist, artist, artist_size, false),
        ] {
            if row.text() == text {
                continue;
            }
            let width = measure.width(text, size, bold);
            if new_track {
                row.transition(text, width, TEXT_WIDTH, now);
            } else {
                row.update(text, width, TEXT_WIDTH, now);
            }
        }
        let layers = |row: &Row| {
            let [a, b] = row.layers(now);
            let layer = |l: crate::media_text_model::LayerView<'_>| MediaLayer {
                text: l.text.into(),
                opacity: l.opacity as f32,
                offset: l.offset as f32,
            };
            (layer(a), layer(b))
        };
        let (title_a, title_b) = layers(&rows.title);
        let (artist_a, artist_b) = layers(&rows.artist);
        bridge.set_title_a(title_a);
        bridge.set_title_b(title_b);
        bridge.set_artist_a(artist_a);
        bridge.set_artist_b(artist_b);
        bridge.set_title_color(color(crate::theme::ink()));
        bridge.set_artist_color(color(crate::theme::ink_dim()));
        rows.title.animating(now) || rows.artist.animating(now)
    }

    /// The lyrics column; returns whether it still moves.
    fn push_lyrics(
        &mut self,
        ui: &NotchWindow,
        bridge: &MediaBridge<'_>,
        st: &MediaState,
        frame: Option<&UiProgressFrame>,
        now: f64,
    ) -> bool {
        let position = frame.map_or(0, |f| f.position_ticks);
        let busy = self.lyrics.update(
            &st.lyrics,
            position,
            (&st.display.title, &st.display.artist),
            ui.get_snapshot() || crate::easing::reduce_motion(),
            st.is_playing(),
            &self.measure,
            now,
        );
        let view = self.lyrics.view(now, position);
        bridge.set_lyric_on(view.on);
        bridge.set_lyric_alpha(view.alpha);
        bridge.set_lyric_dy(view.dy);
        bridge.set_lyric_scale(view.scale);
        bridge.set_slot_alpha(view.slot_alpha);
        let layer = |(text, opacity, offset): &(String, f32, f32)| MediaLayer {
            text: text.as_str().into(),
            opacity: *opacity,
            offset: *offset,
        };
        bridge.set_lyric_a(layer(&view.layers[0]));
        bridge.set_lyric_b(layer(&view.layers[1]));
        bridge.set_lyric_search(layer(&view.layers[2]));
        bridge.set_lyric_title(layer(&view.layers[3]));
        bridge.set_lyric_artist(layer(&view.layers[4]));
        for (model, rows) in self.lyric_rows.iter().zip(&view.rows) {
            sync_karaoke_rows(model, rows);
        }
        busy
    }

    /// The bar, its labels and the controls' dimming; returns whether they still move.
    fn push_bar(&self, bridge: &MediaBridge<'_>, now: f64) -> bool {
        let bar = self.progress.view(now);
        let (left, top, width, height) = bar.track;
        let k = BOARD_BAR.1 / LEGACY_BAR.1;
        bridge.set_track(MediaBox {
            x: bar_to_board(left),
            y: top + BAR_DY,
            w: width * k,
            h: height,
        });
        let (bx, by, bw, bh) = self.progress.pointer_box(now);
        bridge.set_bar_hit(MediaBox {
            x: bar_to_board(bx),
            y: by + BAR_DY,
            w: bw * k,
            h: bh,
        });
        bridge.set_fill_w(width * k * bar.ratio.min(1.0));
        bridge.set_live(bar.live.unwrap_or(-1.0));
        self.progress.texts(|elapsed, remaining| {
            bridge.set_time_left(elapsed.into());
            bridge.set_time_right(remaining.into());
        });
        bridge.set_time_size(11.0 * bar.times.0 * crate::theme::look().text_scale);
        bridge.set_time_y(BOARD_TIMES_Y + bar.times.1);
        bridge.set_controls_opacity(self.progress.controls_look().opacity);
        bar.animating
    }

    fn push_transport(&self, bridge: &MediaBridge<'_>, now: f64) -> bool {
        let view = self.transport.view(now);
        let arrow = |a: crate::widgets::media_transport::ArrowView| MediaArrow {
            x: a.clip.0,
            y: a.clip.1,
            size: a.clip.2,
            dx0: a.copies[0].0,
            a0: a.copies[0].1,
            dx1: a.copies[1].0,
            a1: a.copies[1].1,
        };
        let glyph = |g: Option<crate::widgets::media_transport::GlyphView>| {
            g.map_or_else(MediaGlyph::default, |g| MediaGlyph {
                area: MediaBox {
                    x: g.rect.0,
                    y: g.rect.1,
                    w: g.rect.2,
                    h: g.rect.3,
                },
                opacity: g.opacity,
            })
        };
        bridge.set_prev(arrow(view.arrows[0]));
        bridge.set_next(arrow(view.arrows[1]));
        bridge.set_disc(MediaBox {
            x: view.disc.0,
            y: view.disc.1,
            w: view.disc.2,
            h: view.disc.2,
        });
        bridge.set_pause(glyph(view.pause));
        bridge.set_play(glyph(view.play));
        view.animating
    }

    fn push_volume(&self, bridge: &MediaBridge<'_>, now: f64) -> bool {
        let (level, muted) = self.volume.page_level();
        bridge.set_volume_level(level);
        bridge.set_volume_muted(muted);
        bridge.set_volume_scale(self.speaker.icon_scale(now));
        self.speaker.animating(now)
    }

    /// Pushes the slot's kind, card and month flags and box after the slot changed.
    fn set_slot_props(&mut self, bridge: &MediaBridge<'_>) {
        let kind = self.slot.kind(self.clock_face);
        bridge.set_slot(kind.into());
        bridge.set_card_on(self.slot.card());
        bridge.set_month_on(self.slot.month());
        let (x, y, w, h) = self.slot.area().unwrap_or_default();
        bridge.set_slot_box(MediaBox { x, y, w, h });
        if self.slot == Slot::Calendar {
            self.days_key = None;
        }
    }

    /// The widget slot: card, month, calendar strip or clock face; returns when it wants its next tick.
    fn push_slot(&mut self, bridge: &MediaBridge<'_>, now: f64) -> Wake {
        if std::mem::take(&mut self.slot_dirty) {
            self.set_slot_props(bridge);
        }
        let time = LocalTime::now();
        let kind = self.slot.kind(self.clock_face);
        let mut busy = false;
        if self.slot.month() {
            busy |= self.push_month(bridge, &time, now);
        }
        let ui = self.ui.as_ref().and_then(SlintWeak::upgrade);
        let mut sweep = false;
        if let Some(widget) = ui.and_then(|ui| self.slots.push(&ui, self.slot, now)) {
            busy |= widget;
        } else {
            match kind {
                "calendar" => busy |= self.push_calendar(bridge, &time, now),
                "analog" => {
                    self.push_analog(bridge, &time);
                    // The second hand sweeps with the milliseconds.
                    sweep = true;
                }
                "digital" | "word" => self.push_text_clock(bridge, &time, kind),
                _ => {}
            }
        }
        if busy {
            Wake::Frame
        } else if sweep {
            Wake::After(SWEEP)
        } else {
            Wake::Idle
        }
    }

    fn push_month(&mut self, bridge: &MediaBridge<'_>, time: &LocalTime, now: f64) -> bool {
        let highlighted =
            calendar_strip::shifted(time, self.calendar.view(now).center - TODAY_INDEX);
        let key = (highlighted.year, highlighted.month, highlighted.day);
        if self.month_key != Some(key) {
            self.month_text = highlighted.month_abbreviation(&i18n::culture());
            self.month_key = Some(key);
        }
        let (from, to, mix, running) = self.month.step(&self.month_text, now);
        bridge.set_month_from(from.into());
        bridge.set_month_to(to.into());
        bridge.set_month_mix(mix);
        running
    }

    fn push_calendar(&mut self, bridge: &MediaBridge<'_>, time: &LocalTime, now: f64) -> bool {
        let key = (time.year, time.month, time.day);
        if self.days_key != Some(key) {
            let culture = i18n::culture();
            let days: Vec<MediaDay> = (0..DAYS)
                .map(|i| {
                    let day = shifted(time, i - TODAY_INDEX);
                    MediaDay {
                        name: crate::draw::weekday_abbreviation(
                            &culture,
                            crate::calendar::weekday(day.year, day.month, day.day),
                        )
                        .into(),
                        number: day.day.to_string().into(),
                    }
                })
                .collect();
            self.days.set_vec(days);
            bridge.set_cal_days(ModelRc::from(Rc::clone(&self.days)));
            self.days_key = Some(key);
        }
        let view = self.calendar.view(now);
        bridge.set_cal_strip(view.strip);
        bridge.set_cal_disc(view.disc);
        bridge.set_cal_squash_x(view.squash.0);
        bridge.set_cal_squash_y(view.squash.1);
        bridge.set_cal_center(view.center);
        view.animating
    }

    fn push_analog(&self, bridge: &MediaBridge<'_>, time: &LocalTime) {
        let a = &self.analog;
        bridge.set_ticks_major(a.ticks_major.as_str().into());
        bridge.set_ticks_minor(a.ticks_minor.as_str().into());
        bridge.set_markers(a.markers.as_str().into());
        bridge.set_marker_w(a.marker_width);
        bridge.set_hub_r(a.hub);
        let [(hour, hour_w), (minute, minute_w), (second, second_w)] = a.hands(time);
        bridge.set_hand_hour(hour.into());
        bridge.set_hand_hour_w(hour_w);
        bridge.set_hand_minute(minute.into());
        bridge.set_hand_minute_w(minute_w);
        bridge.set_hand_second(second.into());
        bridge.set_hand_second_w(second_w);
        bridge.set_date_text(time.day.to_string().into());
        bridge.set_date_size(a.date_size());
        let (x, y) = a.date_at();
        bridge.set_date_x(x);
        bridge.set_date_y(y);
    }

    fn push_text_clock(&mut self, bridge: &MediaBridge<'_>, time: &LocalTime, kind: &str) {
        let key = (time.hour, time.minute);
        if self.clock_key == Some(key) {
            return;
        }
        self.clock_key = Some(key);
        let text = if kind == "digital" {
            let culture = i18n::culture();
            let weekday = crate::calendar::weekday(time.year, time.month, time.day);
            bridge.set_date_line(
                format!(
                    "{} {} {}",
                    crate::draw::weekday_abbreviation(&culture, weekday),
                    time.day,
                    time.month_abbreviation(&culture)
                )
                .into(),
            );
            face::digital_text(time)
        } else {
            face::word_text(time)
        };
        bridge.set_clock_text(text.into());
    }

    /// The pin badge on the cover; returns whether it still moves.
    fn push_pin(&mut self, bridge: &MediaBridge<'_>, now: f64) -> bool {
        let reveal = self.pin.value(now).clamp(0.0, 1.0) as f32;
        if (reveal - self.pin_shown).abs() > 1e-4 {
            self.pin_shown = reveal;
            bridge.set_pin_alpha(reveal);
            bridge.set_pin_path(pin_path(reveal).into());
        }
        !self.pin.done(now)
    }

    // --- input --------------------------------------------------------------------------------------------------

    fn art_pressed(&self) {
        if self.feed.with_state(MediaState::is_any_media_playing) {
            self.feed.activate_browser();
        }
    }

    fn art_right_pressed(&self) {
        if self.feed.with_state(MediaState::has_track) {
            self.feed.toggle_pin();
        }
    }

    fn transport_pressed(&self, index: i32) {
        let Some(button) = button_at(index) else {
            return;
        };
        self.transport.press(button);
        let frame = self.feed.progress(now_ticks()).as_ref().map(engine_frame);
        match button.action() {
            TransportAction::Previous => self.progress.prepare_previous(frame),
            TransportAction::Next => self.progress.prepare_next(),
            _ => {}
        }
        self.feed.send(button.action());
    }

    fn transport_hover(&mut self, index: i32, on: bool) {
        let Some(button) = button_at(index) else {
            return;
        };
        let next = if on {
            Some(button)
        } else if self.hovered == Some(button) {
            None
        } else {
            return;
        };
        self.hovered = next;
        self.transport.set_hovered(next);
    }

    fn bar_pressed(&mut self, x: f32, y: f32) {
        let seekable = self.feed.with_state(MediaState::can_seek);
        self.bar_forward = !self.progress.press(bar_to_legacy(x), y - BAR_DY, seekable);
    }

    fn bar_moved(&self, x: f32) {
        if self.progress.is_pressed() {
            self.progress.drag(bar_to_legacy(x));
        }
    }

    fn bar_released(&mut self, x: f32, y: f32) {
        if std::mem::take(&mut self.bar_forward) {
            self.forward = Some(Forward::Click(x, y));
            return;
        }
        if !self.progress.is_pressed() {
            return;
        }
        if let Some(seconds) = self.progress.release(bar_to_legacy(x), y - BAR_DY) {
            self.feed.seek(ticks_of(seconds));
        }
    }

    fn bar_cancelled(&mut self) {
        self.bar_forward = false;
        if self.progress.is_pressed() {
            self.progress.cancel();
        }
    }

    fn volume_set(&self, x: f32) {
        self.volume
            .page_drag(&self.source(), bar_value(volume_to_legacy(x)));
    }

    fn volume_wheel(&self, delta_y: f32) {
        let _ = self.volume.page_wheel(&self.source(), wheel_raw(delta_y));
    }

    fn widget_pressed(&mut self, x: f32, y: f32) {
        self.widget = Some(WidgetPress {
            start: (x, y),
            moved: false,
            switched: false,
        });
    }

    fn widget_moved(&mut self, x: f32, y: f32) {
        let Some(press) = self.widget.as_mut() else {
            return;
        };
        let (dx, dy) = (x - press.start.0, y - press.start.1);
        press.moved |= dx.abs() >= WIDGET_TAP_DIP || dy.abs() >= WIDGET_TAP_DIP;
        if !press.switched && dx.abs() >= WIDGET_SWIPE_DIP {
            press.switched = true;
            crate::widgets::notch_chrome::cycle_expanded_widget(dx < 0.0);
        }
    }

    /// A press that never left the tap distance is a tap: the clock opens the Timer page, any other widget lets the
    /// press fall through to the notch body, which collapses it.
    fn widget_released(&mut self, x: f32, y: f32) {
        let Some(press) = self.widget.take() else {
            return;
        };
        if press.moved {
            return;
        }
        self.forward = Some(match self.slot {
            Slot::Clock => Forward::TimerTab,
            _ => Forward::Click(x, y),
        });
    }

    fn widget_wheel(&self, delta_y: f32) {
        if self.slot == Slot::Calendar {
            self.calendar.wheel(wheel_raw(delta_y), now_ms());
        }
    }

    /// Hands a press nothing on the page took to the notch, as the former shell's fall-through did.
    fn forward_to_shell(&self, forward: &Forward) {
        let Some(ui) = self.ui.as_ref().and_then(SlintWeak::upgrade) else {
            return;
        };
        let bridge = ui.global::<NotchBridge<'_>>();
        let origin = (bridge.get_notch_x(), bridge.get_notch_y());
        let point = match *forward {
            Forward::Click(x, y) => Some((origin.0 + x, origin.1 + y)),
            Forward::TimerTab => {
                timer_tab_center(&bridge).map(|(x, y)| (origin.0 + x, origin.1 + y))
            }
        };
        let Some((x, y)) = point else {
            return;
        };
        for kind in ["down", "up"] {
            bridge.invoke_pointer(kind.into(), "left".into(), x, y);
        }
    }
}

/// The page width: C# `SyncExpandedMediaWidth` (480, or 328 with no widget while no lyrics show).
fn expanded_width(slot: Slot, lyrics_active: bool) -> f64 {
    vnotch_core::platform::compute_expanded_width(vnotch_core::platform::ExpandedWidthFlags {
        is_no_widget_mode: slot == Slot::Hidden,
        is_lyrics_active: lyrics_active,
        is_music_expanded: false,
    })
}

/// The page box `(width, height)` the shell gave the page, in DIPs.
fn page_size(ui: &NotchWindow) -> (f32, f32) {
    let bridge = ui.global::<NotchBridge<'_>>();
    (bridge.get_page_w(), bridge.get_page_h())
}

/// The transport button of the Slint index `0..=2`.
fn button_at(index: i32) -> Option<Button> {
    match index {
        0 => Some(Button::Previous),
        1 => Some(Button::PlayPause),
        2 => Some(Button::Next),
        _ => None,
    }
}

/// A Slint scroll delta in logical pixels as the wheel units the models take (120 per notch).
#[allow(
    clippy::cast_possible_truncation,
    reason = "a wheel delta is a few hundred pixels at most"
)]
fn wheel_raw(delta_y: f32) -> i32 {
    (delta_y * WHEEL_RAW_PER_PIXEL).round() as i32
}

/// A native page colour as a Slint colour.
fn color(c: Color) -> slint::Color {
    slint::Color::from_argb_u8(c.3, c.0, c.1, c.2)
}

/// The centre of the Timer tab's cell in the navigation row, in page DIPs: where the shell hit-tests a tab press.
fn timer_tab_center(bridge: &NotchBridge<'_>) -> Option<(f32, f32)> {
    let cfg = live::current();
    let tabs = crate::widgets::notch_chrome::initial_tabs(&cfg);
    let timer = tabs.iter().position(|t| *t == NotchView::Timer)?;
    let active = tabs.iter().position(|t| *t == NotchView::Media);
    let extra = bridge.get_label_extra();
    let layout = crate::nav::Layout::new(bridge.get_nav_slot(), bridge.get_nav_pitch());
    let mut cell = crate::nav::uniform_cells(tabs.len(), layout)[timer];
    if let Some(active) = active {
        if timer > active {
            cell.0 += extra;
        } else if timer == active {
            cell.1 += extra;
        }
    }
    Some((cell.0 + cell.1 / 2.0, 14.3))
}

/// The pin badge as path data in the cover's own DIP coordinates: the 24-unit pin shrunk to the badge, rotated and set
/// in the cover's bottom right corner (`draw_pin_badge` for a 102 DIP cover).
fn pin_path(reveal: f32) -> String {
    use crate::pathdata::{Seg, parse};
    use std::fmt::Write as _;
    let Some(path) = parse(PIN_PATH) else {
        return String::new();
    };
    let scale = (0.8 + 0.2 * reveal) * (PIN_DIAMETER / 256.0);
    let angle = 35.0 - 12.0 * (1.0 - reveal);
    let (sin, cos) = angle.to_radians().sin_cos();
    let (right, bottom) = PIN_CENTER;
    let map = |x: f32, y: f32| {
        let (x, y) = ((x - 128.0) * scale, (y - 128.0) * scale);
        (x * cos - y * sin + right, x * sin + y * cos + bottom)
    };
    let mut out = String::new();
    for seg in path.segs {
        match seg {
            Seg::Move(x, y) => {
                let (x, y) = map(x, y);
                let _ = write!(out, "M{x:.2} {y:.2} ");
            }
            Seg::Line(x, y) => {
                let (x, y) = map(x, y);
                let _ = write!(out, "L{x:.2} {y:.2} ");
            }
            Seg::Cubic(c1, c2, to) => {
                let (a, b) = map(c1[0], c1[1]);
                let (c, d) = map(c2[0], c2[1]);
                let (x, y) = map(to[0], to[1]);
                let _ = write!(out, "C{a:.2} {b:.2} {c:.2} {d:.2} {x:.2} {y:.2} ");
            }
            Seg::Arc(arc) => {
                let (x, y) = map(arc.to[0], arc.to[1]);
                let _ = write!(
                    out,
                    "A{:.2} {:.2} {:.1} {} {} {x:.2} {y:.2} ",
                    arc.rx * scale,
                    arc.ry * scale,
                    arc.rotation + angle,
                    u8::from(arc.large),
                    u8::from(arc.sweep)
                );
            }
            Seg::Close => out.push_str("Z "),
        }
    }
    out.trim_end().to_owned()
}

/// Runs `f` on the page's state, then hands the notch what the callback asked for once the state is released.
/// Brings `model` to `rows`: row by row while the line count holds, so a sweep only touches the rows that moved.
fn sync_karaoke_rows(model: &VecModel<KaraokeRow>, rows: &[(String, karaoke::Head)]) {
    let row = |(text, head): &(String, karaoke::Head)| KaraokeRow {
        text: text.as_str().into(),
        x0: head.x[0],
        xa: head.x[1],
        xb: head.x[2],
        x1: head.x[3],
        a0: head.a[0],
        aa: head.a[1],
        ab: head.a[2],
        a1: head.a[3],
    };
    if model.row_count() != rows.len() {
        model.set_vec(rows.iter().map(row).collect::<Vec<_>>());
        return;
    }
    for (i, r) in rows.iter().enumerate() {
        let new = row(r);
        if model.row_data(i).as_ref() != Some(&new) {
            model.set_row_data(i, new);
        }
    }
}

fn with(state: &Rc<RefCell<State>>, frames: &FrameRequest, f: impl FnOnce(&mut State)) {
    let forward = {
        let Ok(mut st) = state.try_borrow_mut() else {
            return;
        };
        f(&mut st);
        st.forward.take()
    };
    if let Some(forward) = forward
        && let Ok(st) = state.try_borrow()
    {
        st.forward_to_shell(&forward);
    }
    frames.request();
}

impl NotchPage for Media {
    fn id(&self) -> &'static str {
        "media"
    }

    fn view(&self) -> NotchView {
        NotchView::Media
    }

    fn size(&self, island: bool) -> (f64, f64) {
        let (_, h) = crate::widgets::notch_chrome::page_size(self.view(), island);
        // Re-entrant calls (a callback mid-sync) keep the wide page.
        let w = self.state.try_borrow().map_or(vnotch_core::platform::DEFAULT_EXPANDED_WIDTH, |st| {
            expanded_width(st.slot, st.lyrics.active())
        });
        (w, h + EXTRA_HEIGHT)
    }

    #[allow(clippy::too_many_lines, reason = "one hook per bridge callback")]
    fn bind(&mut self, cx: &PageCx<'_>) {
        let bridge = cx.ui.global::<MediaBridge<'_>>();
        bridge.set_text_width(TEXT_WIDTH as f32);
        bridge.set_fallback_icon(super::svg::commands(icon_data::THUMBNAIL_FALLBACK).into());
        bridge.set_prev_icon(super::svg::commands(icon_data::PREV).into());
        bridge.set_next_icon(super::svg::commands(icon_data::NEXT).into());
        bridge.set_pause_icon(super::svg::commands(icon_data::PAUSE).into());
        bridge.set_play_icon(super::svg::commands(icon_data::PLAY).into());
        bridge.set_volume_icon(super::svg::commands(icon_data::AUDIO_OUTPUT).into());
        bridge.set_cal_days(ModelRc::from(Rc::clone(&self.state.borrow().days)));
        {
            let st = self.state.borrow();
            bridge.set_lyric_rows_a(ModelRc::from(Rc::clone(&st.lyric_rows[0])));
            bridge.set_lyric_rows_b(ModelRc::from(Rc::clone(&st.lyric_rows[1])));
        }
        {
            let mut st = self.state.borrow_mut();
            st.ui = Some(cx.ui.as_weak());
            st.frames = Some(cx.frames.clone());
        }
        let state = Rc::clone(&self.state);
        let frames = cx.frames.clone();
        macro_rules! hook {
            ($on:ident, |$s:ident $(, $arg:ident)*| $body:expr) => {{
                let (state, frames) = (Rc::clone(&state), frames.clone());
                bridge.$on(move |$($arg),*| with(&state, &frames, |$s| $body));
            }};
        }
        hook!(on_art_pressed, |s| s.art_pressed());
        hook!(on_art_right_pressed, |s| s.art_right_pressed());
        hook!(on_transport_pressed, |s, i| s.transport_pressed(i));
        hook!(on_transport_hover, |s, i, on| s.transport_hover(i, on));
        hook!(on_bar_hover, |s, on| {
            s.progress.hover_to(on);
        });
        hook!(on_bar_pressed, |s, x, y| s.bar_pressed(x, y));
        hook!(on_bar_moved, |s, x| s.bar_moved(x));
        hook!(on_bar_released, |s, x, y| s.bar_released(x, y));
        hook!(on_bar_cancelled, |s| s.bar_cancelled());
        hook!(on_volume_icon_pressed, |s| s.volume.page_mute(&s.source()));
        hook!(on_volume_icon_hover, |s, on| {
            s.speaker.hover_icon(on, now_ms());
        });
        hook!(on_volume_bar_pressed, |s, x| s.volume_set(x));
        hook!(on_volume_bar_moved, |s, x| s.volume_set(x));
        hook!(on_volume_bar_wheel, |s, dy| s.volume_wheel(dy));
        hook!(on_slot_pressed, |s, x, y| s.widget_pressed(x, y));
        hook!(on_slot_moved, |s, x, y| s.widget_moved(x, y));
        hook!(on_slot_released, |s, x, y| s.widget_released(x, y));
        hook!(on_slot_wheel, |s, dy| s.widget_wheel(dy));
    }

    fn sync(&mut self, cx: &PageCx<'_>, _now: Instant) -> Wake {
        self.state.borrow_mut().sync(cx.ui)
    }

    fn shown(&mut self, cx: &PageCx<'_>, shown: bool) {
        let _ = cx;
        let mut st = self.state.borrow_mut();
        if shown {
            st.show();
        } else {
            st.hide();
        }
    }

    fn apply_settings(&mut self, cfg: &NotchSettings) {
        self.state.borrow().apply_feed_settings(cfg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wheel_notch_is_one_hundred_twenty_units() {
        assert_eq!(wheel_raw(60.0), 120);
        assert_eq!(wheel_raw(-60.0), -120);
        assert_eq!(wheel_raw(0.0), 0);
    }

    #[test]
    fn transport_buttons_follow_the_slint_indices() {
        assert_eq!(button_at(0), Some(Button::Previous));
        assert_eq!(button_at(1), Some(Button::PlayPause));
        assert_eq!(button_at(2), Some(Button::Next));
        assert_eq!(button_at(3), None);
    }

    #[test]
    fn the_pin_badge_lands_in_the_covers_top_right_corner() {
        let path = pin_path(1.0);
        assert!(path.starts_with('M') && path.ends_with('Z'));
        let b = super::super::svg::bounds(&path).expect("valid pin path");
        assert!(b.min[0] >= 60.0 && b.max[0] <= 92.0, "{b:?}");
        assert!(b.min[1] >= 0.0 && b.max[1] <= 30.0, "{b:?}");
    }

    #[test]
    fn the_bar_and_volume_columns_map_between_board_and_model() {
        assert!((bar_to_board(LEGACY_BAR.0) - BOARD_BAR.0).abs() < 1e-4);
        assert!(
            (bar_to_board(LEGACY_BAR.0 + LEGACY_BAR.1) - (BOARD_BAR.0 + BOARD_BAR.1)).abs() < 1e-3
        );
        assert!((bar_to_legacy(bar_to_board(200.0)) - 200.0).abs() < 1e-3);
        assert!((volume_to_legacy(BOARD_VOLUME.0) - LEGACY_VOLUME.0).abs() < 1e-4);
        assert!(
            (volume_to_legacy(BOARD_VOLUME.0 + BOARD_VOLUME.1)
                - (LEGACY_VOLUME.0 + LEGACY_VOLUME.1))
                .abs()
                < 1e-3
        );
    }
}
