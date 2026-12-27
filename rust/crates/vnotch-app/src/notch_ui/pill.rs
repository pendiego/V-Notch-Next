//! The folded pill on Slint: what it shows, how wide it is, its outline look, and its content as `PillItem` rows.
//!
//! [`PillModel`] owns the feeds the old shell kept for the pill (sensors, status chips, Bluetooth, the music
//! visualizer and its media session, the AI usage rings) and runs the painters of `widgets/` against a [`PillCx`]
//! recording. `shell.rs` calls [`PillModel::tick`] and [`PillModel::frame`]; `ui/notch/pill.slint` draws the rows.
//!
//! Cross-slice seams: the countdown's text comes from the Timer page through [`publish_timer`]; the volume HUD, the
//! greeting and banners (`overlay`) hide the pill while they cover it, which the shell decides.

use std::cell::{Cell, RefCell};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::widgets::canvas::shim::{RectF, Result};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use vnotch_core::settings::model::NotchSettings;

use super::bridge::{Wake, rest_wake};
use super::pill_cx::PillCx;
use crate::ai_feed::AiUsageFeed;
use crate::debug_samples;
use crate::draw::LocalTime;
use crate::draw::{Anchor, TextOptions};
use crate::easing::Ease;
use crate::localsend::SendPill;
use crate::media_art::Artwork;
use crate::media_feed::MediaConfig;
use crate::pill_motion::{PillEdge, PillMotion};
use crate::pill_status::PillStatus;
use crate::slint_ui::generated::PillItem;
use crate::theme;
use crate::visualizer::Visualizer;
use crate::visualizer_math::{ExitDebounce, THUMB_RADIUS, THUMB_SIZE, compact_placement};
use crate::widgets::bluetooth_pill::BluetoothPill;
use crate::widgets::canvas::{Canvas, Faded};
use crate::widgets::effects::{PillLine, pill_line_path};
use crate::widgets::media_page::{LyricNow, MediaPage, draw_pin_badge};
use crate::widgets::notch_chrome::{
    DEFAULT_PILL_SETTING_WIDTH, ISLAND_DEFAULT_SETTING_WIDTH, pill_width_for_setting,
    visualizer_for,
};
use crate::widgets::pill_look::PillLook;
use crate::widgets::pill_readout::{self, PillReadout};
use crate::widgets::pill_layout::{INSET_DIP, hug_width};
use crate::widgets::weather_glance::Weather;
use crate::widgets::pill_width::PillContent;
use crate::widgets::sensors::Sensors;
use crate::widgets::{
    agents_glance, event_glance, idle_pill, key_glance, meeting_glance, music_pill, pill_garland, pill_pet, privacy_dot,
    recording_glance, send_glance,
};
use crate::{icon_data, local_time, speech};

/// The countdown's text while the Timer page's timer runs, for the pill's timer row.
static TIMER_TEXT: Mutex<Option<String>> = Mutex::new(None);

/// The Timer page publishes its running countdown (`24:59`) here, or `None` when it stops; the pill reads it.
pub(crate) fn publish_timer(text: Option<String>) {
    *TIMER_TEXT.lock().unwrap_or_else(PoisonError::into_inner) = text;
}

fn timer_text() -> Option<String> {
    TIMER_TEXT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Width of the music pill's centre while it shows lyrics, fixed so the pill holds still from line to line.
const LYRIC_WIDTH_DIP: f32 = 220.0;
/// Narrowest resting pill: a lone clock still reads as a notch.
const MIN_PILL_WIDTH: f64 = 120.0;
/// How often the pill polls its feeds while it rests folded.
const POLL: Duration = Duration::from_millis(250);

/// The compact artwork as Slint draws it: an image in a rounded square.
#[derive(Clone)]
pub(crate) struct Thumb {
    /// The decoded artwork.
    pub image: Image,
    /// Left and top in pill DIPs.
    pub at: (f32, f32),
    /// The artwork's scale, `1.5` while the pointer rests on it (`AnimateThumbnailHover`).
    pub scale: f32,
    /// The previous track's artwork while it crossfades out.
    pub prev: Option<Image>,
    /// The crossfade's opacities and scales.
    pub look: ThumbLook,
}

/// How the artwork crossfades on a track change: the old art and the new art, as opacity and scale.
#[derive(Clone, Copy)]
pub(crate) struct ThumbLook {
    pub alpha: f32,
    pub scale: f32,
    pub prev_alpha: f32,
    pub prev_scale: f32,
}

impl ThumbLook {
    const REST: Self = Self {
        alpha: 1.0,
        scale: 1.0,
        prev_alpha: 0.0,
        prev_scale: 1.0,
    };
}

/// `AnimateThumbnailSwitchOnly`: the old art fades out over 560 ms (cubic in) while it shrinks to 0.96 over 820 ms
/// (sine in-out); the new art waits 220 ms, then fades in over 600 ms (cubic out) from 1.05 down to 1 (quintic out).
#[derive(Default)]
struct ThumbSwitch {
    generation: Option<u64>,
    image: Option<Image>,
    prev: Option<Image>,
    since: f64,
}

impl ThumbSwitch {
    const OUT_MS: f64 = 560.0;
    const IN_MS: f64 = 600.0;
    const OVERLAP_MS: f64 = 220.0;
    const TOTAL_MS: f64 = Self::OVERLAP_MS + Self::IN_MS;

    fn reset(&mut self) {
        *self = Self::default();
    }

    fn active(&self, now: f64) -> bool {
        self.prev.is_some() && now - self.since < Self::TOTAL_MS
    }

    /// Follows the artwork on show; returns the fading old image, if any, and the look at `now`.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "opacities and scales fit in f32"
    )]
    fn step(&mut self, generation: u64, image: &Image, now: f64) -> (Option<Image>, ThumbLook) {
        if self.generation.is_some_and(|g| g != generation) {
            self.prev = self.image.take();
            self.since = now;
        }
        self.generation = Some(generation);
        self.image = Some(image.clone());
        let e = now - self.since;
        if self.prev.is_some() && e >= Self::TOTAL_MS {
            self.prev = None;
        }
        if self.prev.is_none() {
            return (None, ThumbLook::REST);
        }
        let in_t = ((e - Self::OVERLAP_MS) / Self::IN_MS).clamp(0.0, 1.0);
        let look = ThumbLook {
            alpha: if e < Self::OVERLAP_MS {
                0.0
            } else {
                Ease::CubicOut.apply(in_t) as f32
            },
            scale: if e < Self::OVERLAP_MS {
                1.05
            } else {
                (1.05 - 0.05 * Ease::PowerOut(5.0).apply(in_t)) as f32
            },
            prev_alpha: (1.0 - Ease::CubicIn.apply((e / Self::OUT_MS).clamp(0.0, 1.0))) as f32,
            prev_scale: (1.0 - 0.04 * Ease::SineInOut.apply((e / Self::TOTAL_MS).clamp(0.0, 1.0)))
                as f32,
        };
        (self.prev.clone(), look)
    }
}

