//! The Audio page: output and input devices, per-application volumes, device pickers and app icons.
//!
//! Layout and motion follow the C# `AudioMixerView`: both sections scroll together in one viewport
//! with fading edges, the notch fits its height to the content, rows fade up in a stagger when the page
//! appears, sections fold with an animated chevron, sliders swell under the pointer and the device
//! menu drops in. Changes go to the mixer worker in [`AudioFeed`]; the page keeps the value it shows
//! while a slider is held and just after, so the poll does not pull a slider back under the pointer.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::Result;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vnotch_core::audio::mixer::{AudioDeviceInfo, AudioSessionInfo};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1DeviceContext};
#[cfg(windows)]
use windows::core::{Interface, Result};

#[cfg(windows)]
use super::Shell;
use super::audio_layout::{
    MAX_HEIGHT, REVEAL_MS, REVEAL_RISE, ROW_PITCH, SYSTEM_ROWS, Sections, VIEWPORT_TOP, Viewport,
    reveal_delay, reveal_end, row_center,
};
use super::audio_paint::{
    self as paint, HeaderPaint, MENU_GAP, MENU_INSET, MENU_ITEM, MenuPaint, PAGE_WIDTH, PILL_LEFT,
    PILL_SIZE, PillIcon, PillPaint, RowPaint, SCROLLBAR, SLIDER,
};
use super::input::Drag;
use super::shell::NotchSpace;
use crate::app_icon;
use crate::audio_feed::{AudioFeed, IconLookup, MixerView, MixerWrite, VolumeTarget};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::easing::{Anim, Ease, Motion, now_ms};
use crate::{i18n, icon_data, log};

/// How long a value the user just set stays on screen ahead of the poll.
const HOLD: Duration = Duration::from_millis(1_200);
/// A gap between two frames longer than this means the page was off screen and is appearing again.
const ENTRY_GAP_MS: f64 = 250.0;
/// Row reveal delay when the page appears with data (C# `inDelay + 20 ms`).
const ENTRY_REVEAL_DELAY: f64 = 60.0;
/// Content delay after the loading badge leaves (C# `contentDelay`).
const CONTENT_DELAY: f64 = 55.0;
const CONTENT_IN: Anim = Anim::new(0.0, 1.0, 360.0, Ease::ExpOut(5.0));
const LOADING_OUT: Anim = Anim::new(0.0, 1.0, 180.0, Ease::CubicIn);
const SECTION_TOGGLE: Anim = Anim::new(0.0, 1.0, 260.0, Ease::CubicInOut);
const HOVER_IN: Anim = Anim::new(0.0, 1.0, 350.0, Ease::ExpOut(6.0));
const HOVER_OUT: Anim = Anim::new(0.0, 1.0, 250.0, Ease::CubicOut);
const MENU_OPEN: Anim = Anim::new(0.0, 1.0, 160.0, Ease::CubicOut);
const EDGE_FADE: Anim = Anim::new(0.0, 1.0, 180.0, Ease::QuadOut);
/// Shimmer sweep of the loading line.
const SHIMMER_MS: f64 = 1_600.0;
/// Center of the loading badge and line.
const LOADING_CENTER: (f32, f32) = (PAGE_WIDTH / 2.0, 202.0);
/// WPF scrolls three 16-DIP lines per wheel notch.
const WHEEL_STEP: f32 = 48.0;
/// Widest application name (C# `MaxWidth = 130`).
const APP_NAME_MAX: f32 = 130.0;
/// Widest system row label.
const SYSTEM_NAME_MAX: f32 = 160.0;

/// A volume or mute value shown in place of the polled one until `until`.
#[derive(Clone, Copy)]
struct Pending {
    volume: Option<f32>,
    muted: Option<bool>,
    until: Instant,
}

/// The device menu open under one of the system rows. Its devices are read from every new poll, so a
/// device plugged in or removed while it is open shows up at once.
struct DeviceMenu {
    target: VolumeTarget,
    opened: Motion,
    hovered: Option<usize>,
}

/// Application icon bitmaps for one draw device. The bitmaps belong to that device, so the cache is
/// cleared when the window recreates its device context, and it keeps only the icons of the
/// applications on screen.
#[derive(Default)]
struct IconCache {
    #[cfg(windows)]
    dc: Option<ID2D1DeviceContext>,
    view: usize,
    #[cfg(windows)]
    bitmaps: HashMap<String, Option<ID2D1Bitmap1>>,
}

impl IconCache {
    #[cfg(windows)]
    fn prepare(&mut self, dc: &ID2D1DeviceContext, view: &Arc<MixerView>) {
        let same_dc = self
            .dc
            .as_ref()
            .is_some_and(|held| held.as_raw() == dc.as_raw());
        if !same_dc {
            self.dc = Some(dc.clone());
            self.bitmaps.clear();
        }
        let id = Arc::as_ptr(view) as usize;
        if id != self.view {
            self.view = id;
            let sessions = &view.snapshot.sessions;
            self.bitmaps
                .retain(|exe, _| sessions.iter().any(|s| s.exe_path.as_deref() == Some(exe)));
        }
    }
}

