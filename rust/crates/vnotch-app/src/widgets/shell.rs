//! The expanded notch: navigation bar, status area and the page selected by the active view. Transient surfaces
//! (the startup greeting and notification banners) replace the page while they are on screen.

#[cfg(windows)]
use std::cell::{Cell, OnceCell, RefCell};

use vnotch_core::platform::nav_tabs::{
    NAV_TAB_KEYS, parse_unique_tokens, resolve_full_nav_tab_order,
};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

use crate::ai_feed::AiUsageFeed;
use crate::banner::NoticeOptions;
#[cfg(windows)]
use crate::banner::Step;
#[cfg(windows)]
use crate::banner::{AppNotice, Banners, Frame, Gate, Geometry};
#[cfg(windows)]
use crate::banner_layout::Measure;
#[cfg(windows)]
use crate::debug_samples::{self, Sample};
use crate::draw::{Color};
#[cfg(windows)]
use crate::draw::{Anchor, FitText, LocalTime, Weight};
#[cfg(windows)]
use crate::draw::{DrawCx, Widget};
#[cfg(windows)]
use crate::easing::now_ms;
#[cfg(windows)]
use crate::flow::{FlowText, Place};
#[cfg(windows)]
use crate::greeting::{Greeting, GreetingShape, NotchSize};
#[cfg(windows)]
use crate::media_feed::MediaConfig;
#[cfg(windows)]
use crate::notes::NotesPage;
use crate::notification_feed;
#[cfg(windows)]
use crate::pill_status::PillStatus;
#[cfg(windows)]
use crate::reminders::{self, Reminders};
use crate::settings_ui::live;
#[cfg(windows)]
use crate::ticks::now_ticks;
use crate::updates::{self, DownloadState};
use crate::visualizer::{Visualizer, configure_audio_device, primary_refresh_hz};
use crate::visualizer_math::{target_fps};
#[cfg(windows)]
use crate::visualizer_math::{ExitDebounce, THUMB_SIZE, compact_placement};
use crate::{icon_data, nav, theme};
#[cfg(windows)]
use crate::{app_settings, local_time};

#[cfg(windows)]
use super::ai_page::{self, AiAction};
#[cfg(windows)]
use super::ai_stat_widget::{AiStatWidget, AiView};
#[cfg(windows)]
use super::audio_page::AudioPage;
#[cfg(windows)]
use super::banner_card;
use super::battery_page;
#[cfg(windows)]
use super::bluetooth_pill::BluetoothPill;
#[cfg(windows)]
use super::calendar_strip::CalendarStrip;
use super::clipboard_page::ClipboardPage;
use super::controls_page::{self};
#[cfg(windows)]
use super::controls_page::{ControlsPage};
#[cfg(windows)]
use super::effects::{self, PillLine};
#[cfg(windows)]
use super::input::{Drag, KeyboardRequest};
#[cfg(windows)]
use super::input::{Key};
#[cfg(windows)]
use super::media_page::MediaPage;
#[cfg(windows)]
use super::media_volume::{MediaVolume};
#[cfg(windows)]
use super::media_volume::{self, Part, VolumeDrag};
#[cfg(windows)]
use super::pill_look::PillLook;
#[cfg(windows)]
use super::pill_readout::{self, PillReadout};
#[cfg(windows)]
use super::recording_glance;
#[cfg(windows)]
use super::sensors::Sensors;
#[cfg(windows)]
use super::system_monitor_widget::{Presence, SystemMonitor};
#[cfg(windows)]
use super::timer_page::{CompletionClick, TimerFrame, TimerPage};
#[cfg(windows)]
use super::timer_paint::PillShape;
#[cfg(windows)]
use super::tooltip::{Tooltip};
#[cfg(windows)]
use super::tooltip::{Tip};
#[cfg(windows)]
use super::volume_hud::{Pill, VolumeHud, Wheel};
#[cfg(windows)]
use super::{AnalogClock, DigitalClock, WordClock};
#[cfg(windows)]
use super::{pill_garland, pill_pet};

pub(crate) const UPDATE_GREEN: Color = Color(0x30, 0xD1, 0x58, 255);
/// The keyboard focus ring around the focused navigation control.
const FOCUS_RING: Color = Color(255, 255, 255, 0xE6);
/// Label size of the active navigation tab, in DIPs.
const NAV_LABEL_DIP: f32 = 12.5;
/// Space kept right of the navigation strip for the update icon and the gear, in DIPs.
const NAV_RIGHT_RESERVE: f32 = 40.0;
/// Diameter of the gear's round button, in DIPs.
const GEAR_BUTTON_DIP: f32 = 20.0;

/// Centre of the status row's settings gear, in DIPs from the right edge.
pub(crate) const GEAR_RIGHT: f32 = 25.6;
/// Centre of the status row's pin, in DIPs from the right edge: left of the gear.
pub(crate) const PIN_RIGHT: f32 = 81.2;
/// The pin's centre while the battery indicator shows: left of the battery's label and icon.
pub(crate) const PIN_RIGHT_BATTERY: f32 = 57.0;
/// Left of the battery: while the update icon shows (it sits at `UPDATE_RIGHT`, where the pin would overlap it) and on
/// the Clipboard tray, whose own header icons fill the space right of the tabs.
pub(crate) const PIN_RIGHT_TRAY: f32 = 178.0;
/// Centre of the update icon, in DIPs from the right edge.
pub(crate) const UPDATE_RIGHT: f32 = 53.4;
/// Centre height of the status row's icons, in DIPs from the top.
pub(crate) const STATUS_TOP: f32 = 14.3;
/// Pointer target around a status icon, in DIPs: larger than the 16 DIP glyph so it is easy to hit.
const STATUS_TARGET: f32 = 24.0;

/// The pointer target of a status icon centred on `center_x`, as `(left, top, width, height)` in DIPs.
fn status_target(center_x: f32) -> (f32, f32, f32, f32) {
    let half = STATUS_TARGET / 2.0;
    (
        center_x - half,
        STATUS_TOP - half,
        STATUS_TARGET,
        STATUS_TARGET,
    )
}

/// Whether `(x, y)` lies within the pointer target of a status icon centred on `center_x`.
pub(crate) fn status_target_hit(x: f32, y: f32, center_x: f32) -> bool {
    let (left, top, width, height) = status_target(center_x);
    (left..=left + width).contains(&x) && (top..=top + height).contains(&y)
}

/// Centre of the expanded widget on the Media page, in DIPs from the notch's top-left.
const WIDGET_CENTER: (f32, f32) = (412.0, 84.3);
/// Side of the expanded widget's square.
const WIDGET_SIZE: f32 = 92.0;
/// The widget square, `(left, top, width, height)` in DIPs.
const WIDGET_SQUARE: (f32, f32, f32, f32) = (
    WIDGET_CENTER.0 - WIDGET_SIZE / 2.0,
    WIDGET_CENTER.1 - WIDGET_SIZE / 2.0,
    WIDGET_SIZE,
    WIDGET_SIZE,
);
/// The calendar card, `(left, top, width, height)` in DIPs: the month and the day strip (C# `CalendarWidget`).
const CALENDAR_CARD: (f32, f32, f32, f32) = (318.4, 52.3, 141.0, 64.0);
/// Centre of the month label on the Media page, in DIPs.
const MONTH_CENTER: (f32, f32) = (338.4, 84.2);
/// Left edge of the system monitor and AI usage stat, in DIPs: the calendar card's left edge plus the 2 DIP margin
/// of their grid (C# `Margin="2,0,0,0"`).
const STAT_COLUMN_LEFT: f32 = CALENDAR_CARD.0 + 2.0;
/// Width of the system monitor and AI usage stat column, in DIPs (C# `Grid Width="130"`).
const STAT_COLUMN_WIDTH: f32 = 130.0;
/// Pointer distance that cycles the expanded widget during a swipe (C# `WidgetDragSwitchThreshold`).
const WIDGET_SWIPE_DIP: f32 = 22.0;
/// Pointer distance under which a press on the widget is a tap (C# `WidgetTapThreshold`).
const WIDGET_TAP_DIP: f32 = 6.0;
/// The widget in the Media page's clock slot: the C# `ExpandedWidget` setting.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// The day strip (`calendar`, and any name C# does not know: `useCalendar`).
    Calendar,
    /// The analog clock (`clock`).
    Clock,
    /// The word clock (`wordclock`).
    WordClock,
    /// The digital clock (`digitalclock`).
    DigitalClock,
    /// The weather (`weather`).
    Weather,
    /// The system monitor (`sysmon`).
    SysMon,
    /// The AI usage stat (`aiusage`).
    AiUsage,
    /// No widget (`none`).
    Hidden,
}

impl Slot {
    fn of(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "clock" => Self::Clock,
            "wordclock" => Self::WordClock,
            "digitalclock" => Self::DigitalClock,
            "weather" => Self::Weather,
            "sysmon" => Self::SysMon,
            "aiusage" => Self::AiUsage,
            "none" => Self::Hidden,
            _ => Self::Calendar,
        }
    }

    /// The face the plain `clock` slot draws: it follows the Clock page style, while the slot itself
    /// stays `Clock` so a tap still opens the Timer page.
    fn clock_face(style: &str) -> Self {
        match style.to_ascii_lowercase().as_str() {
            "digital" => Self::DigitalClock,
            "wordclock" => Self::WordClock,
            _ => Self::Clock,
        }
    }

    /// The widget's box in DIPs, `(left, top, width, height)`; `None` when nothing is shown.
    fn area(self) -> Option<(f32, f32, f32, f32)> {
        match self {
            Self::Hidden => None,
            Self::Calendar => Some(CALENDAR_CARD),
            Self::SysMon | Self::AiUsage => Some((
                STAT_COLUMN_LEFT,
                WIDGET_CENTER.1 - WIDGET_SIZE / 2.0,
                STAT_COLUMN_WIDTH,
                WIDGET_SIZE,
            )),
            _ => {
                let half = WIDGET_SIZE / 2.0;
                Some((
                    WIDGET_CENTER.0 - half,
                    WIDGET_CENTER.1 - half,
                    WIDGET_SIZE,
                    WIDGET_SIZE,
                ))
            }
        }
    }

    /// Whether `(x, y)` (DIPs from the notch's top-left) is inside the widget.
    fn hit(self, x: f32, y: f32) -> bool {
        self.area().is_some_and(|(left, top, w, h)| {
            (left..=left + w).contains(&x) && (top..=top + h).contains(&y)
        })
    }
}

#[cfg(windows)]
/// A press on the expanded widget. A horizontal swipe of [`WIDGET_SWIPE_DIP`] cycles the widget (C#
/// `OnCalendarWidgetMouseMoveDrag`); a press that never leaves [`WIDGET_TAP_DIP`] is a click.
struct WidgetDrag {
    start: (f32, f32),
    moved: bool,
    switched: bool,
}

#[cfg(windows)]
impl Drag for WidgetDrag {
    fn update(&mut self, _shell: &Shell, x: f32, y: f32) -> bool {
        let (dx, dy) = (x - self.start.0, y - self.start.1);
        self.moved |= dx.abs() >= WIDGET_TAP_DIP || dy.abs() >= WIDGET_TAP_DIP;
        if self.switched || dx.abs() < WIDGET_SWIPE_DIP {
            return false;
        }
        cycle_expanded_widget(dx < 0.0);
        self.switched = true;
        true
    }

    fn clicked(&self) -> bool {
        !self.moved
    }
}

#[cfg(windows)]
/// The expanded widget's drag, when the press at `(x, y)` lands on the widget shown in `slot`.
fn widget_drag(slot: Slot, x: f32, y: f32) -> Option<Box<dyn Drag>> {
    if !slot.hit(x, y) {
        return None;
    }
    Some(Box::new(WidgetDrag {
        start: (x, y),
        moved: false,
        switched: false,
    }))
}

#[cfg(windows)]
/// Shell state that starts empty: the banner queue, the pointer and focus bookkeeping, and the page volume row.
#[derive(Default)]
struct Transient {
    /// Escape reached the shell and no page took it: the notch collapses.
    escape_collapse: Cell<bool>,
    /// What moves the folded pill's liquid edge this frame.
    pill_motion: Cell<crate::gfx::PillMotion>,
    /// The pointer in window pixels, which the pet's eyes follow.
    pet_pointer: Cell<(f32, f32)>,
    /// The Media page's volume row: the speaker's hover growth.
    media_volume: MediaVolume,
    /// The status row's hover tooltip.
    tooltip: Tooltip,
    /// The media track generation the Media page's volume row last synced at.
    media_track: Cell<u64>,
    banner_pending: Cell<Option<Step>>,
    banner_keyboard: Cell<Option<KeyboardRequest>>,
    banner_measure: OnceCell<banner_card::TextMeasure>,
    /// The Battery page's current page, turned by the wheel.
    battery_page: Cell<usize>,
    /// Snapshot only: labeled rows shown in place of the live batteries.
    battery_sample: RefCell<Option<Vec<battery_page::BatteryRow>>>,
}