/// One frame of the pill: its rows, the artwork thumbnail when it shows one, and what the shell must schedule.
pub(crate) struct PillFrame {
    /// Primitives for `PillScene`.
    pub rows: Vec<PillItem>,
    /// The artwork thumbnail of the music pill.
    pub thumb: Option<Thumb>,
    /// When the next frame is due.
    pub wake: Wake,
}

/// What one frame draws with, so the painters' helpers take one argument.
#[derive(Clone, Copy)]
struct Scene<'a> {
    cx: &'a PillCx,
    /// The pill in pixels.
    area: RectF,
    time: &'a LocalTime,
    input: &'a PillIn,
    now: f64,
}

/// What the shell hands the pill each frame.
pub(crate) struct PillIn {
    /// Pill size in DIPs.
    pub size: (f32, f32),
    /// Pixels per DIP: the painters draw in pixels.
    pub scale: f32,
    /// The pointer in pill DIPs (the pet's eyes follow it).
    pub pointer: (f32, f32),
    pub motion: PillMotion,
    pub radius_dip: f32,
    /// Reduced motion (the battery saver).
    pub reduce_motion: bool,
    /// The privacy dot's opacity: hidden while the greeting plays, fading in after it.
    pub privacy_alpha: f32,
    /// The thumbnail hover and the clipboard peek.
    pub fx: super::pill_hover::Look,
}

/// The folded pill's feeds and state.
pub(crate) struct PillModel {
    sensors: Sensors,
    readout: PillReadout,
    status: PillStatus,
    bluetooth: RefCell<BluetoothPill>,
    visualizer: RefCell<Visualizer>,
    media: MediaPage,
    /// The AI usage monitor the AI page, the quota banners and the settings window share.
    ai: &'static AiUsageFeed,
    exit: RefCell<ExitDebounce>,
    compact_shown: Cell<bool>,
    art: RefCell<Option<(u64, Image)>>,
    pointer: Cell<(f32, f32)>,
    last_minute: Cell<i64>,
    /// The send last drawn, to notice when it changes.
    last_send: RefCell<Option<SendPill>>,
    /// When the send's state variant last changed (ms), for the chip's pop and shake.
    send_since: Cell<f64>,
    /// The artwork crossfade between two tracks.
    switch: RefCell<ThumbSwitch>,
    /// The artwork switched: the shell plays the track-change bounce.
    bounce: Cell<bool>,
    /// DIPs the hover made the pill taller than at rest, so the artwork keeps its place.
    grow_h: Cell<f32>,
    /// The synced lyric the music pill shows, refreshed by [`Self::tick`].
    lyric: RefCell<Option<LyricNow>>,
}

#[allow(
    clippy::fn_params_excessive_bools,
    reason = "three independent inputs keep the precedence readable next to its test"
)]
fn early_content(voice: bool, key: bool, glance: bool) -> Option<PillContent> {
    if voice {
        Some(PillContent::Voice)
    } else if key {
        Some(PillContent::Key)
    } else if glance {
        Some(PillContent::Charging)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Takeover {
    Voice,
    Key(crate::key_notice::Notice),
    Bluetooth,
    Sensors,
    Meeting,
    Event(crate::calendar_feed::Upcoming),
    Agents(crate::agents::glance::Glance),
    Readout,
    Send(SendPill),
    Download(vnotch_core::pill_status::Transfer),
}

#[allow(
    clippy::too_many_arguments,
    clippy::fn_params_excessive_bools,
    reason = "one input per takeover source is exercised directly by its test"
)]
fn takeover_choice(
    voice: bool,
    key: Option<crate::key_notice::Notice>,
    bluetooth: bool,
    sensors_glance: bool,
    meeting: bool,
    event: Option<crate::calendar_feed::Upcoming>,
    readout: bool,
    agents_glance: Option<crate::agents::glance::Glance>,
    send: Option<SendPill>,
    download: Option<vnotch_core::pill_status::Transfer>,
) -> Option<Takeover> {
    if voice {
        return Some(Takeover::Voice);
    }
    if let Some(key) = key {
        return Some(Takeover::Key(key));
    }
    if bluetooth {
        return Some(Takeover::Bluetooth);
    }
    if sensors_glance {
        return Some(Takeover::Sensors);
    }
    if meeting {
        return Some(Takeover::Meeting);
    }
    if let Some(event) = event {
        return Some(Takeover::Event(event));
    }
    if let Some(glance) = agents_glance {
        return Some(Takeover::Agents(glance));
    }
    if readout {
        return Some(Takeover::Readout);
    }
    if let Some(send) = send {
        return Some(Takeover::Send(send));
    }
    download.map(Takeover::Download)
}

/// Keeps the calendar feed fresh for the pill. Only an applied source counts: a link being typed is not fetched.
fn want_events(cfg: &NotchSettings) {
    let has_source = || {
        crate::settings_ui::live::baseline()
            .calendar_sources
            .is_some_and(|s| !s.trim().is_empty())
    };
    crate::calendar_feed::set_pill_wanted(cfg.pill_next_event && has_source());
}

fn card_area_for_privacy_dot(area: RectF, dot_dip: f32, scale: f32, compact: bool) -> RectF {
    RectF {
        right: area.right - privacy_dot_extra_dip(dot_dip, compact) * scale,
        ..area
    }
}

/// How much of the pill's right end a glance card gives up to the privacy dot.
fn privacy_dot_extra_dip(dot_dip: f32, compact: bool) -> f32 {
    if dot_dip <= 0.0 {
        return 0.0;
    }
    let shift = if compact {
        privacy_dot::MUSIC_RIGHT_SHIFT
    } else {
        0.0
    };
    let painter_inset = crate::widgets::pill_layout::INSET_DIP;
    privacy_dot::margin_reserved_dip(dot_dip) - painter_inset + shift
}

impl PillModel {
    /// Starts the feeds the settings ask for.
    pub(crate) fn new(cfg: &NotchSettings) -> Self {
        want_events(cfg);
        Self {
            sensors: Sensors::new(cfg),
            readout: PillReadout::default(),
            status: PillStatus::start(cfg),
            bluetooth: RefCell::new(BluetoothPill::new()),
            visualizer: RefCell::new(visualizer_for(cfg)),
            media: MediaPage::new(cfg.enable_blur_effects),
            ai: super::pages::ai_usage::shared_feed(),
            exit: RefCell::new(ExitDebounce::default()),
            compact_shown: Cell::new(false),
            art: RefCell::new(None),
            pointer: Cell::new((-1e4, -1e4)),
            last_minute: Cell::new(0),
            last_send: RefCell::new(None),
            send_since: Cell::new(0.0),
            switch: RefCell::new(ThumbSwitch::default()),
            bounce: Cell::new(false),
            grow_h: Cell::new(0.0),
            lyric: RefCell::new(None),
        }
    }