/// One foldable section: whether it is open and its fold animation (`0` closed, `1` open).
struct Section {
    open: Cell<bool>,
    fold: Cell<Motion>,
}

impl Section {
    fn new() -> Self {
        Self {
            open: Cell::new(true),
            fold: Cell::new(Motion::at(1.0)),
        }
    }

    fn at(&self, now: f64) -> f32 {
        self.fold.get().value(now) as f32
    }

    fn target(&self) -> f32 {
        f32::from(u8::from(self.open.get()))
    }

    fn toggle(&self, now: f64) {
        let open = !self.open.get();
        self.open.set(open);
        let mut fold = self.fold.get();
        fold.to(now, f64::from(u8::from(open)), SECTION_TOGGLE);
        self.fold.set(fold);
    }

    fn busy(&self, now: f64) -> bool {
        !self.fold.get().done(now)
    }
}

/// When the staggered row reveal started and its base delay.
#[derive(Clone, Copy)]
struct Reveal {
    start: f64,
    base: f64,
}

/// Pointer state: the slider and pill under it, and each slider's hover emphasis.
#[derive(Default)]
struct Hover {
    at: Option<(f32, f32)>,
    slider: Option<VolumeTarget>,
    pill: Option<VolumeTarget>,
    swell: HashMap<VolumeTarget, Motion>,
}

/// Audio page state: the mixer feed, icon bitmaps, values in flight, the open device menu, the section
/// folds, the scroll position and the motion in progress.
pub struct AudioPage {
    feed: AudioFeed,
    icons: RefCell<IconCache>,
    pending: RefCell<HashMap<VolumeTarget, Pending>>,
    menu: RefCell<Option<DeviceMenu>>,
    system: Section,
    apps: Section,
    scroll: Cell<f32>,
    last_draw: Cell<f64>,
    loading_since: Cell<Option<f64>>,
    content_in: Cell<Option<f64>>,
    reveal: Cell<Option<Reveal>>,
    hover: RefCell<Hover>,
    drag: Rc<DragState>,
    edges: Cell<[Motion; 2]>,
    fitted: Cell<f32>,
    /// Notch height (DIPs) at the last frame; the pointer is tested against that layout.
    height: Cell<f32>,
}

impl Default for AudioPage {
    fn default() -> Self {
        Self::new()
    }
}

/// A slider drag that sets one volume while the pointer moves; the slider stays swollen until the
/// drag ends.
struct VolumeDrag {
    target: VolumeTarget,
    state: Rc<DragState>,
}

impl Drag for VolumeDrag {
    #[cfg(windows)]
    fn update(&mut self, shell: &Shell, x: f32, _y: f32) -> bool {
        shell.audio.set_volume(self.target, SLIDER.ratio_at(x));
        true
    }
}

impl Drop for VolumeDrag {
    fn drop(&mut self) {
        self.state.held.set(None);
        self.state.released.set(true);
    }
}

/// A drag of the scrollbar thumb.
struct ScrollDrag {
    /// Pointer offset inside the thumb when the drag began.
    grab: f32,
    viewport: Viewport,
}

impl Drag for ScrollDrag {
    #[cfg(windows)]
    fn update(&mut self, shell: &Shell, _x: f32, y: f32) -> bool {
        let offset = self.viewport.offset_for_thumb(y - self.grab - VIEWPORT_TOP);
        shell.audio.scroll.set(offset);
        true
    }
}

/// Everything one frame is laid out from.
struct Frame<'v> {
    view: &'v MixerView,
    apps: Vec<&'v AudioSessionInfo>,
    sections: Sections,
    viewport: Viewport,
    scroll: f32,
    now: f64,
    /// Downward offset of the whole content while it replaces the loading badge.
    shift: f32,
}

impl Frame<'_> {
    /// Page y of content y `y`.
    fn y(&self, y: f32) -> f32 {
        VIEWPORT_TOP + y - self.scroll + self.shift
    }

    /// Page y of the viewport's top and bottom.
    fn band(&self) -> (f32, f32) {
        (VIEWPORT_TOP, VIEWPORT_TOP + self.viewport.height)
    }

    /// Whether page y `y` is inside the viewport.
    fn visible(&self, y: f32) -> bool {
        let band = self.band();
        (band.0..=band.1).contains(&y)
    }

    /// Whether a row centered on page y `y` shows any part inside the viewport.
    fn row_visible(&self, y: f32) -> bool {
        let band = self.band();
        y + ROW_PITCH / 2.0 >= band.0 && y - ROW_PITCH / 2.0 <= band.1
    }

    /// Page y of the center of the system row at `index`.
    fn system_row(&self, index: usize) -> f32 {
        self.y(row_center(Sections::system_rows_top(), index))
    }

    /// Page y of the center of the application row at `index`.
    fn app_row(&self, index: usize) -> f32 {
        self.y(row_center(self.sections.app_rows_top(), index))
    }
}

/// Which fold state a frame is laid out with: drawing follows the fold animation, the pointer the
/// state the sections are heading to.
#[derive(Clone, Copy)]
enum Folds {
    Animated,
    Target,
}