/// The expanded notch: navigation bar, status area, the active page, and the transient surfaces.
///
/// Pointer, wheel and keyboard input reach the active page through the hooks below. `notch.rs` calls them
/// from the window procedure: presses and releases (`press_page`, `drag_start`, `drag_move`, `drag_end`),
/// the wheel (`wheel`), keys (`key`, `focus_lost`), and the periodic `tick`. The page's requests back to the
/// window (`take_keyboard`, `take_collapse`) are polled after each of those.
#[cfg(windows)]
pub struct Shell {
    /// The widget shown in the Media page's clock slot, from the `ExpandedWidget` setting.
    slot: Cell<Slot>,
    /// The face the `Clock` slot draws.
    clock_face: Cell<Slot>,
    timer_clock: RefCell<Box<dyn Widget>>,
    pub(super) audio: AudioPage,
    pub(super) timer: TimerPage,
    pub(super) clipboard: ClipboardPage,
    /// The Notes page: folders, notes, the editor and the reminder entry.
    pub(crate) notes: NotesPage,
    /// Reminders due and listed; polled from the clock tick.
    reminders: Reminders,
    /// Status chips in the folded pill (Steam, downloads, OBS, VPN).
    pill: PillStatus,
    media: MediaPage,
    /// The music visualizer of the compact pill, drawn while the notch is collapsed.
    visualizer: RefCell<Visualizer>,
    dynamic_island: Cell<bool>,
    /// The compact content stays up for a moment after the media stops.
    exit: RefCell<ExitDebounce>,
    compact_shown: Cell<bool>,
    /// Camera, privacy dot, battery, Bluetooth and weather.
    sensors: Sensors,
    /// The timer and computer-load rows of the folded pill, and their sampler.
    readout: PillReadout,
    bluetooth_pill: RefCell<BluetoothPill>,
    ai: AiUsageFeed,
    /// The Controls page: Wi-Fi, Bluetooth, theme, brightness, system metrics and power actions.
    controls: ControlsPage,
    /// The system monitor in the Media page's widget slot.
    sysmon: SystemMonitor,
    /// The AI usage stat in the Media page's widget slot, and the model it last drew.
    ai_stat: AiStatWidget,
    /// `ai_usage_compact`: the AI usage stat's compact layout.
    ai_compact: Cell<bool>,
    banners: RefCell<Banners>,
    notice: Cell<NoticeOptions>,
    greeting: RefCell<Option<Greeting>>,
    greeting_enabled: bool,
    language: String,
    frame_now: Cell<f64>,
    tabs: RefCell<Vec<NotchView>>,
    view: Cell<NotchView>,
    /// Whether the notch is expanded; the Clipboard page is visible only then and only on its tab.
    expanded: Cell<bool>,
    drag: RefCell<Option<Box<dyn Drag>>>,
    /// The tab strip's press, reorder and glide.
    nav: RefCell<nav::Reorder>,
    /// The tab cells `(left, width)` the strip last drew, which the pointer hits; empty until the first draw.
    nav_cells: RefCell<Vec<(f32, f32)>>,
    /// The media page's month label, rolling to its new text.
    media_month: FlowText,
    /// The compact volume HUD: the wheel over the collapsed pill steps the media session's volume.
    volume: VolumeHud,
    /// The calendar widget's day strip: its wheel and glide.
    calendar: CalendarStrip,
    /// The keyboard focus stop on the navigation bar: a tab index, or one past the last tab for the gear.
    focus: Cell<Option<usize>>,
    /// Shell state that starts empty; see [`Transient`].
    transient: Transient,
}

/// The view named by a settings/CLI key such as `Timer` or `aiusage`.
#[must_use]
pub fn view_for_key(key: &str) -> Option<NotchView> {
    match key.to_ascii_lowercase().as_str() {
        "media" => Some(NotchView::Media),
        "secondary" => Some(NotchView::Secondary),
        "timer" => Some(NotchView::Timer),
        "audiomixer" => Some(NotchView::AudioMixer),
        "camera" => Some(NotchView::Camera),
        "aiusage" => Some(NotchView::AiUsage),
        "notes" => Some(NotchView::Notes),
        "controls" => Some(NotchView::Controls),
        "battery" => Some(NotchView::Battery),
        _ => None,
    }
}

/// The key a tab is saved under in `NavTabOrder`: the C# `NotchView` name.
const fn key_for(view: NotchView) -> &'static str {
    match view {
        NotchView::Secondary => "Secondary",
        NotchView::Timer => "Timer",
        NotchView::AudioMixer => "AudioMixer",
        NotchView::Camera => "Camera",
        NotchView::AiUsage => "AiUsage",
        NotchView::Notes => "Notes",
        NotchView::Controls => "Controls",
        NotchView::Battery => "Battery",
        NotchView::Media | NotchView::Compact => "Media",
    }
}

/// Saves the tab order with `dragged` moved to `target`'s place (C# `PersistNavTabOrderFromUI`), unless the saved
/// order already matches.
pub(crate) fn persist_tab_order(dragged: NotchView, target: NotchView) {
    let cfg = crate::settings_ui::live::current();
    let order = resolve_full_nav_tab_order(Some(&cfg.nav_tab_order), Some(&NAV_TAB_KEYS));
    let saved = nav::moved_order(&order, key_for(dragged), key_for(target)).join(",");
    if saved.eq_ignore_ascii_case(&cfg.nav_tab_order) {
        return;
    }
    let mut next = (*cfg).clone();
    next.nav_tab_order = saved;
    crate::settings_ui::live::preview(&next);
    if let Err(e) = crate::settings_ui::live::apply() {
        crate::log::error("NAV", &e);
    }
}

/// Side of a nav or status icon in DIPs: the Phosphor 256 unit canvas, whose ink fills about 85% of it.
const NAV_ICON: f32 = 18.0;

/// Fills a Phosphor icon on its 256 unit canvas into `dest` (`left, top, width, height`).
#[cfg(windows)]
fn nav_glyph(cx: &DrawCx<'_>, path: &str, dest: (f32, f32, f32, f32), color: Color) -> Result<()> {
    let view = crate::icons::Viewbox {
        canvas: (256.0, 256.0),
        dest,
    };
    cx.icon_canvas(path, &view, color)
}

/// The ink of a tab icon: black on the active tab's white pill, dim otherwise.
fn tab_ink(active: bool) -> Color {
    if active { theme::PANEL } else { theme::INK_DIM }
}

/// The Phosphor path of the tab icon of `view`.
pub(crate) fn icon_for(view: NotchView) -> &'static str {
    match view {
        NotchView::Secondary => icon_data::NAV_TRAY,
        NotchView::Timer => icon_data::NAV_TIMER,
        NotchView::AudioMixer => icon_data::NAV_AUDIO,
        NotchView::Camera => icon_data::NAV_CAMERA,
        NotchView::AiUsage => icon_data::NAV_AI,
        NotchView::Notes => icon_data::NAV_NOTES,
        NotchView::Controls => icon_data::NAV_CONTROLS,
        NotchView::Battery => icon_data::NAV_BATTERY,
        NotchView::Media | NotchView::Compact => icon_data::NAV_HOME,
    }
}

/// Visible tabs in the user's order (`NavTabOrder` filtered by `VisibleNavTabs`).
fn tabs_from(order: &str, visible: &str) -> Vec<NotchView> {
    let visible = parse_unique_tokens(visible);
    resolve_full_nav_tab_order(Some(order), Some(&NAV_TAB_KEYS))
        .iter()
        .filter(|key| visible.iter().any(|v| v.eq_ignore_ascii_case(key)))
        .filter_map(|key| view_for_key(key))
        .collect()
}

/// Visible tabs in order; Media stays when nothing else is visible so the notch always has a page.
fn visible_tabs(order: &str, visible: &str) -> Vec<NotchView> {
    let mut tabs = tabs_from(order, visible);
    if tabs.is_empty() {
        tabs.push(NotchView::Media);
    }
    tabs
}

/// The Clipboard page over its history.
fn clipboard_page() -> ClipboardPage {
    ClipboardPage::new()
}

/// Expanded size `(width, height)` of the page for `view`, in DIPs, from the C# shell.
///
/// The media page is 154 DIPs tall in dynamic island mode and 147 otherwise (`MainWindow` `_expandedHeight`).
#[must_use]
pub fn page_size(view: NotchView, island: bool) -> (f64, f64) {
    match view {
        NotchView::Timer => (600.0, 376.0),
        NotchView::Controls => (600.0, controls_page::PAGE_HEIGHT),
        NotchView::Battery => battery_page::PAGE_SIZE,
        NotchView::AudioMixer => (620.0, 378.0),
        NotchView::Camera => (520.0, 328.0),
        NotchView::AiUsage => (480.0, 154.0),
        NotchView::Notes | NotchView::Secondary => (620.0, 302.0),
        NotchView::Media | NotchView::Compact => (480.0, if island { 154.0 } else { 147.0 }),
    }
}

/// Largest page size; the window is created this big so every page fits.
pub const MAX_PAGE_SIZE: (f64, f64) = (620.0, 378.0);

/// A visualizer on the settings' capture device, capped to the animation rate.
pub(crate) fn visualizer_for(cfg: &NotchSettings) -> Visualizer {
    configure_audio_device(&cfg.visualizer_audio_device_id);
    let mut visualizer = Visualizer::new();
    visualizer.set_target_fps(animation_rate(cfg));
    visualizer
}

/// The navigation tabs the settings show, in their saved order.
pub(crate) fn initial_tabs(cfg: &NotchSettings) -> Vec<NotchView> {
    visible_tabs(
        &cfg.nav_tab_order,
        &crate::settings_ui::live::visible_nav_tabs(cfg),
    )
}

/// The notification banner options from the settings.
fn notice_options(cfg: &NotchSettings) -> NoticeOptions {
    NoticeOptions {
        auto_dismiss: cfg.auto_dismiss_notifications,
        duration_ms: cfg.notification_duration,
        ..NoticeOptions::default()
    }
}