    /// Applies changed settings to the feeds.
    pub(crate) fn apply_settings(&self, cfg: &NotchSettings) {
        want_events(cfg);
        self.status.sync(cfg);
        self.sensors.apply_settings(cfg);
        self.ai
            .apply_settings(cfg, &crate::settings_ui::live::baseline());
        crate::agents::apply_settings(cfg);
        self.media.set_blur_effects(cfg.enable_blur_effects);
        crate::visualizer::configure_audio_device(&cfg.visualizer_audio_device_id);
        self.visualizer
            .borrow_mut()
            .set_target_fps(crate::widgets::notch_chrome::animation_rate(cfg));
        self.media.configure(MediaConfig::gated(
            cfg,
            &crate::settings_ui::live::baseline(),
        ));
    }

    /// The notch opens: the privacy dot hides, glances end.
    pub(crate) fn on_expanded(&self) {
        self.visualizer.borrow_mut().set_visible(false);
        self.sensors.set_compact(false);
        self.sensors.cancel_glance();
        self.bluetooth.borrow_mut().cancel_immediate();
        self.media.hidden();
        // The artwork is not drawn while open: a crossfade or bounce left over would play stale after the collapse.
        self.switch.borrow_mut().reset();
        self.bounce.set(false);
    }

    /// The notch rests folded (`compact`) and nothing covers it: the dot may show, the shelf takes drops, a plug may
    /// glance.
    pub(crate) fn set_compact(&self, compact: bool) {
        self.sensors.set_compact(compact);
        self.status.shelf().set_open(compact);
        self.sensors.set_can_glance(compact);
    }

    /// Whether the battery saver is on (reduced motion).
    pub(crate) fn battery_saver(&self) -> bool {
        self.sensors.battery_saver()
    }

    /// The sensors, for the status row's battery.
    pub(crate) fn sensors(&self) -> &Sensors {
        &self.sensors
    }

    /// The media session's app id, which the volume HUD steps.
    pub(crate) fn media_source(&self) -> String {
        self.media.session_source()
    }

    /// Whether the folded pill draws the music layout now, not AI rings or another takeover over a live track.
    pub(crate) fn music_shown(&self) -> bool {
        self.compact_shown.get() && self.content() == PillContent::Music
    }

    /// Whether the folded pill draws the meeting glance now, not a view over it.
    pub(crate) fn meeting_shown(&self) -> bool {
        self.content() == PillContent::Meeting
    }

    /// The artwork the pill's thumbnail shows, decoded; `None` without artwork.
    pub(crate) fn thumb_image(&self) -> Option<Image> {
        self.media.pill_art().map(|art| self.image(&art))
    }

    /// The visualizer's check mark while the clipboard peek shows.
    pub(crate) fn set_copied(&self, copied: bool) {
        self.visualizer.borrow_mut().set_copied_feedback(copied);
    }

    /// The track title on show.
    fn title(&self) -> String {
        if debug_samples::pill_sample().is_some() {
            return "Midnight City".to_owned();
        }
        self.media.compact_state().0
    }

    /// Whether the media session plays, as the pill shows it.
    pub(crate) fn media_playing(&self) -> bool {
        if debug_samples::pill_sample() == Some(PillContent::Music) {
            return true;
        }
        self.media.compact_state().1
    }

    /// Plays or pauses the media session (the middle click).
    pub(crate) fn toggle_play_pause(&self) {
        self.media.toggle_play_pause();
    }

    /// Skips to the next or previous track (the swipe on the pill).
    pub(crate) fn skip(&self, next: bool) {
        self.media.skip(next);
    }

    /// Whether the artwork switched to another track since the last call (the pill bounces).
    pub(crate) fn take_track_bounce(&self) -> bool {
        self.bounce.replace(false)
    }

    pub(crate) fn keeps_awake(&self) -> bool {
        self.media_playing() || timer_text().is_some() || speech::is_showing() || self.send().is_some()
    }

    /// Whether `(x, y)` (pill DIPs) is on the compact artwork while the music pill shows.
    pub(crate) fn thumb_at(&self, x: f32, y: f32, size: (f32, f32)) -> bool {
        if !self.music_shown() {
            return false;
        }
        let place = compact_placement(size.1 - self.grow_h.get());
        (place.thumb_left..=place.thumb_left + THUMB_SIZE).contains(&x)
            && (place.thumb_top..=place.thumb_top + THUMB_SIZE).contains(&y)
    }

    /// The pointer-driven part of the pill's frame: the content kind sets its width.
    pub(crate) fn content(&self) -> PillContent {
        if let Some(sample) = debug_samples::pill_sample() {
            return sample;
        }
        if let Some(kind) = early_content(
            speech::is_showing(),
            self.key().is_some(),
            self.bluetooth.borrow().is_visible() || self.sensors.glance_visible(),
        ) {
            return kind;
        }
        if self.send().is_some() {
            return PillContent::Send;
        }
        let resting = self.resting_content();
        over_music(
            resting,
            self.compact_shown.get(),
            crate::settings_ui::live::current().pill_ai_over_music,
        )
    }

    fn ai_pill_on(&self, cfg: &NotchSettings) -> bool {
        cfg.pill_show_ai
            && cfg.enable_ai_usage_monitoring
            && !crate::widgets::ai_stat_widget::pill_rings(&self.ai.model(), 0, false).is_empty()
    }

    /// The keyboard notice on show, if any.
    fn key(&self) -> Option<crate::key_notice::Notice> {
        let _ = self;
        match debug_samples::pill_sample() {
            Some(PillContent::Key) => Some(debug_samples::pill_key()),
            Some(_) => None,
            None => crate::key_notice::current(),
        }
    }

    /// The calendar event about to start, if the pill announces one.
    fn upcoming(&self) -> Option<crate::calendar_feed::Upcoming> {
        let _ = self;
        match debug_samples::pill_sample() {
            Some(PillContent::Event) => Some(debug_samples::pill_event()),
            Some(_) => None,
            None => {
                let cfg = crate::settings_ui::live::current();
                if !cfg.pill_next_event {
                    return None;
                }
                crate::calendar_feed::upcoming(local_time::now_unix_sec(), cfg.calendar_hide_titles)
            }
        }
    }

    /// The event the folded pill draws now, not a view over it.
    pub(crate) fn event_shown(&self) -> Option<crate::calendar_feed::Upcoming> {
        match self.current_takeover() {
            Some(Takeover::Event(event)) => Some(event),
            _ => None,
        }
    }