/// The slider drag in progress, shared with the drag so the page learns when it ends.
#[derive(Default)]
struct DragState {
    held: Cell<Option<VolumeTarget>>,
    released: Cell<bool>,
}

/// A system row's target, icon, label keys and device list with the values it shows.
struct SystemRow<'a> {
    target: VolumeTarget,
    icon: &'static str,
    label: &'static str,
    fallback: &'static str,
    devices: &'a [AudioDeviceInfo],
    volume: f32,
    muted: bool,
}

fn system_rows(view: &MixerView) -> [SystemRow<'_>; SYSTEM_ROWS] {
    [
        SystemRow {
            target: VolumeTarget::Output,
            icon: icon_data::AUDIO_OUTPUT,
            label: "audio.output",
            fallback: "audio.speakers",
            devices: &view.snapshot.output,
            volume: view.snapshot.master,
            muted: view.master_muted,
        },
        SystemRow {
            target: VolumeTarget::Input,
            icon: icon_data::AUDIO_INPUT,
            label: "audio.input",
            fallback: "audio.microphone",
            devices: &view.snapshot.input,
            volume: view.snapshot.capture,
            muted: view.capture_muted,
        },
    ]
}

/// The application sessions the list shows (system sounds are not listed).
fn visible_apps(view: &MixerView) -> Vec<&AudioSessionInfo> {
    view.snapshot
        .sessions
        .iter()
        .filter(|s| !s.is_system_sounds)
        .collect()
}

/// The default device's name, or `fallback` when no device is default.
fn default_name(devices: &[AudioDeviceInfo], fallback: &str) -> String {
    devices
        .iter()
        .find(|d| d.is_default)
        .map_or_else(|| fallback.to_owned(), |d| d.friendly_name.clone())
}

/// The ratio a volume bar shows: nothing while muted.
fn level(volume: f32, muted: bool) -> f32 {
    if muted { 0.0 } else { volume.clamp(0.0, 1.0) }
}

fn in_slider(x: f32, y: f32, row_y: f32) -> bool {
    (SLIDER.left..=SLIDER.left + SLIDER.width).contains(&x)
        && (row_y - 15.0..=row_y + 15.0).contains(&y)
}

fn in_speaker(x: f32, y: f32, row_y: f32) -> bool {
    (211.0..=233.0).contains(&x) && (row_y - 11.0..=row_y + 11.0).contains(&y)
}

fn in_pill(x: f32, y: f32, row_y: f32) -> bool {
    (PILL_LEFT..=PILL_LEFT + PILL_SIZE.0).contains(&x)
        && (row_y - PILL_SIZE.1 / 2.0..=row_y + PILL_SIZE.1 / 2.0).contains(&y)
}

fn devices_of(view: &MixerView, target: VolumeTarget) -> &[AudioDeviceInfo] {
    match target {
        VolumeTarget::Input => &view.snapshot.input,
        _ => &view.snapshot.output,
    }
}

impl AudioPage {
    /// Starts the mixer worker; it polls only while the page is drawn.
    #[must_use]
    pub fn new() -> Self {
        Self {
            feed: AudioFeed::start(),
            icons: RefCell::default(),
            pending: RefCell::default(),
            menu: RefCell::default(),
            system: Section::new(),
            apps: Section::new(),
            scroll: Cell::new(0.0),
            last_draw: Cell::new(f64::NEG_INFINITY),
            loading_since: Cell::new(None),
            content_in: Cell::new(None),
            reveal: Cell::new(None),
            hover: RefCell::default(),
            drag: Rc::default(),
            edges: Cell::new([Motion::at(1.0), Motion::at(1.0)]),
            fitted: Cell::new(MAX_HEIGHT),
            height: Cell::new(MAX_HEIGHT),
        }
    }

    /// Polls the mixer on the calling thread for the offscreen snapshot tool's single frame, drawn
    /// still. `menu` (`output` or `input`) opens that device menu, to draw it.
    pub fn prepare_snapshot(&self, menu: Option<&str>) {
        self.feed.refresh_now();
        self.last_draw.set(f64::INFINITY);
        let target = match menu {
            Some("output") => VolumeTarget::Output,
            Some("input") => VolumeTarget::Input,
            _ => return,
        };
        *self.menu.borrow_mut() = Some(DeviceMenu {
            target,
            opened: Motion::at(1.0),
            hovered: None,
        });
    }

    /// Closes the device menu, if one is open.
    pub fn close_menu(&self) {
        *self.menu.borrow_mut() = None;
    }

    /// The notch height (DIPs) that fits the page's content, as the C# view measures it.
    #[must_use]
    pub fn page_height(&self) -> f32 {
        self.fitted.get()
    }

    /// Whether any of the page's own motion is running and needs frames.
    #[must_use]
    pub fn animating(&self) -> bool {
        let now = now_ms();
        let reveal = self.reveal.get().is_some_and(|r| {
            let rows = 2 + SYSTEM_ROWS + self.feed.peek().map_or(0, |v| visible_apps(&v).len());
            now < r.start + reveal_end(rows, r.base)
        });
        let content = self
            .content_in
            .get()
            .is_some_and(|t| now < t + CONTENT_DELAY + CONTENT_IN.duration_ms);
        let menu = self
            .menu
            .borrow()
            .as_ref()
            .is_some_and(|m| !m.opened.done(now));
        let hover = self.hover.borrow().swell.values().any(|a| !a.done(now));
        let edges = self.edges.get().iter().any(|a| !a.done(now));
        reveal
            || content
            || menu
            || hover
            || edges
            || self.system.busy(now)
            || self.apps.busy(now)
            || self.loading_since.get().is_some()
    }