#[cfg(windows)]
impl Shell {
    /// Creates the shell from the settings. `timer_clock` is the Timer page's face; the Media page's widget follows
    /// the expanded widget setting.
    #[must_use]
    pub fn new(timer_clock: Box<dyn Widget>, cfg: &NotchSettings) -> Self {
        let tabs = initial_tabs(cfg);
        let shell = Self::with_tabs(timer_clock, cfg, tabs);
        shell.sync_battery_demand();
        shell
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the shell's constructor lists every part flat, one field per line"
    )]
    fn with_tabs(timer_clock: Box<dyn Widget>, cfg: &NotchSettings, tabs: Vec<NotchView>) -> Self {
        Self {
            slot: Cell::new(Slot::of(&cfg.expanded_widget)),
            clock_face: Cell::new(Slot::clock_face(&cfg.clock_page_style)),
            timer_clock: RefCell::new(timer_clock),
            sensors: Sensors::new(cfg),
            readout: PillReadout::default(),
            bluetooth_pill: RefCell::new(BluetoothPill::new()),
            audio: AudioPage::new(),
            timer: TimerPage::new(),
            clipboard: clipboard_page(),
            notes: NotesPage::new(),
            reminders: Reminders::open(),
            pill: PillStatus::start(cfg),
            media: MediaPage::new(MediaConfig::from_settings(cfg), cfg.enable_blur_effects),
            visualizer: RefCell::new(visualizer_for(cfg)),
            exit: RefCell::new(ExitDebounce::default()),
            compact_shown: Cell::new(false),
            dynamic_island: Cell::new(cfg.enable_dynamic_island_mode),
            ai: start_feeds(cfg),
            sysmon: SystemMonitor::new(),
            controls: ControlsPage::new(),
            ai_stat: AiStatWidget::new(),
            ai_compact: Cell::new(cfg.ai_usage_compact),
            banners: RefCell::new(Banners::default()),
            notice: Cell::new(notice_options(cfg)),
            greeting: RefCell::new(None),
            greeting_enabled: cfg.enable_hello_greeting,
            language: cfg.language.clone(),
            frame_now: Cell::new(0.0),
            view: Cell::new(tabs[0]),
            tabs: RefCell::new(tabs),
            expanded: Cell::new(false),
            drag: RefCell::new(None),
            nav: RefCell::new(nav::Reorder::new()),
            nav_cells: RefCell::new(Vec::new()),
            media_month: FlowText::default(),
            volume: VolumeHud::new(),
            calendar: CalendarStrip::new(),
            focus: Cell::new(None),
            transient: Transient::default(),
        }
    }

    /// Draws the compact media thumbnail and the visualizer, when the compact content shows.
    #[cfg(windows)]
    fn draw_compact(&self, cx: &DrawCx<'_>, area: D2D_RECT_F) -> Result<()> {
        if !self.update_compact() {
            return Ok(());
        }
        let place = compact_placement((area.bottom - area.top) / cx.scale);
        let at = |left: f32, top: f32| (area.left + left * cx.scale, area.top + top * cx.scale);
        self.media
            .draw_compact_thumb(cx, at(place.thumb_left, place.thumb_top))?;
        let origin = (
            area.right - place.viz_inset * cx.scale,
            area.top + place.viz_top * cx.scale,
        );
        let tint = self.media.wave_tint().unwrap_or(theme::WAVE);
        self.visualizer.borrow().draw(cx, origin, tint)
    }

    /// Loads the data the offscreen snapshot tool needs before its single frame. `timer` and `audio_menu`
    /// pick the state those pages draw (`--timer`, `--audio-menu` in `main.rs`).
    pub fn prepare_snapshot(&self, timer: Option<&str>, audio_menu: Option<&str>) {
        self.sensors
            .prepare_snapshot(self.view.get() == NotchView::Camera);
        match self.view.get() {
            NotchView::AudioMixer => self.audio.prepare_snapshot(audio_menu),
            NotchView::AiUsage => self.ai.refresh_now(),
            NotchView::Media => self.media.wait_ready(),
            NotchView::Timer => self.timer.prepare_snapshot(timer),
            NotchView::Secondary => self.clipboard.prepare_snapshot(),
            _ => {}
        }
    }

    fn measure(&self) -> &dyn Measure {
        self.transient
            .banner_measure
            .get_or_init(banner_card::TextMeasure::new)
    }

    /// Offscreen snapshot only: replaces live data with a labeled sample (see [`crate::debug_samples`]).
    pub fn debug_show_sample(&self, sample: Sample, geometry: Geometry) {
        match sample {
            Sample::Ai => self.ai.set_sample_model(debug_samples::ai_model()),
            Sample::Quota => {
                let card = debug_samples::quota_sample_card(geometry, self.measure());
                let _ = self.banners.borrow_mut().present(card, 0.0);
                self.frame_now.set(1_000.0);
            }
            Sample::Pocket => {
                self.view.set(NotchView::Secondary);
                self.clipboard.import_sample_files();
            }
            Sample::Battery | Sample::BatteryLast | Sample::BatteryFew => {
                let rows = if sample == Sample::BatteryFew {
                    battery_page::sample_few()
                } else {
                    battery_page::sample_rows()
                };
                *self.transient.battery_sample.borrow_mut() = Some(rows);
                self.view.set(NotchView::Battery);
                self.sync_battery_demand();
                if sample == Sample::BatteryLast {
                    let _ = self.wheel(0.0, 0.0, -120);
                }
            }
        }
    }

    /// The Battery page's rows: the snapshot sample when one is set, else the live batteries.
    fn battery_rows(&self) -> Vec<battery_page::BatteryRow> {
        self.transient
            .battery_sample
            .borrow()
            .clone()
            .unwrap_or_else(|| {
                battery_page::rows(
                    &self.sensors.system_battery_snapshot(),
                    &self.sensors.bluetooth_battery_devices(),
                    &self.sensors.wireless_devices(),
                )
            })
    }

    /// Outline `(width, height, radius)` in DIPs of the frame the snapshot tool draws: the banner when one is
    /// shown, else the current page.
    #[must_use]
    pub fn snapshot_outline(&self, page_radius: f64, island: bool) -> (f64, f64, f64) {
        let banners = self.banners.borrow();
        if let Some(view) = banners.visible(self.frame_now.get()) {
            let shape = view.card.shape;
            return (shape.width, shape.height, shape.radius);
        }
        let (width, height) = self.page_size_now(island);
        (width, height, page_radius)
    }

    /// The active view.
    #[must_use]
    pub fn view(&self) -> NotchView {
        self.view.get()
    }

    /// Shows `view` if it is one of the visible tabs. Leaving a page ends what it had open: the camera
    /// preview stops, a custom-time edit ends, a device menu closes and any drag is dropped.
    pub fn set_view(&self, view: NotchView) {
        if !self.tabs.borrow().contains(&view) {
            return;
        }
        if self.view.get() == NotchView::Camera && view != NotchView::Camera {
            self.sensors.camera.leave();
        }
        if self.view.get() == NotchView::Media && view != NotchView::Media {
            self.media.hidden();
        }
        if view == NotchView::Camera && self.view.get() != NotchView::Camera {
            self.sensors.camera.enter();
        }
        if self.view.get() == NotchView::Timer && view != NotchView::Timer {
            self.timer.focus_lost();
        }
        self.audio.close_menu();
        *self.drag.borrow_mut() = None;
        if self.view.get() == NotchView::Secondary && view != NotchView::Secondary {
            self.clipboard.focus_lost();
        }
        if self.view.get() == NotchView::Notes && view != NotchView::Notes {
            self.notes.leave();
        }
        self.view.set(view);
        self.sync_battery_demand();
        self.sync_clipboard_visibility();
        self.sync_lyrics_visibility();
        self.sync_media_volume();
    }

    /// Expanded size `(width, height)` of the active page in DIPs; the AI page grows with its quota rows.
    #[must_use]
    pub fn page_size_now(&self, island: bool) -> (f64, f64) {
        match self.view.get() {
            NotchView::AiUsage => {
                let model = self.ai.model();
                let (width, _) = page_size(NotchView::AiUsage, island);
                (
                    width,
                    ai_page::page_height(&model, local_time::now_dotnet_ticks()),
                )
            }
            NotchView::AudioMixer => {
                let (width, _) = page_size(NotchView::AudioMixer, island);
                (width, f64::from(self.audio.page_height()))
            }
            view => page_size(view, island),
        }
    }

    /// Records the frame time used for banner progress, hover and the greeting, before drawing.
    pub fn set_frame_time(&self, now_ms: f64) {
        self.frame_now.set(now_ms);
        self.clipboard.set_frame_time(now_ms);
    }

    /// Updates the screen-space origin (in DIPs) of the clipboard page's top-left corner.
    pub fn set_clipboard_origin(&self, origin: (f32, f32)) {
        self.clipboard.set_screen_origin(origin);
    }

    /// Applies the tab order, tab visibility, clock faces and device settings of `cfg` to the running shell.
    /// A hidden camera tab stops the camera at once (`StopCameraPreviewForViewExit`).
    #[allow(
        clippy::too_many_lines,
        reason = "one flat list of setting-to-service hand-offs"
    )]
    pub fn apply_settings(&self, cfg: &NotchSettings) {
        let tabs = visible_tabs(
            &cfg.nav_tab_order,
            &crate::settings_ui::live::visible_nav_tabs(cfg),
        );
        if !tabs.contains(&NotchView::Camera) {
            self.sensors.camera.close();
        }
        if !tabs.contains(&self.view.get()) {
            self.view.set(tabs[0]);
            self.sync_battery_demand();
        }
        *self.tabs.borrow_mut() = tabs;
        self.slot.set(Slot::of(&cfg.expanded_widget));
        self.clock_face.set(Slot::clock_face(&cfg.clock_page_style));
        self.ai_compact.set(cfg.ai_usage_compact);
        self.pill.sync(cfg);
        *self.timer_clock.borrow_mut() = super::clock_for_style(&cfg.clock_page_style, false);
        self.sensors.apply_settings(cfg);
        crate::agents::apply_settings(cfg);
        self.ai
            .apply_settings(cfg, &crate::settings_ui::live::baseline());
        notification_feed::set_enabled(cfg.show_system_notifications);
        self.notice.set(NoticeOptions {
            reduce_motion: self.notice.get().reduce_motion,
            ..notice_options(cfg)
        });
        self.media.set_blur_effects(cfg.enable_blur_effects);
        self.media
            .set_show_art_background(cfg.show_media_art_background);
        self.dynamic_island.set(cfg.enable_dynamic_island_mode);
        configure_audio_device(&cfg.visualizer_audio_device_id);
        self.visualizer
            .borrow_mut()
            .set_target_fps(animation_rate(cfg));
        self.media.configure(MediaConfig::from_settings(cfg));
    }

    /// The notch collapses: the camera stops, its held frame leaves with the page, and the Clipboard
    /// page hides (locking Private).
    pub fn on_collapsed(&self) {
        self.focus.set(None);
        self.sensors.camera.leave();
        self.media.hidden();
        self.timer.leave();
        self.calendar.reset(now_ms());
        self.expanded.set(false);
        self.sync_battery_demand();
        self.sync_clipboard_visibility();
        self.sync_lyrics_visibility();
    }

    /// The notch expands: the privacy dot hides, and a camera page shown again finishes its pending teardown.
    pub fn on_expanded(&self) {
        self.sensors.set_compact(false);
        self.sensors.cancel_glance();
        self.bluetooth_pill.borrow_mut().cancel_immediate();
        if self.view.get() == NotchView::Camera {
            self.sensors.camera.enter();
        }
        self.expanded.set(true);
        self.sync_battery_demand();
        self.volume.dismiss();
        self.sync_clipboard_visibility();
        self.sync_lyrics_visibility();
        self.sync_media_volume();
    }

    /// The Battery Hub's feeds run only while its page is shown on an expanded notch.
    fn sync_battery_demand(&self) {
        let shown = self.expanded.get() && self.view.get() == NotchView::Battery;
        self.sensors.set_battery_page(shown);
    }

    fn sync_clipboard_visibility(&self) {
        self.clipboard
            .set_visible(self.expanded.get() && self.view.get() == NotchView::Secondary);
    }

    /// The Media page is open: lyrics and subtitles may be fetched (C# `CanFetchSyncedText`).
    fn sync_lyrics_visibility(&self) {
        self.media
            .set_lyrics_visible(self.expanded.get() && self.view.get() == NotchView::Media);
    }

    /// Whether the notch rests collapsed with no animation running; the privacy dot shows only then.
    pub fn set_compact(&self, compact: bool) {
        self.sensors.set_compact(compact);
        self.pill.shelf().set_open(compact);
        let greeting = self.greeting_active(self.frame_now.get());
        self.sensors.set_can_glance(compact && !greeting);
    }

    /// Whether the collapsed notch must keep repainting: the privacy dot is shown or fading, or the camera runs.
    #[must_use]
    pub fn wants_frames(&self) -> bool {
        self.visualizer.borrow().wants_frames()
            || self.wants_smooth_frames()
            || self.pill_liquid_moving()
            || self.pill_snowing()
    }

    /// Sets what moves the folded pill's liquid edge in the next frame.
    pub fn set_pill_motion(&self, motion: crate::gfx::PillMotion) {
        self.transient.pill_motion.set(motion);
    }

    /// Sets the pointer (window pixels) the pet's eyes follow in the next frame.
    pub fn set_pet_pointer(&self, pointer: (f32, f32)) {
        self.transient.pet_pointer.set(pointer);
    }

    /// Whether the folded pet's eyes must move because the pointer (window pixels) is not where the last frame drew
    /// them; a resting pointer needs no frames.
    #[must_use]
    pub fn pet_gaze_stale(&self, pointer: (f32, f32)) -> bool {
        pointer != self.transient.pet_pointer.get()
            && !self.expanded.get()
            && !self.reduce_motion()
            && self.pill_content() == super::pill_width::PillContent::Pet
    }

    /// What the folded pill is showing now, which sets its width. Mirrors the order of `draw_collapsed`.
    #[must_use]
    pub fn pill_content(&self) -> super::pill_width::PillContent {
        use super::pill_width::PillContent;
        if let Some(sample) = debug_samples::pill_sample() {
            return sample;
        }
        if self.bluetooth_pill.borrow().is_visible() || self.sensors.glance_visible() {
            return PillContent::Charging;
        }
        if crate::recorder::elapsed().is_some() {
            return PillContent::Recording;
        }
        let resting = self.resting_content();
        if self.compact_shown.get() {
            let rings = resting == PillContent::Ai
                && crate::settings_ui::live::current().pill_ai_over_music;
            return if rings {
                PillContent::Ai
            } else {
                PillContent::Music
            };
        }
        resting
    }

    /// Whether the AI usage rings are on and at least one provider has a ring to show.
    fn ai_pill_on(&self, cfg: &vnotch_core::settings::model::NotchSettings) -> bool {
        cfg.pill_show_ai
            && cfg.enable_ai_usage_monitoring
            && !super::ai_stat_widget::pill_rings(&self.ai.model(), 0, false).is_empty()
    }

    /// The content of the folded pill when no glance, recording or music takes it over.
    fn resting_content(&self) -> super::pill_width::PillContent {
        use super::pill_width::PillContent;
        if self.timer_running() {
            return PillContent::Timer;
        }
        // A running download is transient, so it takes the pill over the permanent sensors row.
        if self.pill_download().is_some() {
            return PillContent::Download;
        }
        let cfg = crate::settings_ui::live::current();
        // The pet reshapes the pill and the garland fills it, so either one takes the place of the sensors row.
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
        if self.pill_shelf_count() > 0 {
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

    /// The charging row's readout: none while a recording or the music pill shows, else the battery's while powered.
    fn charge_row(&self, recording: bool) -> Option<super::idle_pill::Charge> {
        if recording || self.compact_shown.get() {
            return None;
        }
        super::idle_pill::charge_for(
            &self.sensors.battery_snapshot(),
            debug_samples::pill_sample(),
        )
    }

    /// Whether a recording or the music takes the folded pill, so the download card and the shelf count wait.
    fn pill_yields(&self) -> bool {
        crate::recorder::elapsed().is_some() || self.compact_shown.get()
    }

    /// The download the folded pill shows as its card, if one is in progress.
    fn pill_download(&self) -> Option<vnotch_core::pill_status::Transfer> {
        match debug_samples::pill_sample() {
            Some(super::pill_width::PillContent::Download) => Some(debug_samples::pill_transfer()),
            Some(_) => None,
            None if self.pill_yields() => None,
            None => self.pill.download(),
        }
    }

    /// The files on the shelf that the folded pill counts.
    fn pill_shelf_count(&self) -> usize {
        match debug_samples::pill_sample() {
            Some(super::pill_width::PillContent::Shelf) => debug_samples::PILL_SHELF_COUNT,
            Some(_) => 0,
            None if self.pill_yields() => 0,
            None => self.pill.shelf().count(),
        }
    }

    /// Draws the download card in the folded pill, with the pill line and the timer's completion over it.
    #[cfg(windows)]
    fn draw_download_pill(
        &self,
        cx: &DrawCx<'_>,
        area: D2D_RECT_F,
        transfer: &vnotch_core::pill_status::Transfer,
    ) -> Result<()> {
        crate::pill_status::draw_download(cx, area, transfer)?;
        self.draw_pill_line(cx, area)?;
        self.timer.draw_completion(cx, area)
    }

    /// Draws the shelf's count between the weather glyph and the clock, when files are on the shelf.
    #[cfg(windows)]
    fn draw_shelf_count(&self, cx: &DrawCx<'_>, area: D2D_RECT_F) -> Result<()> {
        match self.pill_shelf_count() {
            0 => Ok(()),
            count => crate::pill_status::draw_shelf(cx, area, count),
        }
    }

    /// The width the folded pill is heading to, in DIPs: the width of what it shows, grown or shrunk by how far
    /// the Width setting is from its default (never below the content's `shrink_floor`, where its layout would collide).
    #[must_use]
    pub fn pill_target_width(&self) -> f64 {
        use super::pill_width::PillContent;
        let cfg = crate::settings_ui::live::current();
        let content = self.pill_content();
        let mut base = if content == PillContent::Idle && !cfg.pill_show_weather {
            120.0
        } else {
            content.width_dip()
        };
        if content == PillContent::Pet {
            base += 2.0 * f64::from(super::pill_pet::clock_shift_dip(&cfg));
        }
        let (setting, default) = if cfg.enable_dynamic_island_mode {
            (cfg.dynamic_island_width, ISLAND_DEFAULT_SETTING_WIDTH)
        } else {
            (cfg.width, DEFAULT_PILL_SETTING_WIDTH)
        };
        pill_width_for_setting(base, f64::from(setting), default, content.shrink_floor())
    }

    /// Whether the folded pill's liquid edge drifts, so the collapsed notch keeps repainting.
    fn pill_liquid_moving(&self) -> bool {
        let cfg = crate::settings_ui::live::current();
        !self.expanded.get()
            && cfg.pill_animate
            && !self.reduce_motion()
            && !self.dynamic_island.get()
            && !crate::glass::is_glass_style(&cfg.notch_style)
    }

    /// Whether the folded pill snows, so the collapsed notch keeps repainting.
    fn pill_snowing(&self) -> bool {
        !self.expanded.get() && self.pill_content() == super::pill_width::PillContent::Garland
    }

    /// The outline the folded pill is drawn with now: the garland's capsule or the pet's body while the notch is
    /// folded and shows them, the notch otherwise.
    #[must_use]
    pub fn pill_look(&self) -> PillLook {
        let now = self.frame_now.get();
        if self.expanded.get()
            || self.banners.borrow().visible(now).is_some()
            || self
                .greeting
                .borrow()
                .as_ref()
                .is_some_and(|g| g.is_active(now))
        {
            return PillLook::Notch;
        }
        match self.pill_content() {
            super::pill_width::PillContent::Garland => PillLook::Garland,
            super::pill_width::PillContent::Pet => PillLook::Pet,
            _ => PillLook::Notch,
        }
    }

    /// Whether something other than the audio visualizer needs frames (a fade, the camera, a pill, a
    /// timer): these need the display's full rate, while the visualizer alone is paced by
    /// [`Shell::ambient_frame_ms`].
    #[must_use]
    pub fn wants_smooth_frames(&self) -> bool {
        self.sensors.wants_frames()
            || self.sensors.glance_visible()
            || crate::recorder::is_recording()
            || self
                .bluetooth_pill
                .borrow()
                .wants_frames(self.frame_now.get())
            || self.exit.borrow().is_armed()
            || self.volume.busy(self.frame_now.get())
            || self.timer.animating()
            || self.nav.borrow().animating(self.frame_now.get())
            || (self.expanded.get()
                && self.view.get() == NotchView::Media
                && self.calendar.animating(now_ms()))
            || (self.view.get() == NotchView::AudioMixer && self.audio.animating())
            || (self.expanded.get()
                && self.view.get() == NotchView::Secondary
                && self.clipboard.wants_frames())
            || self.transient.tooltip.pending()
            || self.transient.media_volume.animating(now_ms())
            || self.stat_busy(now_ms())
    }

    /// Milliseconds between frames while only the visualizer animates: about 60 fps with the notch
    /// open, about 30 fps collapsed, where the bars are a few pixels tall.
    #[must_use]
    pub fn ambient_frame_ms(&self) -> u32 {
        if self.expanded.get() { 16 } else { 33 }
    }

    /// Runs one banner step for the notch's state and returns what the notch must do with its outline.
    pub fn tick_banners(&self, now_ms: f64, gate: Gate, geometry: Geometry) -> Step {
        self.frame_now.set(now_ms);
        let mut options = self.notice.get();
        options.expanded_width = self.page_size_now(geometry.dynamic_island).0;
        self.banners.borrow_mut().set_options(options);
        let agent = crate::agents::front_card(&geometry);
        let notices = self.take_notices(gate, agent.is_some());
        let frame = Frame {
            now_ms,
            now_unix_sec: local_time::now_unix_sec(),
            gate,
            alerts: self.ai.take_alerts(),
            notices,
            agent,
            geometry,
            measure: self.measure(),
        };
        let step = self.banners.borrow_mut().step(frame);
        let step = self.transient.banner_pending.take().unwrap_or(step);
        let banner_active = self.banners.borrow().is_active();
        if banner_active {
            self.sensors.cancel_glance();
            self.bluetooth_pill.borrow_mut().cancel_immediate();
        } else {
            let flags = crate::bluetooth_feed::NotchFlags {
                visible: true,
                animating: !gate.can_present,
                expanded: !gate.can_present,
                music_expanded: self.expanded.get() && self.view.get() == NotchView::Media,
            };
            self.bluetooth_pill.borrow_mut().tick(now_ms, flags);
        }
        step
    }

    /// Whether a banner card is on screen.
    #[must_use]
    pub fn banner_open(&self) -> bool {
        self.banners.borrow().is_active()
    }

    /// The notices the banner takes this tick: system notifications, then capture results, then at most one due
    /// reminder. The banner shows only the last notice and a new one replaces the card on screen, so a reminder is
    /// fired only when the queue is empty, no card is showing, the notch rests and no agent card is up; otherwise it
    /// is neither marked shown nor chimed, stays due and comes on a later tick.
    fn take_notices(&self, gate: Gate, agent_card: bool) -> Vec<AppNotice> {
        let can_present = gate.can_present;
        let mut notices = notification_feed::take();
        if can_present {
            notices.extend(crate::capture::notice::take());
        }
        let free =
            can_present && !agent_card && notices.is_empty() && !self.banners.borrow().is_active();
        if free
            && crate::settings_ui::live::current().reminders_enabled
            && let Some(text) = self.reminders.poll_next(local_time::now_unix_sec())
        {
            reminders::chime();
            notices.push(reminders::notice(text));
        }
        notices
    }

    /// Whether a banner card is on screen and taking pointer input.
    #[must_use]
    pub fn banner_interactive(&self) -> bool {
        self.banners.borrow().is_interactive()
    }

    /// Whether a pointer press on the banner card is active.
    #[must_use]
    pub fn banner_pointer_down_active(&self) -> bool {
        self.banners.borrow().is_pointer_down()
    }

    /// Whether the banner card has active motions or a running dismiss timer.
    #[must_use]
    pub fn banner_animating(&self, now_ms: f64) -> bool {
        self.banners.borrow().animating(now_ms)
    }

    /// Drag offset of the whole notch while a banner card is dragged, in DIPs.
    #[must_use]
    pub fn banner_shell_offset(&self, now_ms: f64) -> (f64, f64) {
        self.banners.borrow().shell_offset(now_ms)
    }

    /// Pointer entered or left the banner card.
    pub fn banner_hover(&self, hovered: bool) {
        self.banners
            .borrow_mut()
            .set_hovered(hovered, self.frame_now.get());
    }

    /// Left press on the banner card at `point` (window DIPs). Returns whether the card took it.
    pub fn banner_pointer_down(&self, point: (f64, f64), now_ms: f64) -> bool {
        let mut banners = self.banners.borrow_mut();
        let pressed = banners.pointer_down(point, now_ms);
        if pressed && banners.is_app_interactive() {
            self.transient
                .banner_keyboard
                .set(Some(KeyboardRequest::Acquire));
        }
        pressed
    }

    /// Pointer movement while pressed on the banner card. Returns whether it moved.
    pub fn banner_pointer_move(&self, point: (f64, f64), now_ms: f64) -> bool {
        self.banners.borrow_mut().pointer_move(point, now_ms)
    }

    /// Release of a press on the banner card: dismisses or snaps back,
    #[must_use]
    pub fn banner_pointer_up(&self, point: (f64, f64), now_ms: f64) -> Step {
        let hit = self.banners.borrow().agent_hit(point);
        let step = self.banners.borrow_mut().pointer_up(point, now_ms);
        if let Some((id, action)) = hit {
            let answered = crate::agents::press(id, action);
            crate::notch::wake();
            return if answered {
                self.banners.borrow_mut().close_agent(now_ms)
            } else {
                step
            };
        }
        let activate = self.banners.borrow_mut().take_activation();
        if let Some(app_id) = activate {
            notification_feed::activate(app_id);
        }
        if let Some(action) = self.banners.borrow_mut().take_open() {
            crate::capture::actions::run(action);
        }
        step
    }

    /// Mouse capture was lost while pressing the banner card.
    pub fn banner_pointer_cancel(&self, now_ms: f64) {
        self.banners.borrow_mut().pointer_cancel(now_ms);
    }

    /// Right click on the banner card: dismisses it.
    #[must_use]
    pub fn banner_dismiss(&self, now_ms: f64) -> Step {
        self.banners.borrow_mut().dismiss(now_ms)
    }

    /// Immediately removes any banner card when expanding the notch.
    pub fn banner_cancel_immediate(&self) -> bool {
        self.banners.borrow_mut().cancel_immediate()
    }

    /// Starts the startup greeting when its setting is on. `collapsed` and `expanded` are the outlines it
    /// animates between.
    pub fn start_greeting(&self, now_ms: f64, collapsed: NotchSize, expanded: NotchSize) {
        if self.greeting_enabled {
            let greeting = Greeting::start(now_ms, &self.language, collapsed, expanded);
            *self.greeting.borrow_mut() = Some(greeting);
        }
    }

    /// Whether the greeting is still playing; the notch gates banners and pointer input on it.
    #[must_use]
    pub fn greeting_active(&self, now_ms: f64) -> bool {
        self.greeting
            .borrow()
            .as_ref()
            .is_some_and(|g| g.is_active(now_ms))
    }

    /// The outline the greeting imposes this frame, while it plays.
    #[must_use]
    pub fn greeting_outline(&self, now_ms: f64) -> Option<GreetingShape> {
        self.greeting
            .borrow()
            .as_ref()
            .and_then(|g| g.shape(now_ms))
    }

    /// Whether the greeting, or the privacy dot's fade back in after it, still needs repainting at `now_ms`.
    #[must_use]
    pub fn greeting_busy(&self, now_ms: f64) -> bool {
        self.greeting
            .borrow()
            .as_ref()
            .is_some_and(|g| g.is_restoring(now_ms))
    }

    /// Starts or stops the camera preview when its well is clicked; returns whether the well was hit.
    pub fn press_camera(&self, x: f32, y: f32) -> bool {
        self.view.get() == NotchView::Camera && self.sensors.camera.press(x, y)
    }

    /// Sends the transport command under `(x, y)` (DIPs from the notch's top-left) to the media session.
    ///
    /// Returns whether a transport button was hit.
    #[must_use]
    pub fn press_transport(&self, x: f32, y: f32) -> bool {
        self.view.get() == NotchView::Media && self.media.press_transport(x, y)
    }

    /// Starts a seek drag when the press at `(x, y)` lands on the media progress bar.
    ///
    /// Returns whether a drag started, so the window can capture the mouse until the release.
    pub fn press_down(&self, x: f32, y: f32) -> bool {
        self.view.get() == NotchView::Media && self.media.begin_drag(x, y)
    }

    /// Whether a press on the media progress bar is held.
    #[must_use]
    pub fn is_dragging(&self) -> bool {
        self.media.is_dragging()
    }

    /// Moves an active seek drag to `x` (DIPs from the notch's left edge).
    pub fn drag_to(&self, x: f32) {
        self.media.drag_to(x);
    }

    /// Ends a held press on the media bar at `(x, y)` (DIPs from the notch's top-left), seeking the media
    /// session there; returns whether a press was held.
    pub fn release_drag(&self, x: f32, y: f32) -> bool {
        self.media.end_drag(x, y)
    }

    /// Handles a click on the active page's controls at `(x, y)`. Returns whether the page used it.
    #[must_use]
    pub fn press_page(&self, x: f32, y: f32) -> bool {
        self.focus.set(None);
        match self.view.get() {
            NotchView::Timer => self.timer.click(x, y),
            NotchView::Controls => self.controls.press(x, y),
            NotchView::AudioMixer => self.audio.click(x, y),
            NotchView::Secondary => self.clipboard.click(x, y),
            NotchView::Media => self.media.press_art(x, y) || self.press_widget_tap(x, y),
            NotchView::AiUsage => self.press_ai(x, y),
            NotchView::Notes => self.notes.press(x, y, &self.reminders),
            _ => false,
        }
    }

    /// Runs the AI page action under `(x, y)` (DIPs from the notch's top-left): a refresh, or the settings hook.
    ///
    /// Returns whether an action was hit.
    fn press_ai(&self, x: f32, y: f32) -> bool {
        let model = self.ai.model();
        match ai_page::press(&model, local_time::now_dotnet_ticks(), x, y) {
            Some(AiAction::Refresh) => {
                self.ai.refresh();
                true
            }
            Some(AiAction::OpenSettings) => {
                app_settings::open_settings(app_settings::SECTION_AI_USAGE);
                true
            }
            None => false,
        }
    }

    /// Starts a drag if the press at `(x, y)` lands on a continuous control of the active page.
    /// Returns whether a drag started; the release then goes to [`Self::drag_end`].
    pub fn drag_start(&self, x: f32, y: f32) -> bool {
        self.focus.set(None);
        let drag = match self.view.get() {
            NotchView::Timer => self.timer.press_drag(x, y),
            NotchView::AudioMixer => self.audio.press_drag(x, y),
            NotchView::Controls => self.controls.press_drag(x, y),
            NotchView::Secondary => self.clipboard.press_drag(x, y),
            NotchView::Notes => self
                .notes
                .begin_drag(x, y)
                .then(|| Box::new(crate::notes::EditorDrag) as Box<dyn Drag>),
            NotchView::Media => {
                widget_drag(self.slot.get(), x, y).or_else(|| self.media_volume_press(x, y))
            }
            _ => None,
        };
        let Some(drag) = drag else {
            return false;
        };
        *self.drag.borrow_mut() = Some(drag);
        self.drag_move(x, y);
        true
    }

    /// Passes a pointer move to the active drag. Returns whether the screen needs a redraw.
    pub fn drag_move(&self, x: f32, y: f32) -> bool {
        let Some(mut drag) = self.drag.borrow_mut().take() else {
            return false;
        };
        let redraw = drag.update(self, x, y);
        *self.drag.borrow_mut() = Some(drag);
        redraw
    }

    /// Ends the active drag. Returns `None` when there was none (the release is a click), or whether
    /// the gesture never moved far enough to be a drag, so the release is a click too.
    pub fn drag_end(&self) -> Option<bool> {
        let seeking = self.media.cancel_press();
        let ended = self.drag.borrow_mut().take().map(|drag| drag.clicked());
        if seeking { Some(false) } else { ended }
    }

    /// Scrolls the active page by the wheel delta `raw` (120 per notch, positive = away from the user) at `(x, y)`.
    /// Returns whether anything moved.
    #[must_use]
    pub fn wheel(&self, x: f32, y: f32, raw: i32) -> bool {
        const WHEEL_DETENT: f32 = 120.0;
        match self.view.get() {
            NotchView::AudioMixer => self.audio.wheel(x, y, raw as f32 / WHEEL_DETENT),
            NotchView::Secondary => self.clipboard.wheel(x, y, raw as f32 / WHEEL_DETENT),
            NotchView::Notes => self.notes.wheel(x, y, raw as f32 / WHEEL_DETENT),
            NotchView::Media => {
                self.media_volume_wheel(x, y, raw) || self.calendar_wheel(x, y, raw)
            }
            NotchView::Battery => {
                let (page, rows) = (self.transient.battery_page.get(), self.battery_rows().len());
                let next = battery_page::wheel_page(page, rows, raw as f32);
                self.transient.battery_page.set(next);
                next != page
            }
            _ => false,
        }
    }

    /// The calendar widget's wheel: each detent moves the strip one day (C# `CalendarWidget_MouseWheel`).
    fn calendar_wheel(&self, x: f32, y: f32, raw: i32) -> bool {
        let slot = self.slot.get();
        slot == Slot::Calendar && slot.hit(x, y) && self.calendar.wheel(raw, now_ms())
    }

    /// A wheel notch over the collapsed pill steps the media session's volume and shows the HUD (C#
    /// `NotchWrapper_MouseWheel`). Ignored while the notch is open, or when hover expansion takes the wheel.
    /// Returns whether the HUD needs a frame.
    #[must_use]
    pub fn compact_wheel(&self, raw_delta: i32, now: f64) -> bool {
        if self.expanded.get() || crate::settings_ui::live::current().enable_hover_expand {
            return false;
        }
        let may_show = self.compact_shown.get()
            && !self.banner_open()
            && !self.greeting_active(self.frame_now.get());
        let source = self.media.session_source();
        self.volume.wheel(Wheel {
            raw: raw_delta,
            now,
            source: &source,
            may_show,
        })
    }

    /// Advances the volume HUD's timers, applies the session reads it has waited for, and syncs the Media page's
    /// volume row when the track changes. Called from the window's clock, also while collapsed. Returns whether a
    /// worker answer arrived, so the window repaints.
    pub fn volume_tick(&self, now: f64) -> bool {
        let source = self.media.session_source();
        let answered = self.volume.tick(now, &source);
        let generation = self.media.track_generation();
        if self.transient.media_track.replace(generation) != generation {
            self.sync_media_volume();
        }
        answered
    }

    /// A press on the collapsed pill ignores the volume wheel for a moment (C# `SuppressCompactVolumeWheelForClick`).
    pub fn suppress_compact_wheel(&self) {
        self.volume.suppress_wheel(now_ticks());
    }

    /// The collapsed pill grown into the volume HUD at `now`, as `(width, height, radius)` in DIPs. `None`
    /// when the HUD is gone.
    #[must_use]
    pub fn volume_outline(
        &self,
        now: f64,
        collapsed: (f64, f64, f64),
        island: bool,
    ) -> Option<(f64, f64, f64)> {
        let pill = Pill {
            width: collapsed.0,
            height: collapsed.1,
            radius: collapsed.2,
            island,
            blur: crate::settings_ui::live::current().enable_blur_effects,
        };
        self.volume.outline(now, pill)
    }

    /// Delivers a key to the Timer page's editor. Returns whether the editor took it.
    #[must_use]
    pub fn key(&self, key: Key) -> bool {
        if self.banner_key(key) {
            return true;
        }
        if self.focus.get().is_some() && self.focus_key(key) {
            return true;
        }
        let page = match self.view.get() {
            NotchView::Timer => self.timer.key(key),
            NotchView::Secondary => self.clipboard.key(key),
            NotchView::Notes => self.notes.key(key, &self.reminders),
            _ => false,
        };
        if !page && key == Key::Escape {
            self.transient.escape_collapse.set(true);
            return true;
        }
        page
    }

    /// Keyboard focus on a navigation tab or the gear: Left and Right move it, Enter and Space activate it.
    /// Returns whether the key was taken.
    fn focus_key(&self, key: Key) -> bool {
        let Some(stop) = self.focus.get() else {
            return false;
        };
        let last = self.tabs.borrow().len();
        match key {
            Key::Left => self.focus.set(Some(stop.saturating_sub(1))),
            Key::Right => self.focus.set(Some((stop + 1).min(last))),
            Key::Enter | Key::Char(' ') => self.activate_focus(stop),
            _ => return false,
        }
        true
    }

    /// Shows the navigation tab at `stop`, or opens the settings for the gear past the last tab (C# `SettingsButton`).
    fn activate_focus(&self, stop: usize) {
        if stop == self.tabs.borrow().len() {
            app_settings::open_settings("");
            return;
        }
        let view = self.tabs.borrow().get(stop).copied();
        if let Some(view) = view {
            self.set_view(view);
        }
    }

    /// Tab (`backwards`: Shift+Tab) moves the keyboard focus through the navigation tabs and the gear, wrapping at
    /// the ends. Returns whether the notch took it (C# keyboard traversal of the notch controls).
    #[must_use]
    pub fn tab_key(&self, backwards: bool) -> bool {
        if !self.expanded.get() {
            return false;
        }
        let count = self.tabs.borrow().len() + 1;
        let next = match (self.focus.get(), backwards) {
            (None, false) => 0,
            (None, true) => count - 1,
            (Some(stop), false) => (stop + 1) % count,
            (Some(stop), true) => (stop + count - 1) % count,
        };
        self.focus.set(Some(next));
        true
    }

    /// Puts the keyboard focus on the first navigation tab, as the tray's Expand does (C# `FocusNotchForKeyboard`).
    pub fn focus_for_keyboard(&self) {
        self.focus.set(Some(0));
    }

    /// The notch lost focus (another window was activated, or it collapsed): end any edit.
    pub fn focus_lost(&self) {
        self.focus.set(None);
        self.timer.focus_lost();
        self.clipboard.focus_lost();
        self.notes.focus_lost();
    }

    /// Whether reduced motion is on: the battery saver, which C# maps to `AnimationConfig.ReduceMotion`.
    #[must_use]
    pub fn reduce_motion(&self) -> bool {
        self.sensors.battery_saver()
    }

    /// Advances time-based state: the countdown and its completion. Called from the notch's timer, also
    /// while collapsed. Returns whether the Media page's widget slot has new values to draw.
    pub fn tick(&self) -> bool {
        self.timer.tick(now_ticks());
        self.sensors.tick();
        let mut notice = self.notice.get();
        let saver = self.reduce_motion();
        if notice.reduce_motion != saver {
            notice.reduce_motion = saver;
            self.notice.set(notice);
        }
        self.sync_clipboard_visibility();
        self.clipboard.tick();
        self.notes.tick();
        let mut visualizer = self.visualizer.borrow_mut();
        visualizer.set_buffering(self.media.is_seeking());
        visualizer.tick();
        let stat = self.stat_tick();
        let agents = crate::agents::take_changed();
        let chips = self.pill.take_changed() | self.pill.counting();
        let controls = self
            .controls
            .tick(self.expanded.get() && self.view.get() == NotchView::Controls);
        let content = self.pill_content();
        let ai = content == super::pill_width::PillContent::Ai;
        let readout = self.readout.tick(content)
            || self.readout.ai_edge(ai)
            || (ai && self.readout.ai_changed(&self.ai.model()));
        self.idle_clock_due() || stat || agents || chips || controls || readout
    }

    /// Whether the notch is folded (it shows the clock) and the minute turned since it was drawn.
    fn idle_clock_due(&self) -> bool {
        // The notch is a single instance, so one process-wide stamp is enough.
        static LAST_TICK: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
        if self.expanded.get() {
            return false;
        }
        let unit = if crate::settings_ui::live::current().pill_clock_seconds {
            1
        } else {
            60
        };
        let tick = local_time::now_unix_sec() / unit;
        LAST_TICK.swap(tick, std::sync::atomic::Ordering::Relaxed) != tick
    }

    /// Whether the clock takes the music layout: music shows and no recording does.
    fn music_clock(&self) -> bool {
        self.compact_shown.get() && crate::recorder::elapsed().is_none()
    }

    /// The folded pill's clock. While music plays it sits left of centre with the weather beside it (Island's music
    /// layout); otherwise it is centred.
    #[cfg(windows)]
    fn draw_clock(
        &self,
        (cx, area): (&DrawCx<'_>, D2D_RECT_F),
        time: &LocalTime,
        charge: Option<&super::idle_pill::Charge>,
    ) -> Result<()> {
        if !self.music_clock() {
            return Self::draw_idle_clock(cx, area, time, charge);
        }
        let cfg = crate::settings_ui::live::current();
        Self::draw_idle_clock(
            cx,
            super::music_pill::shift_x(area, super::music_pill::CLOCK_DX_DIP * cx.scale),
            time,
            None,
        )?;
        if cfg.pill_show_weather && self.pill.chips().is_empty() {
            self.sensors.draw_music_weather(cx, area)?;
        }
        Ok(())
    }

    /// The folded pill's resting content: the time, centred (Island's folded pill).
    #[cfg(windows)]
    pub(super) fn draw_idle_clock(
        cx: &DrawCx<'_>,
        area: D2D_RECT_F,
        time: &LocalTime,
        charge: Option<&super::idle_pill::Charge>,
    ) -> Result<()> {
        super::idle_pill::draw_clock(cx, area, &pill_readout::clock_text(time), charge)
    }

    /// Whether the expanded notch shows the Media page, whose widget slot is drawn.
    fn widget_on_screen(&self) -> bool {
        self.expanded.get() && self.view.get() == NotchView::Media
    }

    /// Samples the system monitor and checks the AI usage model while the widget slot shows them; returns whether
    /// either changed.
    fn stat_tick(&self) -> bool {
        let on_screen = self.widget_on_screen();
        let slot = self.slot.get();
        let reduce_motion = self.reduce_motion();
        let sysmon_shown = on_screen && slot == Slot::SysMon;
        let sysmon = self.sysmon.tick(Presence {
            shown: sysmon_shown,
            reduce_motion,
        });
        let ai_shown = on_screen && slot == Slot::AiUsage;
        let revealed = self.ai_stat.set_shown(
            Presence {
                shown: ai_shown,
                reduce_motion,
            },
            now_ms(),
        );
        let ai = ai_shown && self.ai_stat.changed(&self.ai.model());
        sysmon || ai || revealed
    }

    /// Whether the widget slot's system monitor or AI usage stat is still moving at `now` (ms).
    fn stat_busy(&self, now: f64) -> bool {
        self.widget_on_screen() && (self.sysmon.busy(now) || self.ai_stat.busy(now))
    }

    /// Takes the keyboard change the page asked for since the last call.
    #[must_use]
    pub fn take_keyboard(&self) -> Option<KeyboardRequest> {
        self.timer
            .take_keyboard()
            .or_else(|| self.clipboard.take_keyboard())
            .or_else(|| self.notes.take_keyboard())
            .or_else(|| self.transient.banner_keyboard.take())
    }

    /// Keys while a system notification card is up (C# `AppNotificationBanner_KeyDown`): Escape dismisses; Enter or
    /// Space activates the app and dismisses. The resulting outline step is applied on the next tick.
    fn banner_key(&self, key: Key) -> bool {
        let now = self.frame_now.get();
        let mut banners = self.banners.borrow_mut();
        if !banners.is_app_interactive() {
            return false;
        }
        let step = match key {
            Key::Escape => banners.dismiss(now),
            Key::Enter | Key::Char(' ') => banners.activate_and_dismiss(now),
            _ => return false,
        };
        if let Some(app_id) = banners.take_activation() {
            notification_feed::activate(app_id);
        }
        self.transient.banner_pending.set(Some(step));
        true
    }

    /// Updates the collapsed pill shape used by the timer completion overlay.
    pub fn set_pill_shape(&self, shape: PillShape) {
        self.timer.set_pill_shape(shape);
    }

    /// Whether the timer completion overlay is currently visible on the collapsed pill.
    #[must_use]
    pub fn completion_visual_active(&self) -> bool {
        self.timer.completion_visual_active()
    }

    /// Whether a countdown timer is running (C# `_isCountdownRunning`).
    #[must_use]
    pub fn timer_running(&self) -> bool {
        self.timer.is_running()
    }

    /// Dismisses the timer completion overlay immediately (when the notch opens another way).
    pub fn dismiss_completion(&self) {
        self.timer.dismiss_completion();
    }

    /// Handles a click on the collapsed pill when the completion overlay is visible.
    #[must_use]
    pub fn click_completion(&self, x: f32, y: f32, size: (f32, f32)) -> CompletionClick {
        self.timer.click_completion(x, y, size)
    }

    /// Whether the page asked the notch to collapse since the last call.
    #[must_use]
    pub fn take_collapse(&self) -> bool {
        self.timer.take_collapse()
            || self.clipboard.take_collapse()
            || self.transient.escape_collapse.take()
    }

    /// Right-click on the Media page's album art toggles session pinning.
    pub fn right_click_media(&self, x: f32, y: f32) -> bool {
        self.view.get() == NotchView::Media && self.media.right_click(x, y)
    }

    /// Hover over `(x, y)` on the active page and on the status row's controls; returns whether a hovered item or
    /// the tooltip changed.
    pub fn hover_page(&self, x: f32, y: f32) -> bool {
        let width = page_size(self.view.get(), false).0 as f32;
        let tip = self.transient.tooltip.hover(self.status_tip(x, y, width));
        let page = match self.view.get() {
            NotchView::Secondary => self.clipboard.hover(x, y),
            NotchView::Media => {
                let media = self.media.hover(x, y);
                let volume = self.transient.media_volume.hover(x, y, now_ms());
                media || volume
            }
            NotchView::AudioMixer => self.audio.hover(x, y),
            NotchView::Timer => self.timer.hover(x, y),
            NotchView::Controls => self.controls.hover(x, y),
            _ => false,
        };
        tip || page
    }

    /// Hover over `(x, y)` on the collapsed pill; returns whether a completion button changed.
    pub fn hover_pill(&self, x: f32, y: f32, size: (f32, f32)) -> bool {
        self.timer.hover_completion(x, y, size)
    }

    /// The mouse went down on the collapsed pill; returns whether a completion button was pressed.
    pub fn press_pill(&self, x: f32, y: f32, size: (f32, f32)) -> bool {
        self.timer.press_completion(x, y, size) || recording_glance::stop_hit(x, y, size)
    }

    /// A click on the collapsed pill's Stop button ends the screen recording; returns whether it was on it.
    pub fn click_recording(x: f32, y: f32, size: (f32, f32)) -> bool {
        recording_glance::click_stop(x, y, size)
    }

    /// The pointer left the notch; returns whether a hovered item, the speaker's growth or the tooltip was cleared.
    pub fn pointer_left(&self) -> bool {
        let now = now_ms();
        let cleared = [
            self.media.leave(),
            self.clipboard.leave(),
            self.audio.leave(),
            self.timer.leave(),
            self.transient.media_volume.leave(now),
            self.transient.tooltip.hover(None),
        ];
        cleared.contains(&true)
    }

    /// The system clipboard changed; the capture worker decides whether to store it.
    pub fn clipboard_changed(&self) {
        self.clipboard.feed().clipboard_changed();
    }

    /// The OLE drop target the notch window registers for file drops onto the Clipboard page.
    #[must_use]
    pub fn drop_sink(&self) -> crate::clipboard_drop::DropSink {
        self.clipboard
            .feed()
            .drop_sink(std::sync::Arc::clone(self.pill.shelf()))
    }

    /// The tab under `(x, y)` in DIPs from the notch's top-left.
    pub fn tab_at(&self, x: f32, y: f32) -> Option<NotchView> {
        let index = nav::cell_hit(&self.tab_cells(), x, y)?;
        self.tabs.borrow().get(index).copied()
    }

    /// The tab cells `(left, width)` the strip drew last, or the plain layout before the first draw.
    fn tab_cells(&self) -> Vec<(f32, f32)> {
        let count = self.tabs.borrow().len();
        let cells = self.nav_cells.borrow();
        if cells.len() == count {
            cells.clone()
        } else {
            nav::uniform_cells(count)
        }
    }

    /// The pointer target of tab `index` as `(left, top, width, height)` in DIPs, or `None` past the last tab.
    #[must_use]
    pub fn tab_rect(&self, index: usize) -> Option<(f32, f32, f32, f32)> {
        let (left, width) = *self.tab_cells().get(index)?;
        Some((left, nav::TOP, width, nav::SLOT))
    }

    /// A press on the tab strip at `(x, y)`; returns whether a tab was pressed (C# `NavIcon_PreviewMouseLeftButtonDown`).
    #[must_use]
    pub fn nav_press(&self, x: f32, y: f32, now: f64) -> bool {
        self.focus.set(None);
        let Some(index) = nav::cell_hit(&self.tab_cells(), x, y) else {
            return false;
        };
        self.nav.borrow_mut().press(index, x, now);
        true
    }

    /// Whether a tab press is held, so the window routes pointer moves and the release to the strip.
    #[must_use]
    pub fn nav_pressed(&self) -> bool {
        self.nav.borrow().pressed()
    }

    /// The pointer at `x` while a tab is held: the tab follows it and the others glide out of its way. Returns
    /// whether the strip changed.
    pub fn nav_move(&self, x: f32, now: f64) -> bool {
        let count = self.tabs.borrow().len();
        self.nav.borrow_mut().move_to(x, now, count)
    }

    /// Ends a tab press. A reorder moves the tab and saves the order; returns whether the press was a reorder,
    /// which makes it not a click.
    pub fn nav_release(&self, now: f64) -> bool {
        let count = self.tabs.borrow().len();
        let released = self.nav.borrow_mut().release(now, count);
        let Some((from, to)) = released else {
            return false;
        };
        self.move_tab(from, to);
        true
    }

    /// Moves the tab in slot `from` to slot `to`, then saves the full tab order (C# `CommitFinalTabOrder`).
    fn move_tab(&self, from: usize, to: usize) {
        let (dragged, target) = {
            let mut tabs = self.tabs.borrow_mut();
            if from >= tabs.len() || to >= tabs.len() {
                return;
            }
            let (dragged, target) = (tabs[from], tabs[to]);
            let view = tabs.remove(from);
            tabs.insert(to, view);
            (dragged, target)
        };
        persist_tab_order(dragged, target);
    }

    /// Whether `(x, y)` (DIPs from the notch's top-left) is on the settings gear of a page `width` DIPs
    /// wide. The gear is drawn on every expanded page, never on the collapsed pill.
    #[must_use]
    pub fn gear_hit(&self, x: f32, y: f32, width: f32) -> bool {
        self.view.get() != NotchView::Compact && status_target_hit(x, y, width - GEAR_RIGHT)
    }

    /// Whether `(x, y)` is on the notch pin, drawn left of the gear on every expanded page.
    #[must_use]
    pub fn pin_hit(&self, x: f32, y: f32, width: f32) -> bool {
        self.view.get() != NotchView::Compact && status_target_hit(x, y, width - self.pin_right())
    }

    /// Whether `(x, y)` is on the update icon, which the Media and AI usage pages draw while an update is
    /// on offer.
    #[must_use]
    pub fn update_hit(&self, x: f32, y: f32, width: f32) -> bool {
        self.update_shown() && status_target_hit(x, y, width - UPDATE_RIGHT)
    }

    /// Whether the update icon is drawn: the Media and AI usage pages show it while an update is on offer.
    #[must_use]
    pub fn update_shown(&self) -> bool {
        matches!(self.view.get(), NotchView::Media | NotchView::AiUsage) && update_offered()
    }

    /// The update icon's pointer target on a page `width` DIPs wide, as `(left, top, width, height)`.
    #[must_use]
    pub fn update_rect(width: f32) -> (f32, f32, f32, f32) {
        status_target(width - UPDATE_RIGHT)
    }

    /// The settings gear's pointer target on a page `width` DIPs wide, as `(left, top, width, height)`.
    #[must_use]
    pub fn gear_rect(width: f32) -> (f32, f32, f32, f32) {
        status_target(width - GEAR_RIGHT)
    }

    /// The Media page's previous, play/pause and next pointer targets, while the Media page is open.
    #[must_use]
    pub fn transport_rects(&self) -> Option<[(f32, f32, f32, f32); 3]> {
        (self.view.get() == NotchView::Media).then(super::media_transport::Transport::rects)
    }

    /// The visible tabs in navigation order.
    #[must_use]
    pub fn tab_views(&self) -> Vec<NotchView> {
        self.tabs.borrow().clone()
    }

    /// The keyboard focus stop: a tab index, or the tab count for the gear.
    #[must_use]
    pub fn focus_stop(&self) -> Option<usize> {
        self.focus.get()
    }

    /// Moves the keyboard focus to stop `stop` (a tab index, or the tab count for the gear), as Tab does.
    pub fn set_focus_stop(&self, stop: usize) {
        if stop <= self.tabs.borrow().len() {
            self.focus.set(Some(stop));
        }
    }

    /// Whether `(x, y)` is on the artwork of the compact content of a collapsed notch `size` DIPs big.
    #[must_use]
    pub fn compact_thumb_at(&self, x: f32, y: f32, size: (f32, f32)) -> bool {
        if !self.compact_shown.get() {
            return false;
        }
        let place = compact_placement(size.1);
        (place.thumb_left..=place.thumb_left + THUMB_SIZE).contains(&x)
            && (place.thumb_top..=place.thumb_top + THUMB_SIZE).contains(&y)
    }

    /// Whether the media session is playing, as the compact artwork shows it.
    #[must_use]
    pub fn media_playing(&self) -> bool {
        // Snapshot samples other than Music never show the live media (see `update_compact`).
        if debug_samples::pill_sample().is_some_and(|s| s != super::pill_width::PillContent::Music)
        {
            return false;
        }
        self.media.compact_state().1
    }

    /// Plays or pauses the media session (the middle click on the notch).
    pub fn toggle_media_play_pause(&self) {
        self.media.toggle_play_pause();
    }

    /// A tap on the widget (C# `OnCalendarWidgetMouseLeftButtonUp`): the clock opens the Timer page, the weather
    /// opens its settings or retries a missing forecast, the AI usage opens its page. A tap nothing answers returns
    /// false, and the notch collapses.
    fn press_widget_tap(&self, x: f32, y: f32) -> bool {
        let slot = self.slot.get();
        if !slot.hit(x, y) {
            return false;
        }
        match slot {
            Slot::Clock => {
                self.set_view(NotchView::Timer);
                true
            }
            Slot::Weather => self.tap_weather(),
            Slot::AiUsage => self.tap_ai_usage(),
            _ => false,
        }
    }

    /// C# `ClockWidgetPresenter` weather tap: with weather off, local-only or offline it opens the settings; otherwise
    /// it retries a missing forecast. Returns false when neither applies, so the tap collapses the notch.
    fn tap_weather(&self) -> bool {
        let cfg = live::current();
        if !cfg.enable_weather || cfg.enable_local_only_mode || !cfg.allow_online_weather {
            app_settings::open_settings(if cfg.enable_weather {
                "privacy"
            } else {
                "system"
            });
            return true;
        }
        self.sensors.retry_weather()
    }

    /// C# `OnAiUsageOpenDetailsRequested`: opens the AI usage settings when monitoring or both providers are off,
    /// otherwise the AI usage page.
    fn tap_ai_usage(&self) -> bool {
        let cfg = live::current();
        if !cfg.enable_ai_usage_monitoring
            || (!cfg.ai_usage_show_codex && !cfg.ai_usage_show_claude)
        {
            app_settings::open_settings(app_settings::SECTION_AI_USAGE);
        } else {
            self.set_view(NotchView::AiUsage);
        }
        true
    }
}

/// Moves the expanded widget one step along the C# order and saves it (C# `CycleExpandedWidget`).
pub(crate) fn cycle_expanded_widget(forward: bool) {
    const ORDER: [&str; 7] = [
        "calendar",
        "clock",
        "wordclock",
        "digitalclock",
        "weather",
        "sysmon",
        "aiusage",
    ];
    let mut next = (*live::current()).clone();
    let len = ORDER.len();
    let current = ORDER
        .iter()
        .position(|w| w.eq_ignore_ascii_case(&next.expanded_widget))
        .unwrap_or(0);
    let index = if forward {
        (current + 1) % len
    } else {
        (current + len - 1) % len
    };
    ORDER[index].clone_into(&mut next.expanded_widget);
    live::preview(&next);
    if let Err(e) = live::apply() {
        crate::log::error("WIDGET", &e);
    }
}

pub(crate) struct NotchSpace {
    left: f32,
    scale: f32,
    pub(crate) width: f32,
    height: f32,
}

impl NotchSpace {
    pub(crate) const fn for_popup(scale: f32, width: f32, height: f32) -> Self {
        Self {
            left: 0.0,
            scale,
            width,
            height,
        }
    }

    pub(crate) fn x(&self, dip: f32) -> f32 {
        self.left + dip * self.scale
    }

    pub(crate) fn y(&self, dip: f32) -> f32 {
        dip * self.scale
    }

    pub(crate) fn height(&self) -> f32 {
        self.height
    }

    pub(crate) fn rect(&self, left_top: (f32, f32), size: (f32, f32)) -> (f32, f32, f32, f32) {
        (
            self.x(left_top.0),
            self.y(left_top.1),
            size.0 * self.scale,
            size.1 * self.scale,
        )
    }

    pub(crate) fn centered(&self, center: (f32, f32), size: (f32, f32)) -> (f32, f32, f32, f32) {
        self.rect((center.0 - size.0 / 2.0, center.1 - size.1 / 2.0), size)
    }
}

#[cfg(windows)]
pub(super) fn text<'a>(text: &'a str, size_dip: f32, color: Color, cx: &DrawCx<'_>) -> FitText<'a> {
    FitText {
        text,
        size: size_dip * cx.scale,
        line_height: size_dip * 1.3 * cx.scale,
        weight: Weight::Bold,
        color,
        centered: false,
    }
}

#[cfg(windows)]
impl Shell {
    /// The keyboard focus ring around a navigation tab, or around the gear past the last tab (C# WPF focus visual).
    #[cfg(windows)]
    fn draw_focus_ring(&self, cx: &DrawCx<'_>, space: &NotchSpace, stop: usize) -> Result<()> {
        let (ring, radius) = if let Some((left, top, width, height)) = self.tab_rect(stop) {
            (
                space.rect((left - 2.0, top - 2.0), (width + 4.0, height + 4.0)),
                f32::midpoint(height, 4.0) * cx.scale,
            )
        } else {
            let size = GEAR_BUTTON_DIP + 4.0;
            let ring = space.centered((space.width - GEAR_RIGHT, STATUS_TOP), (size, size));
            (ring, size / 2.0 * cx.scale)
        };
        super::battery_status::stroke_rounded_rect(cx, ring, radius, (1.5 * cx.scale, FOCUS_RING))
    }

    /// The thin line inside the folded pill's liquid bottom edge: dark grey at rest, inked by the artwork while music
    /// plays (the edge carries the ripple).
    #[cfg(windows)]
    fn draw_pill_line(&self, cx: &DrawCx<'_>, area: D2D_RECT_F) -> Result<()> {
        let cfg = crate::settings_ui::live::current();
        if !cfg.pill_show_line || self.pill_content() == super::pill_width::PillContent::Pet {
            return Ok(());
        }
        // A forced sample draws its own kind: only the music sample rides on the playing media.
        let playing = match debug_samples::pill_sample() {
            Some(sample) => sample == super::pill_width::PillContent::Music,
            None => self.music_playing(),
        };
        let tint = playing.then(|| self.media.wave_tint()).flatten();
        let height = area.bottom - area.top;
        let motion = crate::gfx::PillMotion {
            ripple: self.pill_ripple(self.frame_now.get()),
            ..self.transient.pill_motion.get()
        };
        let line = PillLine {
            edge: crate::gfx::PillEdge {
                left: area.left,
                width: area.right - area.left,
                radius: cfg.pill_radius_percent as f32 / 100.0 * height,
                scale: cx.scale,
                motion,
            },
            bottom: area.bottom,
            color: tint.map_or(
                if playing {
                    theme::WAVE
                } else {
                    theme::PILL_LINE
                },
                super::music_pill::edge_ink,
            ),
        };
        effects::pill_line(cx, &line)
    }

    /// Whether music plays in the folded pill: the live session, or the snapshot's Music sample.
    fn music_playing(&self) -> bool {
        debug_samples::pill_sample() == Some(super::pill_width::PillContent::Music)
            || self.media_playing()
    }

    /// The phase of the music ripple on the folded pill's edge at `now_ms`; `None` unless music plays.
    #[must_use]
    pub fn pill_ripple(&self, now_ms: f64) -> Option<f32> {
        if debug_samples::pill_sample() == Some(super::pill_width::PillContent::Music) {
            return Some(super::music_pill::SAMPLE_RIPPLE_PHASE);
        }
        (self.compact_shown.get() && self.media_playing())
            .then(|| super::music_pill::ripple_phase(now_ms))
    }

    /// The tab strip, then the focus ring of the focused tab or the gear.
    #[cfg(windows)]
    fn draw_nav(&self, cx: &DrawCx<'_>, space: &NotchSpace) -> Result<()> {
        self.draw_tabs(cx, space)?;
        let stop = self.focus.get();
        match stop {
            Some(stop) => self.draw_focus_ring(cx, space, stop),
            None => Ok(()),
        }
    }

    /// The tab icons, the active tab's pill with its label when the label fits, and the cells the pointer hits. A tab
    /// that is pressed or gliding shows the plain layout, so the reorder keeps its fixed slots.
    #[cfg(windows)]
    fn draw_tabs(&self, cx: &DrawCx<'_>, space: &NotchSpace) -> Result<()> {
        let now = self.frame_now.get();
        let active = self.view.get();
        let reorder = self.nav.borrow();
        let plain = reorder.dragging() || reorder.animating(now);
        let tabs = self.tabs.borrow();
        let mut cells = self.nav_cells.borrow_mut();
        cells.clear();
        let limit = space.width - NAV_RIGHT_RESERVE;
        let mut left = nav::LEFT;
        for (i, tab) in tabs.iter().enumerate() {
            let is_active = *tab == active;
            let (label, width) = tab_label(cx, *tab, is_active && !plain, (left, limit))?;
            if is_active {
                fill_tab_pill(cx, space, left, width)?;
            }
            let (dx, dy, scale) = reorder.visual(i, now);
            let center = (
                left + nav::SLOT / 2.0 + dx as f32,
                nav::TOP + nav::SLOT / 2.0 + dy as f32,
            );
            let size = NAV_ICON * scale as f32;
            let color = tab_ink(is_active);
            nav_glyph(
                cx,
                icon_for(*tab),
                space.centered(center, (size, size)),
                color,
            )?;
            if let Some(name) = &label {
                draw_tab_label(cx, space, left, name)?;
            }
            cells.push((left, width));
            left += width + nav::GAP;
        }
        Ok(())
    }

    #[cfg(windows)]
    fn draw_status(&self, cx: &DrawCx<'_>, space: &NotchSpace, view: NotchView) -> Result<()> {
        let from_right = |dip: f32| space.width - dip;
        if self.sensors.show_battery() && view != NotchView::AiUsage {
            self.sensors.draw_battery(cx, space)?;
        }
        if matches!(view, NotchView::Media | NotchView::AiUsage) && update_offered() {
            let update = space.centered((from_right(UPDATE_RIGHT), STATUS_TOP), (18.0, 18.0));
            cx.icon(icon_data::UPDATE, update, UPDATE_GREEN)?;
            if let Some(progress) = update_progress_label() {
                const PROGRESS_FONT: f32 = 12.0;
                let label = text(&progress, PROGRESS_FONT, theme::INK_DIM, cx);
                let right = from_right(UPDATE_RIGHT) - 12.0;
                cx.text_anchored(&label, (space.x(right), space.y(STATUS_TOP)), Anchor::Right)?;
            }
        }
        let pinned = crate::notch::pin::pinned();
        let pin_x = from_right(self.pin_right());
        let pin = space.centered((pin_x, STATUS_TOP), (NAV_ICON, NAV_ICON));
        let (pin_glyph, pin_ink) = if pinned {
            (icon_data::NAV_PIN_ON, theme::GOLD)
        } else {
            (icon_data::NAV_PIN, theme::INK_DIM)
        };
        nav_glyph(cx, pin_glyph, pin, pin_ink)?;
        let gear = space.centered((from_right(GEAR_RIGHT), STATUS_TOP), (NAV_ICON, NAV_ICON));
        nav_glyph(cx, icon_data::NAV_SETTINGS, gear, theme::INK_DIM)
    }
}

/// The label shown in a tab's pill when `shown` and it fits before `limit`, and the pill's width at `left`.
#[cfg(windows)]
fn tab_label(
    cx: &DrawCx<'_>,
    tab: NotchView,
    shown: bool,
    (left, limit): (f32, f32),
) -> Result<(Option<String>, f32)> {
    let label = shown.then(|| crate::i18n::tr(nav::tab_key(tab)));
    let pill = label_pill(cx, label.as_deref())?;
    let label = label.filter(|_| left + pill <= limit);
    let width = if label.is_some() { pill } else { nav::SLOT };
    Ok((label, width))
}

/// Width of an active tab's label in DIPs.
/// The width of the active tab's pill: the icon slot, plus the label when there is one.
#[cfg(windows)]
fn label_pill(cx: &DrawCx<'_>, label: Option<&str>) -> Result<f32> {
    let Some(name) = label else {
        return Ok(nav::SLOT);
    };
    Ok(nav::SLOT + nav::PILL_GAP + label_width(cx, name)? + nav::PILL_PAD)
}

/// Fills the active tab's pill, `width` DIPs wide from `left`.
#[cfg(windows)]
fn fill_tab_pill(cx: &DrawCx<'_>, space: &NotchSpace, left: f32, width: f32) -> Result<()> {
    let rect = space.rect((left, nav::TOP), (width, nav::SLOT));
    cx.rounded_rect(rect, nav::SLOT / 2.0 * cx.scale, theme::TAB_PILL)
}

/// Draws a tab's label beside its icon, at the pill's text position.
#[cfg(windows)]
fn draw_tab_label(cx: &DrawCx<'_>, space: &NotchSpace, left: f32, name: &str) -> Result<()> {
    let at = (
        space.x(left + nav::SLOT + nav::PILL_GAP),
        space.y(nav::TOP + nav::SLOT / 2.0),
    );
    cx.text_anchored(
        &text(name, NAV_LABEL_DIP, theme::PANEL, cx),
        at,
        Anchor::Left,
    )
}

#[cfg(windows)]
fn label_width(cx: &DrawCx<'_>, name: &str) -> Result<f32> {
    Ok(cx.text_width(&text(name, NAV_LABEL_DIP, theme::INK, cx))? / cx.scale)
}

/// Whether an update is on offer: a newer release exists, or its installer is downloading or ready (C#
/// `UpdateNotificationButton` is shown only then).
pub(crate) fn update_offered() -> bool {
    updates::service().is_some_and(|service| {
        let (check, download) = service.status();
        matches!(check, updates::CheckState::Available(_))
            || matches!(
                download,
                DownloadState::Running { .. } | DownloadState::Ready(_)
            )
    })
}

/// The text beside the update icon while the installer downloads: the percent once the size is known (C#
/// `UpdateNotificationButton` tooltip), else `Preparing...` or `Downloading...`.
pub(crate) fn update_progress_label() -> Option<String> {
    let (_, DownloadState::Running { downloaded, total }) = updates::service()?.status() else {
        return None;
    };
    Some(match total {
        Some(total) if total > 0 => crate::i18n::tr("update.downloadingPercent").replace(
            "{0}",
            &(downloaded.saturating_mul(100) / total)
                .min(100)
                .to_string(),
        ),
        _ if downloaded == 0 => crate::i18n::tr("update.preparing"),
        _ => crate::i18n::tr("update.downloading"),
    })
}

/// Cuts `name` with an ellipsis so it roughly fits `width_dip` at `size_dip`.
pub(super) fn ellipsize(name: &str, size_dip: f32, width_dip: f32) -> String {
    let max_chars = (width_dip / (size_dip * 0.56)) as usize;
    if name.chars().count() <= max_chars {
        return name.to_owned();
    }
    let kept: String = name.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{kept}\u{2026}")
}

#[cfg(windows)]
impl Shell {
    /// The Media page's widget slot (C# `ClockWidgetPresenter.ApplyExpandedWidgetMode`): the calendar strip, a clock
    /// face, the weather, or nothing for `none`.
    #[cfg(windows)]
    fn draw_media_page(&self, cx: &DrawCx<'_>, space: &NotchSpace, time: &LocalTime) -> Result<()> {
        self.media.draw(cx, space)?;
        self.draw_slot_card(cx, space)?;
        self.draw_month(cx, space, time)?;
        self.draw_media_volume(cx, space)?;
        let slot = self.slot.get();
        let (left, top, width, height) = space.centered(WIDGET_CENTER, (WIDGET_SIZE, WIDGET_SIZE));
        let area = D2D_RECT_F {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        match slot {
            Slot::Hidden => Ok(()),
            Slot::Calendar => self.calendar.draw(cx, space, time),
            Slot::SysMon => self.sysmon.draw(cx, Self::stat_column(space)),
            Slot::AiUsage => self.draw_ai_stat(cx, Self::stat_column(space)),
            Slot::Weather => {
                if self.sensors.draw_weather(cx, area)? {
                    return Ok(());
                }
                Self::draw_face(cx, area, time, slot)
            }
            Slot::Clock => Self::draw_face(cx, area, time, self.clock_face.get()),
            _ => Self::draw_face(cx, area, time, slot),
        }
    }

    /// The rounded card behind the widget slot: the calendar strip and the clock and weather faces sit on it. The
    /// system monitor and AI usage columns keep the panel's black.
    #[cfg(windows)]
    fn draw_slot_card(&self, cx: &DrawCx<'_>, space: &NotchSpace) -> Result<()> {
        let (rect, radius) = match self.slot.get() {
            Slot::Calendar => (CALENDAR_CARD, theme::RADIUS_TILE),
            Slot::Clock | Slot::WordClock | Slot::DigitalClock | Slot::Weather => {
                (WIDGET_SQUARE, theme::RADIUS_CARD)
            }
            _ => return Ok(()),
        };
        let (x, y, w, h) = rect;
        cx.rounded_rect(space.rect((x, y), (w, h)), radius * cx.scale, theme::CARD)
    }

    /// The month beside the calendar and the clock faces. C# hides it under the weather, the system monitor, the AI
    /// usage and `none`.
    #[cfg(windows)]
    fn draw_month(&self, cx: &DrawCx<'_>, space: &NotchSpace, time: &LocalTime) -> Result<()> {
        if !matches!(
            self.slot.get(),
            Slot::Calendar | Slot::Clock | Slot::WordClock | Slot::DigitalClock
        ) {
            return Ok(());
        }
        let name = self
            .calendar
            .highlighted(time)
            .month_abbreviation(&crate::i18n::culture());
        let month = text(&name, 17.0, Color::WHITE, cx);
        let place = Place {
            at: (space.x(MONTH_CENTER.0), space.y(MONTH_CENTER.1)),
            anchor: Anchor::Center,
        };
        self.media_month.show(cx, &month, place)
    }

    /// The clock face of the slot: word and digital clocks, else the analog clock.
    #[cfg(windows)]
    fn draw_face(cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime, slot: Slot) -> Result<()> {
        match slot {
            Slot::WordClock => WordClock.draw(cx, area, time),
            Slot::DigitalClock => DigitalClock::default().draw(cx, area, time),
            _ => AnalogClock { show_date: true }.draw(cx, area, time),
        }
    }

    /// The system monitor and AI usage stat's column, in window pixels: centred on the widget's height and starting at
    /// the grid's left edge (C# `Margin="2,0,0,0"`).
    fn stat_column(space: &NotchSpace) -> D2D_RECT_F {
        let (left, top, width, height) = space.centered(
            (STAT_COLUMN_LEFT + STAT_COLUMN_WIDTH / 2.0, WIDGET_CENTER.1),
            (STAT_COLUMN_WIDTH, WIDGET_SIZE),
        );
        D2D_RECT_F {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    /// The AI usage stat in the widget slot, drawn from the composed model at the current time.
    #[cfg(windows)]
    fn draw_ai_stat(&self, cx: &DrawCx<'_>, column: D2D_RECT_F) -> Result<()> {
        let model = self.ai.model();
        let view = AiView {
            model: &model,
            now: local_time::now_dotnet_ticks(),
            compact: self.ai_compact.get(),
            reduce: self.reduce_motion(),
        };
        self.ai_stat.draw(cx, column, &view)
    }

    #[cfg(windows)]
    fn draw_page(&self, cx: &DrawCx<'_>, space: &NotchSpace, time: &LocalTime) -> Result<()> {
        match self.view.get() {
            NotchView::Media => self.draw_media_page(cx, space, time),
            NotchView::Camera => self.sensors.camera.draw(cx, space),
            NotchView::AiUsage => {
                let model = self.ai.model();
                ai_page::draw(cx, space, &model, local_time::now_dotnet_ticks())
            }
            NotchView::AudioMixer => self.audio.draw(cx, space),
            NotchView::Timer => {
                let timer_clock = self.timer_clock.borrow();
                let frame = TimerFrame {
                    clock: timer_clock.as_ref(),
                    time,
                };
                self.timer.draw(cx, space, &frame)
            }
            NotchView::Secondary => self.clipboard.draw(cx, space),
            NotchView::Notes => {
                self.notes
                    .draw(cx, (space.x(0.0), space.y(0.0)), &self.reminders.rows())
            }
            NotchView::Controls => {
                let battery = self.sensors.battery_snapshot();
                self.controls.draw(cx, space, &battery)
            }
            NotchView::Battery => {
                let rows = self.battery_rows();
                battery_page::draw(cx, space, &rows, self.transient.battery_page.get())
            }
            NotchView::Compact => Ok(()),
        }
    }
}

/// The animation rate of the settings (C# `AnimationConfig.TargetFps`).
pub fn animation_rate(cfg: &NotchSettings) -> f64 {
    target_fps(
        cfg.animation_fps,
        primary_refresh_hz(),
        cfg.auto_animation_fps,
    )
}

#[cfg(windows)]
impl Shell {
    /// Follows the media into the compact content: it shows while media is wanted and for the exit delay
    /// after it stops. Returns whether the compact content is shown.
    fn update_compact(&self) -> bool {
        if let Some(sample) = debug_samples::pill_sample() {
            // Snapshot samples never show the user's live media; the Music sample draws its fixed reference pose.
            let music = sample == super::pill_width::PillContent::Music;
            self.compact_shown.set(music);
            if music {
                self.visualizer
                    .borrow_mut()
                    .set_sample_pose(&super::music_pill::SAMPLE_BAR_HEIGHTS);
            }
            return music;
        }
        let now = now_ms();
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
        // The rings can replace the music pill: its visualizer then stays hidden and gives up its capture lease.
        let music_drawn = self.pill_content() == super::pill_width::PillContent::Music;
        visualizer.set_visible(music_drawn);
        self.compact_shown.get()
    }
}

#[cfg(windows)]
impl Widget for Shell {
    #[cfg(windows)]
    fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<()> {
        let now = self.frame_now.get();
        if let Some(greeting) = self.greeting.borrow().as_ref()
            && greeting.is_active(now)
        {
            return greeting.draw(cx, area, now);
        }
        let space = NotchSpace {
            left: area.left,
            scale: cx.scale,
            width: (area.right - area.left) / cx.scale,
            height: (area.bottom - area.top) / cx.scale,
        };
        let banners = self.banners.borrow();
        if let Some(view) = banners.visible(now) {
            return banner_card::draw(cx, &space, &view);
        }
        drop(banners);
        self.visualizer.borrow_mut().set_visible(false);
        if self.view.get() == NotchView::Media {
            self.media.draw_backdrop(
                cx,
                &space,
                (space.width, (area.bottom - area.top) / cx.scale),
            )?;
        }
        self.draw_nav(cx, &space)?;
        self.draw_status(cx, &space, self.view.get())?;
        self.draw_page(cx, &space, time)?;
        self.transient.tooltip.draw(cx, &space)
    }

    #[cfg(windows)]
    fn draw_collapsed(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<()> {
        let sampled = debug_samples::pill_sample().map(|_| debug_samples::pill_time(*time));
        let time = sampled.as_ref().unwrap_or(time);
        let now = self.frame_now.get();
        if self.draw_takeover(cx, area, time)? {
            return Ok(());
        }
        let recording = crate::recorder::elapsed().is_some();
        let weather_on = self.pill_weather_on();
        let pet = self.draw_pill_decor(cx, area, now)?;
        let temp_left = if weather_on {
            self.pill_temp_left(cx, area, pet)?
        } else {
            None
        };
        self.draw_privacy_dot(cx, area, temp_left)?;
        let recording_drawn = super::recording_glance::draw(cx, area)?;
        let charge = self.charge_row(recording);
        self.draw_compact(cx, area)?;
        if pet {
            pill_pet::draw_face(cx, area, time, self.transient.pet_pointer.get())?;
        } else if !recording_drawn || self.music_clock() {
            self.draw_clock((cx, area), time, charge.as_ref())?;
        }
        self.draw_pill_line(cx, area)?;
        if !self.compact_shown.get()
            && !recording_drawn
            && !self.pill.draw_first(cx, area)?
            && weather_on
        {
            self.draw_pill_weather(cx, area, pet)?;
        }
        self.draw_shelf_count(cx, area)?;
        self.timer.draw_completion(cx, area)
    }
}

/// Starts the AI usage monitor and hands it to the settings page, which reads and refreshes it.
fn start_ai_feed(cfg: &NotchSettings) -> AiUsageFeed {
    let feed = AiUsageFeed::start(cfg);
    crate::settings_ui::set_ai_source(feed.usage_source());
    feed
}

/// Starts the notification feed and the AI usage monitor; returns the AI feed.
fn start_feeds(cfg: &NotchSettings) -> AiUsageFeed {
    notification_feed::start(cfg.show_system_notifications);
    start_ai_feed(cfg)
}

#[cfg(windows)]
impl Shell {
    /// Draws the timer or computer-load row in place of the idle clock, with the privacy dot, the pill line and the
    /// timer's completion overlay.
    #[cfg(windows)]
    fn draw_readout(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<()> {
        let cfg = crate::settings_ui::live::current();
        let live = pill_readout::Live {
            clock: pill_readout::clock_text(time),
            weather: self
                .sensors
                .pill_forecast()
                .filter(|_| cfg.pill_show_weather),
            headphones: self.sensors.headphones_battery(),
            timer: self.timer.running_text(),
            rings: super::ai_stat_widget::pill_rings(
                &self.ai.model(),
                local_time::now_dotnet_ticks(),
                cfg.pill_ai_weekly,
            ),
            ring_percent: cfg.pill_ai_percent,
        };
        let feed = self.readout.feed(live);
        let dot_dip = self
            .sensors
            .privacy_state()
            .as_ref()
            .map_or(0.0, super::privacy_dot::reserved_dip);
        let temp_left = pill_readout::draw(cx, (area, dot_dip), self.pill_content(), &feed)?;
        self.draw_privacy_dot(cx, area, temp_left)?;
        self.draw_pill_line(cx, area)?;
        self.timer.draw_completion(cx, area)
    }

    /// The privacy dot, hidden while the greeting plays and faded back in when it ends (C#
    /// `RestorePrivacyDotVisibility`); it keeps left of the temperature at `temp_left`, when one shows.
    #[cfg(windows)]
    fn draw_privacy_dot(
        &self,
        cx: &DrawCx<'_>,
        area: D2D_RECT_F,
        temp_left: Option<f32>,
    ) -> Result<()> {
        let alpha = self
            .greeting
            .borrow()
            .as_ref()
            .map_or(1.0, |g| g.privacy_alpha(self.frame_now.get()));
        if alpha <= 0.0 {
            return Ok(());
        }
        let dot_cx = DrawCx {
            alpha: cx.alpha * alpha,
            ..*cx
        };
        self.sensors.draw_collapsed(&dot_cx, area, temp_left)
    }

    /// Whether the folded pill shows the weather: not while recording, compact or with a status chip.
    fn pill_weather_on(&self) -> bool {
        crate::recorder::elapsed().is_none()
            && !self.compact_shown.get()
            && crate::settings_ui::live::current().pill_show_weather
            && self.pill.chips().is_empty()
    }

    /// Draws the content that fills the whole folded pill (a glance, the volume HUD, the timer or sensors row, a
    /// download); returns whether one did.
    #[cfg(windows)]
    fn draw_takeover(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<bool> {
        let now = self.frame_now.get();
        if self.bluetooth_pill.borrow().is_visible() {
            self.bluetooth_pill.borrow().draw(cx, area, now)?;
        } else if self.sensors.glance_visible() {
            self.sensors.draw_glance(cx, area)?;
        } else if let Some(glance) = crate::agents::glance::current() {
            super::agents_glance::draw(cx, area, &glance)?;
        } else if self.volume.visible(now) {
            // The HUD replaces the compact content (C# hides the artwork and the privacy dot while it shows).
            self.update_compact();
            self.volume.draw(cx, area, now)?;
        } else if matches!(
            self.pill_content(),
            super::pill_width::PillContent::Timer
                | super::pill_width::PillContent::Sensors
                | super::pill_width::PillContent::Ai
        ) {
            self.draw_readout(cx, area, time)?;
        } else if let Some(transfer) = self.pill_download() {
            self.draw_download_pill(cx, area, &transfer)?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    /// Draws what the garland adds to the folded pill; returns whether the pet shows instead of the idle clock.
    #[cfg(windows)]
    fn draw_pill_decor(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, now: f64) -> Result<bool> {
        use super::pill_width::PillContent;
        let content = self.pill_content();
        if content == PillContent::Garland {
            pill_garland::draw(cx, area, now)?;
        }
        Ok(content == PillContent::Pet)
    }

    /// Left edge of the temperature the privacy dot keeps clear of: the pet's, or the idle pill's.
    #[cfg(windows)]
    fn pill_temp_left(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, pet: bool) -> Result<Option<f32>> {
        if pet {
            return pill_pet::temp_left(cx, area, self.sensors.pill_forecast().as_ref());
        }
        self.sensors.weather_temp_left(cx, area)
    }

    /// The weather of the folded pill: beside the clock for the pet, at the ends of the idle pill otherwise.
    #[cfg(windows)]
    fn draw_pill_weather(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, pet: bool) -> Result<()> {
        if pet {
            return pill_pet::draw_weather(
                cx,
                area,
                self.sensors.pill_forecast().as_ref(),
                self.sensors.pill_weather_loading(),
            );
        }
        self.sensors.draw_weather_glance(cx, area).map(|_| ())
    }

    /// A press on the Media page's volume row: the speaker toggles mute, and the bar starts the drag that sets the
    /// volume (C# `VolumeIcon_MouseDown`, `VolumeBar_MouseDown`).
    fn media_volume_press(&self, x: f32, y: f32) -> Option<Box<dyn Drag>> {
        let part = media_volume::hit(x, y)?;
        if part == Part::Icon {
            self.volume.page_mute(&self.media.session_source());
        }
        Some(Box::new(VolumeDrag::new(part)))
    }

    /// The volume bar follows the pointer at `x` (C# `SetVolumeFromMousePosition`).
    pub(super) fn media_volume_drag(&self, x: f32) -> bool {
        self.volume
            .page_drag(&self.media.session_source(), media_volume::bar_value(x));
        true
    }

    /// A wheel notch over the volume bar steps the volume (C# `VolumeBar_MouseWheel`).
    fn media_volume_wheel(&self, x: f32, y: f32, raw: i32) -> bool {
        media_volume::hit(x, y) == Some(Part::Bar)
            && self.volume.page_wheel(&self.media.session_source(), raw)
    }

    /// Draws the Media page's volume row (C# `VolumeControlArea`).
    #[cfg(windows)]
    fn draw_media_volume(&self, cx: &DrawCx<'_>, space: &NotchSpace) -> Result<()> {
        self.transient
            .media_volume
            .draw(cx, space, self.volume.page_level())
    }

    /// Syncs the volume row with the session while the Media page shows (C# `SyncVolumeFromActiveSession`).
    fn sync_media_volume(&self) {
        if self.expanded.get() && self.view.get() == NotchView::Media {
            self.volume.page_sync(&self.media.session_source());
        }
    }

    /// Hides the status tooltip on a press. Returns whether one was showing.
    pub fn dismiss_tooltip(&self) -> bool {
        self.transient.tooltip.dismiss()
    }

    /// Whether the battery indicator is on the status row.
    fn battery_shown(&self) -> bool {
        self.sensors.show_battery() && self.view.get() != NotchView::AiUsage
    }

    /// Centre of the pin, in DIPs from the right edge: left of the gear, or further left while the battery shows.
    fn pin_right(&self) -> f32 {
        let update =
            matches!(self.view.get(), NotchView::Media | NotchView::AiUsage) && update_offered();
        if self.battery_shown() && (update || self.view.get() == NotchView::Secondary) {
            PIN_RIGHT_TRAY
        } else if self.battery_shown() {
            PIN_RIGHT_BATTERY
        } else {
            PIN_RIGHT
        }
    }

    /// A press on the battery indicator opens its Windows page. Returns whether the press was on it.
    pub fn press_battery(&self, x: f32, y: f32, width: f32) -> bool {
        self.battery_shown() && self.sensors.press_battery(x, y, width)
    }

    /// The tooltip of the status-row control under `(x, y)` on a page `width` DIPs wide: the battery, the update
    /// icon, or the gear.
    fn status_tip(&self, x: f32, y: f32, width: f32) -> Option<Tip> {
        if self.battery_shown()
            && let Some(tip) = self.sensors.battery_tip(x, y, width)
        {
            return Some(tip);
        }
        if self.update_hit(x, y, width) {
            let text = update_progress_label()
                .unwrap_or_else(|| crate::i18n::tr("tooltip.downloadUpdate"));
            return Some(Tip {
                center: width - UPDATE_RIGHT,
                text,
            });
        }
        if self.pin_hit(x, y, width) {
            let key = if crate::notch::pin::pinned() {
                "tooltip.unpinNotch"
            } else {
                "tooltip.pinNotch"
            };
            return Some(Tip {
                center: width - self.pin_right(),
                text: crate::i18n::tr(key),
            });
        }
        self.gear_hit(x, y, width).then(|| Tip {
            center: width - GEAR_RIGHT,
            text: crate::i18n::tr("tooltip.settings"),
        })
    }
}

/// The Width setting's default, the width at which each content keeps its own resting width.
pub(crate) const DEFAULT_PILL_SETTING_WIDTH: f64 = 230.0;

/// The Dynamic Island width setting's default.
pub(crate) const ISLAND_DEFAULT_SETTING_WIDTH: f64 = 220.0;

/// `base` moved by the active width setting's distance from its `default`, never below `floor` times `base` and never
/// wider than the window the notch draws in (`MAX_PAGE_SIZE.0`; the swap chain would cut the rest).
pub(crate) fn pill_width_for_setting(base: f64, setting: f64, default: f64, floor: f64) -> f64 {
    (base + setting - default)
        .max(base * floor)
        .min(MAX_PAGE_SIZE.0)
}

#[cfg(test)]
mod pill_width_setting_tests {
    use super::pill_width_for_setting;

    #[test]
    fn default_setting_keeps_the_content_width() {
        assert!((pill_width_for_setting(306.0, 230.0, 230.0, 0.7) - 306.0).abs() < f64::EPSILON);
    }

    #[test]
    fn pill_never_outgrows_the_window() {
        // Sensors (413) on the widest Island setting (520, baseline 220) would ask for 713.
        assert!(
            (pill_width_for_setting(413.0, 520.0, 220.0, 0.7) - super::MAX_PAGE_SIZE.0).abs()
                < f64::EPSILON
        );
    }

    #[test]
    fn island_setting_uses_its_own_baseline() {
        assert!((pill_width_for_setting(306.0, 220.0, 220.0, 0.7) - 306.0).abs() < f64::EPSILON);
        assert!((pill_width_for_setting(306.0, 520.0, 220.0, 0.7) - 606.0).abs() < f64::EPSILON);
    }

    #[test]
    fn setting_resizes_both_ways_with_a_floor() {
        assert!((pill_width_for_setting(306.0, 300.0, 230.0, 0.7) - 376.0).abs() < f64::EPSILON);
        assert!(
            (pill_width_for_setting(306.0, 100.0, 230.0, 0.7) - 306.0 * 0.7).abs() < f64::EPSILON
        );
    }
}