    fn resting_content(&self) -> PillContent {
        if self.upcoming().is_some() && !meeting_glance::active() {
            return PillContent::Event;
        }
        if timer_text().is_some() {
            return PillContent::Timer;
        }
        if self.download().is_some() {
            return PillContent::Download;
        }
        let cfg = crate::settings_ui::live::current();
        if cfg.pill_meeting && meeting_glance::active() {
            return PillContent::Meeting;
        }
        let characterless = !cfg.pill_pet && !cfg.pill_garland;
        if characterless && self.ai_pill_on(&cfg) {
            return PillContent::Ai;
        }
        if cfg.pill_show_sensors && characterless {
            return PillContent::Sensors;
        }
        if self.sensors.battery_snapshot().is_power_connected() {
            return PillContent::Charging;
        }
        if self
            .sensors
            .privacy_state()
            .is_some_and(|s| s.microphone_in_use || s.camera_in_use)
        {
            return PillContent::Privacy;
        }
        if self.shelf_count() > 0 {
            return PillContent::Shelf;
        }
        if cfg.pill_garland {
            return PillContent::Garland;
        }
        if cfg.pill_pet {
            return PillContent::Pet;
        }
        PillContent::Idle
    }

    fn pill_yields(&self) -> bool {
        self.compact_shown.get()
    }

    fn download(&self) -> Option<vnotch_core::pill_status::Transfer> {
        match debug_samples::pill_sample() {
            Some(PillContent::Download) => Some(debug_samples::pill_transfer()),
            Some(_) => None,
            None if self.pill_yields() => None,
            None => self.status.download(),
        }
    }

    /// The LocalSend send the pill shows, if any.
    fn send(&self) -> Option<SendPill> {
        let _ = self;
        match debug_samples::pill_sample() {
            Some(PillContent::Send) => Some(debug_samples::pill_send()),
            Some(_) => None,
            None => crate::localsend::pill_state(),
        }
    }

    fn shelf_count(&self) -> usize {
        match debug_samples::pill_sample() {
            Some(PillContent::Shelf) => debug_samples::PILL_SHELF_COUNT,
            Some(_) => 0,
            None if self.pill_yields() => 0,
            None => self.status.shelf().count(),
        }
    }

    /// The width the folded pill heads to, in DIPs: what its content needs, moved by
    /// the Width setting.
    pub(crate) fn target_width(&self, cfg: &NotchSettings) -> f64 {
        let content = self.content();
        let base = match self.hugged_width(content) {
            Ok(width) if width > 0.0 => f64::from(width).max(MIN_PILL_WIDTH),
            Ok(_) => content.width_dip(),
            Err(e) => {
                crate::log::error("PILL", &format!("pill width failed: {e}"));
                content.width_dip()
            }
        };
        let (setting, default) = if cfg.enable_dynamic_island_mode {
            (cfg.dynamic_island_width, ISLAND_DEFAULT_SETTING_WIDTH)
        } else {
            (cfg.width, DEFAULT_PILL_SETTING_WIDTH)
        };
        pill_width_for_setting(base, f64::from(setting), default, content.shrink_floor())
    }

    /// The content's own width in DIPs; 0 when there is nothing to measure.
    fn hugged_width(&self, content: PillContent) -> Result<f32> {
        let cx = &PillCx::new(1.0);
        if let Some(choice) = self.current_takeover() {
            // The cards [`Self::beside_privacy_dot`] draws are cut short of the dot.
            let dot = privacy_dot_extra_dip(self.privacy_dot_dip(), self.compact_shown.get());
            let beside = |width: f32| if width > 0.0 { width + dot } else { 0.0 };
            return match choice {
                Takeover::Voice => recording_glance::width(cx),
                Takeover::Key(notice) => key_glance::width(cx, &notice).map(beside),
                Takeover::Bluetooth => self.bluetooth.borrow().width(cx),
                Takeover::Sensors => self.sensors.glance_width(cx),
                Takeover::Meeting => meeting_glance::width(cx).map(beside),
                Takeover::Event(event) => event_glance::width(cx, &event).map(beside),
                Takeover::Agents(glance) => agents_glance::width(cx, &glance).map(beside),
                Takeover::Readout => {
                    let time = LocalTime::now();
                    let feed = self.readout_feed(&time);
                    pill_readout::row_width(cx, content, &feed, self.privacy_dot_dip())
                }
                Takeover::Send(send) => send_glance::width(cx, &send).map(beside),
                // The progress bar stretches: there is no content width to hug.
                Takeover::Download(_) => Ok(0.0),
            };
        }
        if self.compact_shown.get() {
            let weather = self.weather();
            let (left, bars) = music_pill::reach();
            let dot = self.privacy_dot_dip();
            let clock = if self.lyric.borrow().is_some() {
                LYRIC_WIDTH_DIP
            } else {
                music_pill::clock_row_width(cx, &weather)?
            };
            return Ok(hug_width(clock, left, bars + dot));
        }
        if content == PillContent::Pet {
            return pill_pet::width(cx, self.weather_on());
        }
        let weather = self.weather();
        let centre = if self.charge_row().is_some() {
            idle_pill::charging_width(cx, &weather)? - 2.0 * INSET_DIP
        } else {
            music_pill::clock_row_width(cx, &weather)?
        };
        let chip = self.status.first_reach(cx)?;
        let mut left = chip;
        let shelf = self.shelf_count();
        if shelf > 0 {
            left = left.max(crate::pill_status::shelf_reach(cx, shelf, chip > 0.0)?);
        }
        let privacy = self.sensors.privacy_state();
        let right = privacy.as_ref().map_or(0.0, privacy_dot::edge_reach_dip);
        Ok(hug_width(centre, left, right))
    }

    /// The outline the pill is drawn with while folded and uncovered.
    pub(crate) fn look(&self) -> PillLook {
        match self.content() {
            PillContent::Garland => PillLook::Garland,
            PillContent::Pet => PillLook::Pet,
            _ => PillLook::Notch,
        }
    }

    /// Phase of the music ripple on the liquid edge, `None` unless music plays.
    pub(crate) fn ripple(&self, now_ms: f64) -> Option<f32> {
        if debug_samples::pill_sample() == Some(PillContent::Music) {
            return Some(music_pill::SAMPLE_RIPPLE_PHASE);
        }
        (self.compact_shown.get() && self.media_playing()).then(|| music_pill::ripple_phase(now_ms))
    }

    /// Advances the feeds; returns whether something new must be drawn. `banner_active`: a banner card covers the
    /// pill, so glances end instead of starting.
    pub(crate) fn tick(
        &self,
        now_ms: f64,
        flags: crate::bluetooth_feed::NotchFlags,
        banner_active: bool,
    ) -> bool {
        // Compact state follows the media, never the draw path: a takeover row skips `compact`.
        if !flags.expanded {
            self.update_compact(now_ms);
        }
        self.sensors.tick();
        let mut changed = self.status.take_changed() | self.status.counting();
        {
            let mut v = self.visualizer.borrow_mut();
            v.set_buffering(false);
            v.tick();
        }
        changed |= crate::agents::take_changed();
        let lyric = (!flags.expanded && self.compact_shown.get())
            .then(|| self.lyric_now())
            .flatten();
        let previous = self.lyric.replace(lyric);
        changed |= previous.as_ref().map(|l| &l.line) != self.lyric.borrow().as_ref().map(|l| &l.line);
        let send = self.send();
        let previous = self.last_send.replace(send.clone());
        let variant = |p: &Option<SendPill>| {
            p.as_ref()
                .map(|p| (p.direction, std::mem::discriminant(&p.state)))
        };
        if variant(&previous) != variant(&send) {
            self.send_since.set(now_ms);
        }
        changed |= previous != send;
        let content = self.content();
        let ai = content == PillContent::Ai;
        changed |= self.readout.tick(content)
            || self.readout.ai_edge(ai)
            || (ai && self.readout.ai_changed(&self.ai.model()));
        if banner_active {
            self.sensors.cancel_glance();
            self.bluetooth.borrow_mut().cancel_immediate();
        } else {
            self.bluetooth.borrow_mut().tick(now_ms, flags);
        }
        let unit = if crate::settings_ui::live::current().pill_clock_seconds {
            1
        } else {
            60
        };
        let stamp = local_time::now_unix_sec() / unit;
        changed |= self.last_minute.replace(stamp) != stamp;
        changed
    }