    #[cfg(windows)]
    /// Draws the page; before the first poll it shows the loading badge.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub fn draw(&self, cx: &DrawCx<'_>, space: &NotchSpace) -> Result<()> {
        let now = now_ms();
        self.height.set(space.height());
        let view = self.feed.latest();
        self.note_frame(now, view.is_some());
        self.draw_loading(cx, space, now)?;
        let Some(view) = view else {
            self.fitted.set(MAX_HEIGHT);
            return Ok(());
        };
        self.content_arrived(now);
        let (alpha, shift) = self.content_motion(now);
        let frame = self.frame(&view, Folds::Animated, (now, shift));
        self.scroll.set(frame.scroll);
        self.fit(frame.apps.len());
        self.icons.borrow_mut().prepare(cx.dc, &view);
        self.settle_released_drag();
        self.draw_content(&cx.faded(alpha), space, &frame)?;
        self.draw_menu(cx, space, &frame)
    }

    /// Starts the entrance when the page reappears after being off screen.
    fn note_frame(&self, now: f64, has_view: bool) {
        let gap = now - self.last_draw.replace(now);
        if gap <= ENTRY_GAP_MS {
            return;
        }
        self.scroll.set(0.0);
        self.close_menu();
        self.content_in.set(None);
        if has_view {
            self.loading_since.set(None);
            self.reveal.set(Some(Reveal {
                start: now,
                base: ENTRY_REVEAL_DELAY,
            }));
        } else {
            self.loading_since.set(Some(now));
            self.reveal.set(None);
        }
    }

    /// The first snapshot after the loading badge: the badge leaves and the rows fade up.
    fn content_arrived(&self, now: f64) {
        if self.loading_since.take().is_some() {
            self.content_in.set(Some(now));
            self.reveal.set(Some(Reveal {
                start: now,
                base: CONTENT_DELAY,
            }));
        }
    }

    /// Opacity and downward offset of the whole content while it replaces the loading badge.
    fn content_motion(&self, now: f64) -> (f32, f32) {
        let Some(start) = self.content_in.get() else {
            return (1.0, 0.0);
        };
        let mut anim = Motion::at(0.0);
        anim.run(start, (0.0, 1.0), CONTENT_IN.delayed(CONTENT_DELAY));
        let p = anim.value(now) as f32;
        (p, 10.0 * (1.0 - p))
    }

    #[cfg(windows)]
    fn draw_loading(&self, cx: &DrawCx<'_>, space: &NotchSpace, now: f64) -> Result<()> {
        let (alpha, rise, shimmer_from) = if let Some(since) = self.loading_since.get() {
            (1.0, 0.0, since)
        } else if let Some(left) = self.content_in.get() {
            let mut anim = Motion::at(1.0);
            anim.run(left, (1.0, 0.0), LOADING_OUT);
            let a = anim.value(now) as f32;
            if a <= 0.001 {
                return Ok(());
            }
            (a, -6.0 * (1.0 - a), left)
        } else {
            return Ok(());
        };
        let label = i18n::tr("audio.loading");
        let phase = (((now - shimmer_from) % SHIMMER_MS) / SHIMMER_MS) as f32;
        let at = (LOADING_CENTER.0, LOADING_CENTER.1 + rise);
        paint::loading(&cx.faded(alpha), space, (at, &label), phase)
    }

    /// Lays the page out for `view` at `(now, shift)`, with the folds as drawn or as targeted, in the
    /// notch height of the last frame.
    fn frame<'v>(&self, view: &'v MixerView, folds: Folds, (now, shift): (f64, f32)) -> Frame<'v> {
        let apps = visible_apps(view);
        let (system_open, apps_open) = match folds {
            Folds::Animated => (self.system.at(now), self.apps.at(now)),
            Folds::Target => (self.system.target(), self.apps.target()),
        };
        let sections = Sections {
            apps: apps.len(),
            system_open,
            apps_open,
        };
        let viewport = Viewport::new(self.height.get(), sections.content_height());
        let scroll = viewport.clamp(self.scroll.get());
        Frame {
            view,
            apps,
            sections,
            viewport,
            scroll,
            now,
            shift,
        }
    }

    /// The notch height fitting the content once its sections finish folding (C# `FitHeightRequested`);
    /// the shell reads it through [`Self::page_height`].
    fn fit(&self, apps: usize) {
        let target = Sections {
            apps,
            system_open: self.system.target(),
            apps_open: self.apps.target(),
        };
        self.fitted.set(target.fit_height());
    }

    #[cfg(windows)]
    fn draw_content(&self, cx: &DrawCx<'_>, space: &NotchSpace, frame: &Frame<'_>) -> Result<()> {
        let band = frame.band();
        let edges = self.edge_fades(frame);
        let clip = paint::rect(space.rect((0.0, band.0), (PAGE_WIDTH, frame.viewport.height)));
        paint::masked(cx, clip, edges, || {
            self.draw_system(cx, space, frame)?;
            self.draw_apps(cx, space, frame)
        })?;
        match frame.viewport.thumb(frame.scroll) {
            Some((top, height)) => paint::scrollbar(cx, space, band.0 + top, height),
            None => Ok(()),
        }
    }

    /// Opacity of the viewport's top and bottom edges: they fade out while content is hidden past them.
    fn edge_fades(&self, frame: &Frame<'_>) -> (f32, f32) {
        let hidden = frame.viewport.hidden_edges(frame.scroll);
        let mut edges = self.edges.get();
        for (edge, hide) in edges.iter_mut().zip([hidden.0, hidden.1]) {
            let target = if hide { 0.0 } else { 1.0 };
            if (edge.target() - target).abs() > f64::EPSILON {
                edge.to(frame.now, target, EDGE_FADE);
            }
        }
        self.edges.set(edges);
        (
            edges[0].value(frame.now) as f32,
            edges[1].value(frame.now) as f32,
        )
    }

    /// Opacity and rise of revealed element `index` (headers and rows, top to bottom).
    fn reveal_at(&self, index: usize, now: f64) -> (f32, f32) {
        let Some(reveal) = self.reveal.get() else {
            return (1.0, 0.0);
        };
        let begin = reveal.start + reveal_delay(index, reveal.base);
        let p = Ease::ExpOut(5.0).apply((now - begin) / REVEAL_MS);
        (p as f32, (REVEAL_RISE * (1.0 - p)) as f32)
    }

    #[cfg(windows)]
    fn draw_system(&self, cx: &DrawCx<'_>, space: &NotchSpace, frame: &Frame<'_>) -> Result<()> {
        let (alpha, rise) = self.reveal_at(0, frame.now);
        let (title, device, volume) = (
            i18n::tr("audio.system"),
            i18n::tr("audio.device"),
            i18n::tr("audio.volume"),
        );
        let header = HeaderPaint {
            y: frame.y(Sections::system_header()) + rise,
            title: &title,
            volume: Some(&volume),
            device: &device,
            open: frame.sections.system_open,
        };
        paint::header(&cx.faded(alpha), space, &header)?;
        let open = frame.sections.system_open;
        if open <= 0.001 {
            return Ok(());
        }
        let top = frame.y(Sections::system_rows_top());
        let panel = paint::rect(space.rect(
            (0.0, top),
            (PAGE_WIDTH, frame.sections.system_rows_height()),
        ));
        let rows = cx.faded(open);
        cx.clipped(panel, || {
            for (i, row) in system_rows(frame.view).iter().enumerate() {
                self.draw_system_row(&rows, space, (frame, i, row))?;
            }
            Ok(())
        })
    }

    #[cfg(windows)]
    fn draw_system_row(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        (frame, index, row): (&Frame<'_>, usize, &SystemRow<'_>),
    ) -> Result<()> {
        let (alpha, rise) = self.reveal_at(1 + index, frame.now);
        let y = frame.system_row(index) + rise;
        if !frame.row_visible(y) {
            return Ok(());
        }
        let cx = cx.faded(alpha);
        let (volume, muted) = self.shown(row.target, row.volume, row.muted);
        paint::path_icon(&cx, space, row.icon, y)?;
        let label = i18n::tr(row.label);
        let hover = self.swell(row.target, frame.now);
        let paint_row = RowPaint {
            y,
            label: &label,
            label_max: SYSTEM_NAME_MAX,
            level: level(volume, muted),
            muted,
            hover,
        };
        paint::volume_row(&cx, space, &paint_row)?;
        let name = default_name(row.devices, &i18n::tr(row.fallback));
        let pill = PillPaint {
            y,
            icon: PillIcon::Path(row.icon),
            label: &name,
            interactive: !row.devices.is_empty(),
            hovered: self.hover.borrow().pill == Some(row.target),
        };
        paint::device_pill(&cx, space, &pill)
    }

    #[cfg(windows)]
    fn draw_apps(&self, cx: &DrawCx<'_>, space: &NotchSpace, frame: &Frame<'_>) -> Result<()> {
        let header_index = 1 + if self.system.open.get() {
            SYSTEM_ROWS
        } else {
            0
        };
        let (alpha, rise) = self.reveal_at(header_index, frame.now);
        let (title, device) = (i18n::tr("audio.applications"), i18n::tr("audio.redirectTo"));
        let header = HeaderPaint {
            y: frame.y(frame.sections.apps_header()) + rise,
            title: &title,
            volume: None,
            device: &device,
            open: frame.sections.apps_open,
        };
        paint::header(&cx.faded(alpha), space, &header)?;
        let open = frame.sections.apps_open;
        if open <= 0.001 {
            return Ok(());
        }
        let top = frame.y(frame.sections.app_rows_top());
        let panel =
            paint::rect(space.rect((0.0, top), (PAGE_WIDTH, frame.sections.app_rows_height())));
        let rows = cx.faded(open);
        let no_redirect = i18n::tr("audio.noRedirect");
        cx.clipped(panel, || {
            for (i, session) in frame.apps.iter().enumerate() {
                let index = header_index + 1 + i;
                self.draw_app_row(&rows, space, (frame, (i, index), session, &no_redirect))?;
            }
            Ok(())
        })
    }

    #[cfg(windows)]
    fn draw_app_row(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        (frame, (row, index), session, no_redirect): (
            &Frame<'_>,
            (usize, usize),
            &AudioSessionInfo,
            &str,
        ),
    ) -> Result<()> {
        let (alpha, rise) = self.reveal_at(index, frame.now);
        let y = frame.app_row(row) + rise;
        if !frame.row_visible(y) {
            return Ok(());
        }
        let cx = cx.faded(alpha);
        let target = VolumeTarget::Session(session.process_id);
        let (volume, muted) = self.shown(target, session.volume, session.is_muted);
        let bitmap = match session.exe_path.as_deref() {
            Some(exe) => self.icon_bitmap(&cx, exe)?,
            None => None,
        };
        paint::app_icon(&cx, space, bitmap.as_ref(), y)?;
        let hover = self.swell(target, frame.now);
        let paint_row = RowPaint {
            y,
            label: &session.display_name,
            label_max: APP_NAME_MAX,
            level: level(volume, muted),
            muted,
            hover,
        };
        paint::volume_row(&cx, space, &paint_row)?;
        let pill = PillPaint {
            y,
            icon: PillIcon::Redirect,
            label: no_redirect,
            interactive: false,
            hovered: false,
        };
        paint::device_pill(&cx, space, &pill)
    }

    #[cfg(windows)]
    fn icon_bitmap(&self, cx: &DrawCx<'_>, exe: &str) -> Result<Option<ID2D1Bitmap1>> {
        let mut icons = self.icons.borrow_mut();
        if let Some(bitmap) = icons.bitmaps.get(exe) {
            return Ok(bitmap.clone());
        }
        let bitmap = match self.feed.icon(exe) {
            IconLookup::Pending => return Ok(None),
            IconLookup::Missing => None,
            IconLookup::Ready(icon) => Some(app_icon::upload(cx.dc, &icon)?),
        };
        icons.bitmaps.insert(exe.to_owned(), bitmap.clone());
        Ok(bitmap)
    }

    /// Page y of the top of the menu opened from the system row of `target`.
    fn menu_top(frame: &Frame<'_>, target: VolumeTarget) -> f32 {
        let index = usize::from(target == VolumeTarget::Input);
        frame.system_row(index) + PILL_SIZE.1 / 2.0 + MENU_GAP
    }

    #[cfg(windows)]
    /// Draws the open menu from the devices of the latest poll; it closes once no device is left.
    fn draw_menu(&self, cx: &DrawCx<'_>, space: &NotchSpace, frame: &Frame<'_>) -> Result<()> {
        let mut slot = self.menu.borrow_mut();
        let Some(menu) = slot.as_ref() else {
            return Ok(());
        };
        let devices = devices_of(frame.view, menu.target);
        if devices.is_empty() {
            *slot = None;
            return Ok(());
        }
        let paint_menu = MenuPaint {
            top: Self::menu_top(frame, menu.target),
            devices,
            hovered: menu.hovered.filter(|&i| i < devices.len()),
            open: menu.opened.value(frame.now) as f32,
        };
        paint::menu(cx, space, &paint_menu)
    }

    /// Hover emphasis of the slider of `target`.
    fn swell(&self, target: VolumeTarget, now: f64) -> f32 {
        self.hover
            .borrow()
            .swell
            .get(&target)
            .map_or(0.0, |a| a.value(now) as f32)
    }

    /// The volume and mute shown for `target`: the value the user just set, or the polled one.
    fn shown(&self, target: VolumeTarget, volume: f32, muted: bool) -> (f32, bool) {
        let pending = self.pending.borrow();
        match pending.get(&target) {
            Some(p) if p.until > Instant::now() => {
                (p.volume.unwrap_or(volume), p.muted.unwrap_or(muted))
            }
            _ => (volume, muted),
        }
    }

    fn note(&self, target: VolumeTarget, volume: Option<f32>, muted: Option<bool>) {
        let now = Instant::now();
        let until = now + HOLD;
        let mut pending = self.pending.borrow_mut();
        pending.retain(|_, p| p.until > now);
        let entry = pending.entry(target).or_insert(Pending {
            volume: None,
            muted: None,
            until,
        });
        if volume.is_some() {
            entry.volume = volume;
        }
        if muted.is_some() {
            entry.muted = muted;
        }
        entry.until = until;
    }

    /// Sets the volume of `target` to `ratio` (`0..=1`) and shows it until the poll catches up. A
    /// positive application volume also unmutes it in the mixer, so the page shows it unmuted.
    pub(super) fn set_volume(&self, target: VolumeTarget, ratio: f32) {
        let unmutes = matches!(target, VolumeTarget::Session(_)) && ratio > 0.001;
        self.note(target, Some(ratio), unmutes.then_some(false));
        self.feed.write(MixerWrite::Volume(target, ratio));
    }

    fn toggle_mute(&self, target: VolumeTarget, muted_now: bool) {
        self.note(target, None, Some(!muted_now));
        self.feed.write(MixerWrite::Mute(target));
        log::info("AUDIO", &format!("{target:?} mute -> {}", !muted_now));
    }

    /// A press on a slider or the scrollbar thumb starts a drag; `None` leaves the press a click.
    #[must_use]
    pub fn press_drag(&self, x: f32, y: f32) -> Option<Box<dyn Drag>> {
        if self.menu.borrow().is_some() {
            return None;
        }
        let view = self.feed.latest()?;
        let frame = self.hit_frame(&view);
        if !frame.visible(y) {
            return None;
        }
        Self::press_thumb(&frame, x, y).or_else(|| {
            let target = self.slider_at(&frame, x, y)?;
            self.drag.held.set(Some(target));
            self.drag.released.set(false);
            let state = Rc::clone(&self.drag);
            Some(Box::new(VolumeDrag { target, state }) as Box<dyn Drag>)
        })
    }

    /// The frame the pointer is tested against: the sections where they are heading.
    fn hit_frame<'v>(&self, view: &'v MixerView) -> Frame<'v> {
        self.frame(view, Folds::Target, (now_ms(), 0.0))
    }

    fn press_thumb(frame: &Frame<'_>, x: f32, y: f32) -> Option<Box<dyn Drag>> {
        let viewport = frame.viewport;
        let (top, height) = viewport.thumb(frame.scroll)?;
        let thumb_top = frame.band().0 + top;
        let hit = (SCROLLBAR.0 - 4.0..=SCROLLBAR.0 + SCROLLBAR.1 + 4.0).contains(&x)
            && (thumb_top..=thumb_top + height).contains(&y);
        hit.then(|| {
            Box::new(ScrollDrag {
                grab: y - thumb_top,
                viewport,
            }) as Box<dyn Drag>
        })
    }

    /// The slider under `(x, y)`, among the rows of open sections inside the viewport.
    fn slider_at(&self, frame: &Frame<'_>, x: f32, y: f32) -> Option<VolumeTarget> {
        self.row_at(frame, y, |row_y| in_slider(x, y, row_y))
    }

    /// The target of the first visible row whose center passes `hit`.
    fn row_at(&self, frame: &Frame<'_>, y: f32, hit: impl Fn(f32) -> bool) -> Option<VolumeTarget> {
        if !frame.visible(y) {
            return None;
        }
        if self.system.open.get() {
            let found = [VolumeTarget::Output, VolumeTarget::Input]
                .into_iter()
                .enumerate()
                .find(|&(i, _)| hit(frame.system_row(i)));
            if let Some((_, target)) = found {
                return Some(target);
            }
        }
        if !self.apps.open.get() {
            return None;
        }
        frame
            .apps
            .iter()
            .enumerate()
            .find(|&(i, _)| hit(frame.app_row(i)))
            .map(|(_, s)| VolumeTarget::Session(s.process_id))
    }

    /// Handles a click (a press released without a drag). Returns whether the page used it.
    #[must_use]
    pub fn click(&self, x: f32, y: f32) -> bool {
        let Some(view) = self.feed.latest() else {
            return false;
        };
        let frame = self.hit_frame(&view);
        if self.menu.borrow().is_some() {
            return self.click_menu(&frame, x, y);
        }
        if self.click_header(&frame, x, y) {
            return true;
        }
        if let Some(target) = self.row_at(&frame, y, |row_y| in_speaker(x, y, row_y)) {
            self.toggle_mute(target, self.muted_now(&view, target));
            return true;
        }
        self.click_pill(&frame, x, y)
    }

    fn muted_now(&self, view: &MixerView, target: VolumeTarget) -> bool {
        let polled = match target {
            VolumeTarget::Output => (view.snapshot.master, view.master_muted),
            VolumeTarget::Input => (view.snapshot.capture, view.capture_muted),
            VolumeTarget::Session(pid) => view
                .snapshot
                .sessions
                .iter()
                .find(|s| s.process_id == pid && !s.is_system_sounds)
                .map_or((0.0, false), |s| (s.volume, s.is_muted)),
        };
        self.shown(target, polled.0, polled.1).1
    }

    /// Clicks on a section's chevron and title fold or unfold that section.
    fn click_header(&self, frame: &Frame<'_>, x: f32, y: f32) -> bool {
        if !(10.0..=200.0).contains(&x) || !frame.visible(y) {
            return false;
        }
        let near = |center: f32| (center - 12.0..=center + 12.0).contains(&y);
        let section = if near(frame.y(Sections::system_header())) {
            &self.system
        } else if near(frame.y(frame.sections.apps_header())) {
            &self.apps
        } else {
            return false;
        };
        section.toggle(frame.now);
        true
    }

    fn click_pill(&self, frame: &Frame<'_>, x: f32, y: f32) -> bool {
        if !self.system.open.get() || !frame.visible(y) {
            return false;
        }
        let target = [VolumeTarget::Output, VolumeTarget::Input]
            .into_iter()
            .enumerate()
            .find(|&(i, _)| in_pill(x, y, frame.system_row(i)))
            .map(|(_, target)| target);
        let Some(target) = target.filter(|&t| !devices_of(frame.view, t).is_empty()) else {
            return false;
        };
        let mut opened = Motion::at(0.0);
        opened.run(frame.now, (0.0, 1.0), MENU_OPEN);
        *self.menu.borrow_mut() = Some(DeviceMenu {
            target,
            opened,
            hovered: None,
        });
        true
    }

    /// The menu item under `(x, y)`.
    fn menu_item(frame: &Frame<'_>, target: VolumeTarget, (x, y): (f32, f32)) -> Option<usize> {
        let top = Self::menu_top(frame, target) + MENU_INSET;
        if !(PILL_LEFT..=PILL_LEFT + PILL_SIZE.0).contains(&x) || y < top {
            return None;
        }
        let index = ((y - top) / MENU_ITEM) as usize;
        (index < devices_of(frame.view, target).len()).then_some(index)
    }

    /// While the device menu is open every click is consumed: an item picks that device, anything else
    /// closes the menu.
    fn click_menu(&self, frame: &Frame<'_>, x: f32, y: f32) -> bool {
        let Some(menu) = self.menu.borrow_mut().take() else {
            return false;
        };
        let devices = devices_of(frame.view, menu.target);
        if let Some(device) =
            Self::menu_item(frame, menu.target, (x, y)).and_then(|i| devices.get(i))
        {
            log::info(
                "AUDIO",
                &format!("default device -> {}", device.friendly_name),
            );
            self.feed.write(match menu.target {
                VolumeTarget::Input => MixerWrite::InputDevice(device.id.clone()),
                _ => MixerWrite::OutputDevice(device.id.clone()),
            });
        }
        true
    }

    /// Scrolls the content by `steps` notches (positive = up) when the pointer is over it.
    #[must_use]
    pub fn wheel(&self, x: f32, y: f32, steps: f32) -> bool {
        if self.menu.borrow().is_some() || !(0.0..=PAGE_WIDTH).contains(&x) {
            return false;
        }
        let Some(view) = self.feed.latest() else {
            return false;
        };
        let frame = self.hit_frame(&view);
        if !frame.visible(y) {
            return false;
        }
        let next = frame.viewport.clamp(frame.scroll - steps * WHEEL_STEP);
        self.scroll.set(next);
        (next - frame.scroll).abs() > f32::EPSILON
    }

    /// The pointer moved to `(x, y)`: swell the slider under it, light the pill under it, track the
    /// menu item under it. Returns whether anything changed.
    pub fn hover(&self, x: f32, y: f32) -> bool {
        self.hover.borrow_mut().at = Some((x, y));
        let Some(view) = self.feed.peek() else {
            return false;
        };
        let frame = self.hit_frame(&view);
        if let Some(menu) = self.menu.borrow_mut().as_mut() {
            let item = Self::menu_item(&frame, menu.target, (x, y));
            return std::mem::replace(&mut menu.hovered, item) != item;
        }
        let slider = self
            .drag
            .held
            .get()
            .or_else(|| self.slider_at(&frame, x, y));
        let pill = if self.system.open.get() && frame.visible(y) {
            [VolumeTarget::Output, VolumeTarget::Input]
                .into_iter()
                .enumerate()
                .find(|&(i, t)| {
                    in_pill(x, y, frame.system_row(i)) && !devices_of(&view, t).is_empty()
                })
                .map(|(_, t)| t)
        } else {
            None
        };
        self.set_hover(slider, pill, frame.now)
    }

    /// The pointer left the notch. Returns whether anything changed.
    pub fn leave(&self) -> bool {
        self.hover.borrow_mut().at = None;
        if let Some(menu) = self.menu.borrow_mut().as_mut() {
            return menu.hovered.take().is_some();
        }
        self.set_hover(self.drag.held.get(), None, now_ms())
    }

    fn set_hover(
        &self,
        slider: Option<VolumeTarget>,
        pill: Option<VolumeTarget>,
        now: f64,
    ) -> bool {
        let mut hover = self.hover.borrow_mut();
        let pill_changed = std::mem::replace(&mut hover.pill, pill) != pill;
        let before = std::mem::replace(&mut hover.slider, slider);
        if before == slider {
            return pill_changed;
        }
        if let Some(old) = before {
            hover
                .swell
                .entry(old)
                .or_insert(Motion::at(0.0))
                .to(now, 0.0, HOVER_OUT);
        }
        if let Some(new) = slider {
            hover
                .swell
                .entry(new)
                .or_insert(Motion::at(0.0))
                .to(now, 1.0, HOVER_IN);
        }
        hover.swell.retain(|_, a| a.target() > 0.0 || !a.done(now));
        true
    }

    /// Once a slider drag ends, the slider shrinks back unless the pointer is still over it (C# checks
    /// `IsMouseOver` on release).
    fn settle_released_drag(&self) {
        if !self.drag.released.replace(false) {
            return;
        }
        let at = self.hover.borrow().at;
        match at {
            Some((x, y)) => self.hover(x, y),
            None => self.leave(),
        };
    }
}