    /// Whether the folded pill needs frames at the display's rate (fades, glances).
    fn wants_smooth(&self, now_ms: f64) -> bool {
        self.sensors.wants_frames()
            || self.sensors.glance_visible()
            || self.bluetooth.borrow().wants_frames(now_ms)
            || self.exit.borrow().is_armed()
            || self.switch.borrow().active(now_ms)
    }

    fn lyric_now(&self) -> Option<LyricNow> {
        if debug_samples::pill_sample().is_some() {
            return debug_samples::pill_lyric();
        }
        crate::settings_ui::live::current()
            .pill_lyrics
            .then(|| self.media.lyric_now())
            .flatten()
    }

    fn weather_on(&self) -> bool {
        !self.compact_shown.get()
            && crate::settings_ui::live::current().pill_show_weather
            && self.status.chips().is_empty()
    }

    fn charge_row(&self) -> Option<idle_pill::Charge> {
        if self.compact_shown.get() {
            return None;
        }
        idle_pill::charge_for(
            &self.sensors.battery_snapshot(),
            debug_samples::pill_sample(),
        )
    }

    fn music_clock(&self) -> bool {
        self.compact_shown.get()
    }

    fn music_playing(&self) -> bool {
        debug_samples::pill_sample() == Some(PillContent::Music) || self.media_playing()
    }

    /// One frame of the folded pill at `now_ms`.
    #[allow(
        clippy::too_many_lines,
        reason = "the scene, the painters and the next wake read best in one sequence"
    )]
    pub(crate) fn frame(&self, input: &PillIn, now_ms: f64) -> PillFrame {
        let s = input.scale;
        self.pointer.set(input.pointer);
        self.grow_h.set(input.fx.grow.1);
        let cx = PillCx::new(s);
        let sampled =
            debug_samples::pill_sample().map(|_| debug_samples::pill_time(LocalTime::now()));
        let time = sampled.unwrap_or_else(LocalTime::now);
        let scene = Scene {
            cx: &cx,
            area: RectF {
                left: 0.0,
                top: 0.0,
                right: input.size.0 * s,
                bottom: (input.size.1 - input.fx.grow.1) * s,
            },
            time: &time,
            input,
            now: now_ms,
        };
        let mut thumb = None;
        if let Err(e) = self.collapsed(&scene, &mut thumb) {
            crate::log::error("PILL", &format!("pill frame failed: {e}"));
        }
        // The liquid edge's own pace is the shell's (`Shell::liquid_period`).
        // Takeovers and a paused track leave on a timer and the pet watches the pointer: all keep the quick poll.
        // The next event only changes by the minute, so it keeps the resting pace.
        let mut wake = if !matches!(self.current_takeover(), None | Some(Takeover::Event(_)))
            || self.content() == PillContent::Pet
            || (self.compact_shown.get() && !self.media_playing())
        {
            Wake::After(POLL)
        } else {
            rest_wake()
        };
        if self.wants_smooth(now_ms) {
            wake = Wake::Frame;
        } else if self.visualizer.borrow().wants_frames()
            || self.content() == PillContent::Garland
            || self.pet_gaze_live(input)
            || self.send_moving(input, now_ms)
            || (speech::is_showing() && !speech::transcript_done() && !self.voice_still(input))
        {
            wake = wake.min(Wake::After(Duration::from_millis(33)));
        }
        if let Some(lyric) = self.lyric.borrow().as_ref()
            && self.media_playing()
        {
            wake = wake.min(Wake::After(lyric.next_in.max(Duration::from_millis(50))));
        }
        PillFrame {
            rows: cx.rows(),
            thumb,
            wake,
        }
    }

    fn voice_still(&self, input: &PillIn) -> bool {
        input.reduce_motion || self.battery_saver()
    }

    fn pet_gaze_live(&self, input: &PillIn) -> bool {
        self.content() == PillContent::Pet && !input.reduce_motion
    }

    fn send_motion(&self, input: &PillIn, now_ms: f64) -> send_glance::Motion {
        send_glance::Motion {
            now_ms,
            elapsed_ms: self.send_elapsed(now_ms),
            still: input.reduce_motion || self.battery_saver(),
        }
    }

    /// How long the send state has lasted; a forced snapshot sample is one frame, so it shows the settled pose.
    fn send_elapsed(&self, now_ms: f64) -> f64 {
        if debug_samples::pill_sample().is_some() {
            f64::INFINITY
        } else {
            now_ms - self.send_since.get()
        }
    }

    /// Whether the send state on show moves, so the pill wants frames.
    fn send_moving(&self, input: &PillIn, now_ms: f64) -> bool {
        let motion = self.send_motion(input, now_ms);
        self.content() == PillContent::Send
            && !motion.still
            && self
                .send()
                .is_some_and(|s| send_glance::animating(s.state, motion.elapsed_ms))
    }

    /// `Widget::draw_collapsed`: what the folded pill draws, in the old order.
    #[allow(
        clippy::too_many_lines,
        reason = "the old `draw_collapsed` sequence, kept flat so its order can be compared"
    )]
    fn collapsed(&self, scene: &Scene<'_>, thumb: &mut Option<Thumb>) -> Result<()> {
        let Scene {
            cx,
            area,
            time,
            input,
            now,
        } = *scene;
        if self.takeover(scene)? {
            return Ok(());
        }
        let pet = self.content() == PillContent::Pet;
        let pet_weather = pet && self.weather_on();
        if self.content() == PillContent::Garland {
            pill_garland::draw(cx, area, now)?;
        }
        let keep_left_of = if self.compact_shown.get() {
            let (_, bars) = music_pill::reach();
            Some(area.right - bars * cx.scale())
        } else if pet_weather {
            pill_pet::temp_left(cx, area, self.sensors.pill_forecast().as_ref())?
        } else {
            None
        };
        self.privacy_dot(scene, keep_left_of)?;
        let charge = self.charge_row();
        *thumb = self.compact(scene)?;
        if pet {
            let pointer = (input.pointer.0 * input.scale, input.pointer.1 * input.scale);
            pill_pet::draw_face(cx, area, time, pointer)?;
        } else {
            self.draw_clock(scene, charge.as_ref())?;
        }
        self.pill_line(scene)?;
        if !self.compact_shown.get() && !self.status.draw_first(cx, area)? && pet_weather {
            pill_pet::draw_weather(
                cx,
                area,
                self.sensors.pill_forecast().as_ref(),
                self.sensors.pill_weather_loading(),
            )?;
        }
        match self.shelf_count() {
            0 => Ok(()),
            count => {
                let beside_chip = self.status.first_reach(cx)? > 0.0;
                let centre = music_pill::clock_row_width(cx, &self.weather())?;
                crate::pill_status::draw_shelf(cx, area, count, beside_chip, centre)
            }
        }
    }

    fn beside_privacy_dot(
        &self,
        scene: &Scene<'_>,
        area: RectF,
        paint: impl FnOnce(&dyn Canvas, RectF) -> Result<()>,
    ) -> Result<()> {
        let card = card_area_for_privacy_dot(
            area,
            self.privacy_dot_dip(),
            scene.cx.scale(),
            self.compact_shown.get(),
        );
        paint(scene.cx, card)?;
        self.privacy_dot(scene, None)
    }

    fn takeover_card(
        &self,
        scene: &Scene<'_>,
        area: RectF,
        paint: impl FnOnce(&dyn Canvas, RectF) -> Result<()>,
    ) -> Result<()> {
        self.beside_privacy_dot(scene, area, paint)?;
        self.pill_line(scene)
    }

    /// The content that fills the whole folded pill (a glance, the timer or sensors row, a download); returns whether
    /// one did.
    fn takeover(&self, scene: &Scene<'_>) -> Result<bool> {
        let (cx, area) = (scene.cx, scene.area);
        let Some(choice) = self.current_takeover() else {
            return Ok(false);
        };
        match choice {
            Takeover::Voice => {
                recording_glance::draw_voice_glance(cx, area, self.voice_still(scene.input))?;
            }
            Takeover::Key(notice) => {
                self.beside_privacy_dot(scene, area, |cx, card| key_glance::draw(cx, card, &notice))?;
            }
            Takeover::Bluetooth => {
                self.bluetooth.borrow().draw(cx, area, scene.now)?;
            }
            Takeover::Sensors => self.sensors.draw_glance(cx, area)?,
            Takeover::Meeting => {
                self.beside_privacy_dot(scene, area, |cx, card| {
                    meeting_glance::draw_meeting_glance(cx, card, self.voice_still(scene.input))
                })?;
            }
            Takeover::Event(event) => {
                self.beside_privacy_dot(scene, area, |cx, card| {
                    event_glance::draw(cx, card, &event)
                })?;
            }
            Takeover::Agents(glance) => {
                self.beside_privacy_dot(scene, area, |cx, card| {
                    agents_glance::draw(cx, card, &glance)
                })?;
            }
            Takeover::Readout => self.readout_row(scene)?,
            Takeover::Send(send) => self.takeover_card(scene, area, |cx, card| {
                send_glance::draw(cx, card, &send, self.send_motion(scene.input, scene.now))
            })?,
            Takeover::Download(transfer) => self.takeover_card(scene, area, |cx, card| {
                crate::pill_status::draw_download(cx, card, &transfer)
            })?,
        }
        Ok(true)
    }

    fn current_takeover(&self) -> Option<Takeover> {
        let content = self.content();
        takeover_choice(
            recording_glance::active(),
            self.key(),
            self.bluetooth.borrow().is_visible(),
            self.sensors.glance_visible(),
            content == PillContent::Meeting,
            (content == PillContent::Event)
                .then(|| self.upcoming())
                .flatten(),
            matches!(
                content,
                PillContent::Timer | PillContent::Sensors | PillContent::Ai
            ),
            crate::agents::glance::current(),
            (content == PillContent::Send)
                .then(|| self.send())
                .flatten(),
            self.download(),
        )
    }

    fn readout_feed(&self, time: &LocalTime) -> pill_readout::Feed {
        let cfg = crate::settings_ui::live::current();
        let live = pill_readout::Live {
            clock: pill_readout::clock_text(time),
            weather: self
                .sensors
                .pill_forecast()
                .filter(|_| cfg.pill_show_weather),
            headphones: self.sensors.headphones_battery(),
            timer: timer_text(),
            rings: crate::widgets::ai_stat_widget::pill_rings(
                &self.ai.model(),
                local_time::now_dotnet_ticks(),
                cfg.pill_ai_weekly,
            ),
            ring_percent: cfg.pill_ai_percent,
        };
        self.readout.feed(live)
    }

    fn readout_row(&self, scene: &Scene<'_>) -> Result<()> {
        let (cx, area) = (scene.cx, scene.area);
        let feed = self.readout_feed(scene.time);
        let dot_dip = self.privacy_dot_dip();
        let weather_left = pill_readout::draw(cx, (area, dot_dip), self.content(), &feed)?;
        self.privacy_dot(scene, weather_left)?;
        self.pill_line(scene)
    }

    fn privacy_dot_dip(&self) -> f32 {
        self.sensors
            .privacy_state()
            .as_ref()
            .map_or(0.0, privacy_dot::reserved_dip)
    }

    fn privacy_dot(&self, scene: &Scene<'_>, keep_left_of: Option<f32>) -> Result<()> {
        let alpha = scene.input.privacy_alpha;
        if alpha <= 0.0 {
            return Ok(());
        }
        let faded = crate::widgets::canvas::Faded::new(scene.cx, alpha);
        let mut area = scene.area;
        if self.compact_shown.get() {
            area.right -= privacy_dot::MUSIC_RIGHT_SHIFT * scene.cx.scale();
        }
        self.sensors.draw_collapsed(&faded, area, keep_left_of)
    }

    /// The weather beside the pill's clock: hidden when the setting is off or a status chip shows.
    fn weather(&self) -> Weather {
        if crate::settings_ui::live::current().pill_show_weather && self.status.chips().is_empty() {
            self.sensors.pill_weather()
        } else {
            Weather::Hidden
        }
    }

    fn draw_clock(&self, scene: &Scene<'_>, charge: Option<&idle_pill::Charge>) -> Result<()> {
        let (cx, area) = (scene.cx, scene.area);
        if let Some(line) = self.lyric.borrow().as_ref().and_then(|l| l.line.as_deref())
            && self.compact_shown.get()
        {
            let s = cx.scale();
            let size = crate::widgets::pill_layout::font_dip(crate::widgets::pill_layout::SECONDARY_DIP);
            let block = crate::widgets::canvas::text(line, size, theme::ink(), cx);
            cx.text_with(
                &block,
                (f32::midpoint(area.left, area.right), crate::widgets::pill_layout::mid_y(area)),
                TextOptions {
                    anchor: Anchor::Center,
                    italic: false,
                    max_width: Some(LYRIC_WIDTH_DIP * s),
                },
            )?;
            return Ok(());
        }
        let text = pill_readout::clock_text(scene.time);
        let weather = self.weather();
        if let Some(charge) = charge {
            return idle_pill::draw_charging(cx, area, &text, charge, &weather);
        }
        if self.music_clock() || !matches!(weather, Weather::Hidden) {
            return music_pill::draw_clock_row(cx, area, &text, &weather);
        }
        idle_pill::draw_clock(cx, area, &text)
    }

    /// The thin line inside the pill's bottom edge, which carries the music ripple and its tint.
    fn pill_line(&self, scene: &Scene<'_>) -> Result<()> {
        // The line hugs the grown body's bottom edge; the rest of the content stays at the resting height.
        let area = RectF {
            bottom: scene.input.size.1 * scene.cx.scale(),
            ..scene.area
        };
        let cfg = crate::settings_ui::live::current();
        if !crate::settings_ui::liquid_pill(&cfg)
            || !cfg.pill_show_line
            || self.content() == PillContent::Pet
        {
            return Ok(());
        }
        let playing = self.music_playing();
        let tint = playing.then(|| self.media.wave_tint()).flatten();
        let line = PillLine {
            edge: PillEdge {
                left: area.left,
                width: area.right - area.left,
                radius: scene.input.radius_dip * scene.input.scale,
                scale: scene.input.scale,
                motion: scene.input.motion,
            },
            bottom: area.bottom,
            color: tint.map_or(
                if playing { theme::WAVE } else { theme::track() },
                music_pill::edge_ink,
            ),
        };
        pill_line_path(scene.cx, &line)
    }

    /// The compact artwork and visualizer while a track shows; returns the artwork image when one is decoded.
    #[allow(
        clippy::too_many_lines,
        reason = "the artwork or its placeholder, the pin badge and the bars read best in one sequence"
    )]
    fn compact(&self, scene: &Scene<'_>) -> Result<Option<Thumb>> {
        let (cx, area) = (scene.cx, scene.area);
        if !self.compact_shown.get() {
            self.switch.borrow_mut().reset();
            return Ok(None);
        }
        let s = cx.scale();
        let fx = scene.input.fx;
        let rest_h = (area.bottom - area.top) / s;
        let place = compact_placement(rest_h);
        let at = (
            area.left + place.thumb_left * s,
            area.top + place.thumb_top * s,
        );
        let size = THUMB_SIZE * s * fx.thumb_scale;
        let faded = Faded::new(cx, fx.thumb_alpha);
        let mut thumb = None;
        if let Some(art) = self.media.pill_art() {
            draw_pin_badge(
                &faded,
                (at.0 + size, at.1 + size),
                THUMB_SIZE * fx.thumb_scale,
                self.media.pill_pin_reveal(),
            )?;
            let image = self.image(&art);
            let (prev, mut look) = self
                .switch
                .borrow_mut()
                .step(art.generation, &image, scene.now);
            look.alpha *= fx.thumb_alpha;
            look.prev_alpha *= fx.thumb_alpha;
            if prev.is_some() && look.prev_alpha >= 1.0 {
                self.bounce.set(true);
            }
            thumb = Some(Thumb {
                image,
                at: (at.0 / s, at.1 / s),
                scale: fx.thumb_scale,
                prev,
                look,
            });
        } else {
            // Browser tabs often have no artwork: keep the slot filled so the pill does not look half empty.
            faded.rounded_rect(
                (at.0, at.1, size, size),
                THUMB_RADIUS * s * fx.thumb_scale,
                theme::track(),
            )?;
            let glyph = size * 0.55;
            let inset = (size - glyph) / 2.0;
            faded.icon(
                icon_data::THUMBNAIL_FALLBACK,
                (at.0 + inset, at.1 + inset, glyph, glyph),
                theme::ink_dim(),
            )?;
        }
        let origin = (
            area.right - place.viz_inset * s,
            area.top + place.viz_top * s,
        );
        let tint = self.media.wave_tint().unwrap_or_else(theme::accent);
        self.visualizer.borrow().draw_canvas(cx, origin, tint)?;
        self.draw_compact_text(scene, &place)?;
        Ok(thumb)
    }

    /// The hover title under the artwork and the peek's "Copied" (`CompactTitleMarquee`, `ClipboardCopiedText`).
    fn draw_compact_text(
        &self,
        scene: &Scene<'_>,
        place: &crate::visualizer_math::CompactPlacement,
    ) -> Result<()> {
        let (cx, area, fx) = (scene.cx, scene.area, scene.input.fx);
        let s = cx.scale();
        if fx.text_alpha > 0.01 {
            let label = crate::i18n::tr("clipboard.copied");
            let label = label.trim_start_matches(['✓', ' ']);
            let faded = Faded::new(cx, fx.text_alpha);
            let block = crate::widgets::canvas::text(
                label,
                crate::widgets::pill_layout::font_dip(11.0),
                theme::ink(),
                &faded,
            );
            let at = (
                area.left + (place.thumb_left + fx.text_dx) * s,
                area.top + (place.thumb_top + THUMB_SIZE / 2.0 + 2.0) * s,
            );
            faded.text_anchored(&block, at, Anchor::Left)?;
        }
        if fx.info > 0.01 {
            let title = self.title();
            let faded = Faded::new(cx, fx.info);
            let block = crate::widgets::canvas::text(
                &title,
                crate::widgets::pill_layout::font_dip(10.5),
                theme::ink(),
                &faded,
            );
            // Below the artwork's row: 14 DIPs of margin, the 2 of the canvas and the line's half height.
            let at = (
                (area.left + area.right) / 2.0,
                area.top + (place.thumb_top + THUMB_SIZE + 14.0 + 2.0 + 8.0) * s,
            );
            let width = (area.right - area.left - 8.0 * s).max(0.0);
            faded.text_with(
                &block,
                at,
                TextOptions {
                    anchor: Anchor::Center,
                    italic: false,
                    max_width: Some(width),
                },
            )?;
        }
        Ok(())
    }

    /// `art` as a Slint image, decoded once per generation.
    fn image(&self, art: &Artwork) -> Image {
        if let Some((generation, image)) = self.art.borrow().as_ref()
            && *generation == art.generation
        {
            return image.clone();
        }
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(art.width, art.height);
        for (dst, src) in buffer
            .make_mut_slice()
            .iter_mut()
            .zip(art.bgra.as_chunks::<4>().0)
        {
            *dst = Rgba8Pixel {
                r: src[2],
                g: src[1],
                b: src[0],
                a: src[3],
            };
        }
        // `Artwork` is premultiplied BGRA; the pixel buffer type is straight RGBA, so a premultiplied image is
        // built from it explicitly.
        let image = Image::from_rgba8_premultiplied(buffer);
        *self.art.borrow_mut() = Some((art.generation, image.clone()));
        image
    }

    /// Keeps the compact content up a moment after the media stops; returns whether it shows
    /// (`Shell::update_compact`).
    fn update_compact(&self, now: f64) -> bool {
        if let Some(sample) = debug_samples::pill_sample() {
            let music = sample == PillContent::Music;
            self.compact_shown.set(music);
            if music {
                self.visualizer
                    .borrow_mut()
                    .set_sample_pose(&music_pill::SAMPLE_BAR_HEIGHTS);
            }
            return music;
        }
        let (track, playing) = self.media.compact_state();
        let mut visualizer = self.visualizer.borrow_mut();
        let mut exit = self.exit.borrow_mut();
        if !track.is_empty() {
            exit.cancel();
            self.compact_shown.set(true);
            visualizer.set_track_id(&track);
            visualizer.set_playing(playing);
        } else if self.compact_shown.get() {
            exit.arm(now);
            visualizer.set_playing(false);
            if exit.take_due(now) {
                self.compact_shown.set(false);
                visualizer.set_track_id("");
            }
        }
        let music_drawn = self.content() == PillContent::Music;
        visualizer.set_visible(music_drawn);
        self.compact_shown.get()
    }
}

/// Music replaces the resting content while a track shows, unless the AI rings are set to win.
fn over_music(resting: PillContent, compact_shown: bool, ai_over_music: bool) -> PillContent {
    let wins = resting == PillContent::Event || (resting == PillContent::Ai && ai_over_music);
    if compact_shown && !wins {
        PillContent::Music
    } else {
        resting
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::pill_layout::INSET_DIP;
    use vnotch_core::privacy::PrivacyIndicatorState;

    #[test]
    fn music_beats_ai_rings_unless_the_setting_says_otherwise() {
        assert_eq!(over_music(PillContent::Ai, true, false), PillContent::Music);
        assert_eq!(over_music(PillContent::Ai, true, true), PillContent::Ai);
        assert_eq!(over_music(PillContent::Ai, false, false), PillContent::Ai);
        assert_eq!(
            over_music(PillContent::Idle, true, true),
            PillContent::Music
        );
    }

    #[test]
    fn voice_dictation_outranks_every_takeover_row() {
        let glance = crate::agents::glance::Glance {
            status: vnotch_core::agents::board::Status::Working,
            active: 2,
        };
        let send = SendPill {
            direction: crate::localsend::Direction::Send,
            alias: "Phone".to_owned(),
            state: crate::localsend::SendState::Progress(50),
        };
        let download = vnotch_core::pill_status::Transfer {
            name: "file.iso".to_owned(),
            source: vnotch_core::pill_status::TransferSource::Browser,
            done_bytes: 1,
            total_bytes: Some(2),
            bytes_per_sec: None,
        };
        assert_eq!(
            takeover_choice(
                true,
                None,
                true,
                true,
                false,
                None,
                true,
                Some(glance),
                Some(send.clone()),
                Some(download.clone()),
            ),
            Some(Takeover::Voice)
        );
        assert_eq!(
            takeover_choice(
                false,
                None,
                true,
                true,
                false,
                None,
                true,
                Some(glance),
                Some(send.clone()),
                Some(download.clone()),
            ),
            Some(Takeover::Bluetooth)
        );
        assert_eq!(
            takeover_choice(
                false,
                None,
                false,
                true,
                false,
                None,
                true,
                Some(glance),
                Some(send.clone()),
                Some(download.clone()),
            ),
            Some(Takeover::Sensors)
        );
        assert_eq!(
            takeover_choice(
                false,
                None,
                false,
                false,
                false,
                None,
                true,
                Some(glance),
                Some(send.clone()),
                Some(download.clone()),
            ),
            Some(Takeover::Agents(glance))
        );
        assert_eq!(
            takeover_choice(
                false,
                None,
                false,
                false,
                false,
                None,
                true,
                None,
                Some(send.clone()),
                Some(download.clone()),
            ),
            Some(Takeover::Readout)
        );
        assert_eq!(
            takeover_choice(
                false,
                None,
                false,
                false,
                false,
                None,
                false,
                None,
                Some(send.clone()),
                Some(download.clone()),
            ),
            Some(Takeover::Send(send))
        );
        assert_eq!(
            takeover_choice(
                false,
                None,
                false,
                false,
                false,
                None,
                false,
                None,
                None,
                Some(download.clone()),
            ),
            Some(Takeover::Download(download))
        );
        assert_eq!(
            takeover_choice(
                false,
                None,
                false,
                false,
                false,
                None,
                false,
                None,
                None,
                None,
            ),
            None
        );
    }

    #[test]
    fn a_key_notice_beats_bluetooth_and_an_event_beats_music() {
        let key = crate::key_notice::Notice::Caps(true);
        let pick = |voice| {
            let k = Some(key.clone());
            takeover_choice(voice, k, true, false, false, None, false, None, None, None)
        };
        assert_eq!(pick(true), Some(Takeover::Voice));
        assert_eq!(pick(false), Some(Takeover::Key(key.clone())));
        assert_eq!(over_music(PillContent::Event, true, false), PillContent::Event);
    }

    #[test]
    fn voice_content_outranks_a_charging_or_bluetooth_glance() {
        assert_eq!(early_content(true, true, true), Some(PillContent::Voice));
        assert_eq!(early_content(false, true, true), Some(PillContent::Key));
        assert_eq!(early_content(false, false, true), Some(PillContent::Charging));
        assert_eq!(early_content(false, false, false), None);
    }

    #[test]
    fn takeover_cards_keep_clear_of_the_privacy_dot() {
        let area = RectF {
            left: 0.0,
            top: 0.0,
            right: 364.0,
            bottom: 42.0,
        };
        let mic = PrivacyIndicatorState {
            microphone_in_use: true,
            ..PrivacyIndicatorState::default()
        };
        let pair = PrivacyIndicatorState {
            microphone_in_use: true,
            camera_in_use: true,
            ..PrivacyIndicatorState::default()
        };
        for state in [&mic, &pair] {
            let dot_dip = privacy_dot::reserved_dip(state);
            let card = card_area_for_privacy_dot(area, dot_dip, 1.0, false);
            let content_right = card.right - INSET_DIP;
            let wanted = area.right - privacy_dot::margin_reserved_dip(dot_dip);
            assert!(
                (content_right - wanted).abs() < 0.001,
                "card right {content_right} must clear the dot at {wanted}"
            );
            assert!(
                content_right > area.left + INSET_DIP,
                "card keeps usable width"
            );
        }
        assert!(
            card_area_for_privacy_dot(area, 0.0, 1.0, false).right == area.right,
            "no dot leaves the card area untouched"
        );
        let dot_dip = privacy_dot::reserved_dip(&mic);
        let compact = card_area_for_privacy_dot(area, dot_dip, 1.0, true);
        let normal = card_area_for_privacy_dot(area, dot_dip, 1.0, false);
        assert!((normal.right - compact.right - privacy_dot::MUSIC_RIGHT_SHIFT).abs() < 0.001);
        let scaled = card_area_for_privacy_dot(area, dot_dip, 2.0, false);
        assert!((area.right - scaled.right - 2.0 * (area.right - normal.right)).abs() < 0.001);
    }
}
