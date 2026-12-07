//! The Audio mixer page on Slint: output and input devices, per-application volumes, device pickers and app icons.
//!
//! Layout and motion are those of the Direct2D page (`widgets/audio_page.rs`, C# `AudioMixerView`): both sections
//! scroll together in one viewport with fading edges, the notch fits its height to the content, rows fade up in a
//! stagger when the page appears, sections fold with an animated chevron, sliders swell under the pointer and the
//! device menu drops in. [`Mixer`] keeps that state and lays every element out in page DIPs; `ui/notch/pages/audio.slint`
//! only draws what [`Out`] holds. Pointer input comes through `AudioBridge.pointer`: the model hit-tests its own layout
//! (as the old page did) and hands a press that lands on nothing of the page back to the shell, so the notch collapses,
//! expands or drags as it always did. Changes go to the mixer worker in [`AudioFeed`]; the page keeps the value it
//! shows while a slider is held and just after, so the poll does not pull a slider back under the pointer.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use vnotch_core::audio::mixer::{AudioDeviceInfo, AudioMixerSnapshot, AudioSessionInfo};
use vnotch_core::platform::shell_state::NotchView;

use super::{NotchPage, PageCx};
use crate::app_icon::RgbaIcon;
use crate::audio_feed::{AudioFeed, IconLookup, MixerView, MixerWrite, VolumeTarget};
use crate::easing::{Anim, Ease, Motion, now_ms};
use crate::notch_ui::bridge::Wake;
use crate::slint_ui::generated::{
    AudioBridge, AudioHeaderData, AudioMenuItem, AudioRowData, NotchBridge,
};
use crate::widgets::audio_layout::{
    MAX_HEIGHT, MENU_GAP, MENU_INSET, MENU_ITEM, PAGE_WIDTH, PILL_LEFT, PILL_SIZE, REVEAL_MS,
    REVEAL_RISE, ROW_PITCH, SCROLLBAR, SLIDER, SYSTEM_ROWS, Sections, VIEWPORT_TOP, Viewport,
    reveal_delay, reveal_end, row_center,
};
use crate::{i18n, icon_data, log};

/// How long a value the user just set stays on screen ahead of the poll.
const HOLD_MS: f64 = 1_200.0;
/// A gap between two syncs longer than this means the page was off screen and is appearing again.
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
/// WPF scrolls three 16-DIP lines per wheel notch.
const WHEEL_STEP: f32 = 48.0;
/// Slint's winit backend reports one wheel notch as 60 logical pixels.
const WHEEL_NOTCH_PX: f32 = 60.0;
/// Widest application name (C# `MaxWidth = 130`).
const APP_NAME_MAX: f32 = 130.0;
/// Widest system row label.
const SYSTEM_NAME_MAX: f32 = 160.0;
/// How often the page looks at the mixer poll while nothing animates.
const POLL_LOOK: Duration = Duration::from_millis(250);

/// A volume or mute value shown in place of the polled one until `until` (ms on the [`now_ms`] clock).
#[derive(Clone, Copy)]
struct Pending {
    volume: Option<f32>,
    muted: Option<bool>,
    until: f64,
}

/// The device menu open under one of the system rows. Its devices are read from every new poll, so a device plugged in
/// or removed while it is open shows up at once.
struct DeviceMenu {
    target: VolumeTarget,
    opened: Motion,
    hovered: Option<usize>,
}

/// One foldable section: whether it is open and its fold animation (`0` closed, `1` open).
struct Section {
    open: bool,
    fold: Motion,
}

impl Section {
    fn new() -> Self {
        Self {
            open: true,
            fold: Motion::at(1.0),
        }
    }

    fn at(&self, now: f64) -> f32 {
        self.fold.value(now) as f32
    }

    fn target(&self) -> f32 {
        f32::from(u8::from(self.open))
    }

    fn toggle(&mut self, now: f64) {
        self.open = !self.open;
        self.fold
            .to(now, f64::from(u8::from(self.open)), SECTION_TOGGLE);
    }

    fn busy(&self, now: f64) -> bool {
        !self.fold.done(now)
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

/// A pointer drag in progress: a slider that sets one volume while the pointer moves (it stays swollen until the drag
/// ends), or the scrollbar thumb.
#[derive(Clone, Copy)]
enum Drag {
    Volume(VolumeTarget),
    Scroll {
        /// Pointer offset inside the thumb when the drag began.
        grab: f32,
        viewport: Viewport,
    },
}

/// Which section a header click folds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Which {
    System,
    Apps,
}

/// What a click would do; decided on press (to know whether the page owns it) and carried out on release.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    /// A click while the device menu is open: an item picks that device, anything else closes the menu.
    Menu,
    Fold(Which),
    Mute(VolumeTarget),
    OpenMenu(VolumeTarget),
}

/// Where the mixer data comes from: the live worker, or a fixed view (offscreen snapshots and tests) whose writes are
/// kept instead of sent.
enum Link {
    Live(AudioFeed),
    Fixed {
        view: Arc<MixerView>,
        writes: Vec<MixerWrite>,
    },
}

impl Link {
    /// The latest view; asking keeps the worker polling.
    fn latest(&self) -> Option<Arc<MixerView>> {
        match self {
            Self::Live(feed) => feed.latest(),
            Self::Fixed { view, .. } => Some(Arc::clone(view)),
        }
    }

    /// The latest view without asking the worker to poll.
    fn peek(&self) -> Option<Arc<MixerView>> {
        match self {
            Self::Live(feed) => feed.peek(),
            Self::Fixed { view, .. } => Some(Arc::clone(view)),
        }
    }

    fn write(&mut self, write: MixerWrite) {
        match self {
            Self::Live(feed) => feed.write(write),
            Self::Fixed { writes, .. } => writes.push(write),
        }
    }

    fn icon(&self, exe: &str) -> IconLookup {
        match self {
            Self::Live(feed) => feed.icon(exe),
            Self::Fixed { .. } => IconLookup::Missing,
        }
    }
}

/// Everything one layout is made from.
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

/// Which fold state a frame is laid out with: drawing follows the fold animation, the pointer the state the sections
/// are heading to.
#[derive(Clone, Copy)]
enum Folds {
    Animated,
    Target,
}

/// A system row's target, icon kind, label keys and device list with the values it shows.
struct SystemRow<'a> {
    target: VolumeTarget,
    kind: i32,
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
            kind: 0,
            label: "audio.output",
            fallback: "audio.speakers",
            devices: &view.snapshot.output,
            volume: view.snapshot.master,
            muted: view.master_muted,
        },
        SystemRow {
            target: VolumeTarget::Input,
            kind: 1,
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

/// A section header as laid out.
#[derive(Debug, Clone, PartialEq)]
struct HeaderOut {
    y: f32,
    alpha: f32,
    title: String,
    volume: Option<String>,
    device: String,
    open: f32,
}

/// A volume row as laid out.
struct RowOut {
    y: f32,
    alpha: f32,
    /// 0 output, 1 input, 2 application.
    kind: i32,
    label: String,
    label_max: f32,
    percent: String,
    muted: bool,
    fill_w: f32,
    thumb_x: f32,
    hover: f32,
    exe: Option<String>,
    icon: Option<Arc<RgbaIcon>>,
    pill_label: String,
    pill_interactive: bool,
    pill_hovered: bool,
}

/// The scrolled content as laid out.
struct ContentOut {
    system: HeaderOut,
    apps: HeaderOut,
    /// Page y and height of each rows panel; zero height while the section is folded.
    system_panel: (f32, f32),
    apps_panel: (f32, f32),
    system_rows: Vec<RowOut>,
    app_rows: Vec<RowOut>,
    viewport_h: f32,
    edges: (f32, f32),
    /// Top (relative to the viewport) and height of the scrollbar thumb.
    thumb: Option<(f32, f32)>,
}

/// The loading badge as laid out.
struct LoadingOut {
    alpha: f32,
    rise: f32,
    phase: f32,
    label: String,
}

/// The open device menu as laid out.
struct MenuOut {
    top: f32,
    open: f32,
    /// Name, whether it is the default device, whether the pointer is over it.
    items: Vec<(String, bool, bool)>,
}

/// One frame of the page: what to draw, how tall the notch should be, and whether anything moves.
struct Out {
    loading: Option<LoadingOut>,
    content: Option<ContentOut>,
    menu: Option<MenuOut>,
    fit: f32,
    animating: bool,
}

/// Audio page state: the mixer link, values in flight, the open device menu, the section folds, the scroll position
/// and the motion in progress.
struct Mixer {
    link: Link,
    pending: HashMap<VolumeTarget, Pending>,
    menu: Option<DeviceMenu>,
    system: Section,
    apps: Section,
    scroll: f32,
    last_draw: f64,
    loading_since: Option<f64>,
    content_in: Option<f64>,
    reveal: Option<Reveal>,
    hover: Hover,
    drag: Option<Drag>,
    /// A press landed on a control the page owns and is waiting for its release.
    armed: bool,
    /// A press landed on nothing of the page and was handed to the shell; its moves and release follow.
    forwarded: bool,
    edges: [Motion; 2],
    fitted: f32,
    /// Notch height (DIPs) at the last sync; the pointer is tested against that layout.
    height: f32,
}

impl Mixer {
    fn new(link: Link) -> Self {
        Self {
            link,
            pending: HashMap::new(),
            menu: None,
            system: Section::new(),
            apps: Section::new(),
            scroll: 0.0,
            last_draw: f64::NEG_INFINITY,
            loading_since: None,
            content_in: None,
            reveal: None,
            hover: Hover::default(),
            drag: None,
            armed: false,
            forwarded: false,
            edges: [Motion::at(1.0), Motion::at(1.0)],
            fitted: MAX_HEIGHT,
            height: MAX_HEIGHT,
        }
    }

    /// The page left or came back: whatever was open ends, and the next sync plays the entrance.
    fn reset(&mut self) {
        self.menu = None;
        self.drag = None;
        self.armed = false;
        self.forwarded = false;
        self.last_draw = f64::NEG_INFINITY;
    }

    /// Lays the page out for `view` at `(now, shift)`, with the folds as drawn or as targeted, in the notch height of
    /// the last sync.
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
        let viewport = Viewport::new(self.height, sections.content_height());
        let scroll = viewport.clamp(self.scroll);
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

    /// The frame the pointer is tested against: the sections where they are heading.
    fn hit_frame<'v>(&self, view: &'v MixerView, now: f64) -> Frame<'v> {
        self.frame(view, Folds::Target, (now, 0.0))
    }

    /// The volume and mute shown for `target`: the value the user just set, or the polled one.
    fn shown(&self, target: VolumeTarget, (volume, muted): (f32, bool), now: f64) -> (f32, bool) {
        match self.pending.get(&target) {
            Some(p) if p.until > now => (p.volume.unwrap_or(volume), p.muted.unwrap_or(muted)),
            _ => (volume, muted),
        }
    }

    fn note(
        &mut self,
        target: VolumeTarget,
        (volume, muted): (Option<f32>, Option<bool>),
        now: f64,
    ) {
        let until = now + HOLD_MS;
        self.pending.retain(|_, p| p.until > now);
        let entry = self.pending.entry(target).or_insert(Pending {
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

    /// Sets the volume of `target` to `ratio` (`0..=1`) and shows it until the poll catches up. A positive application
    /// volume also unmutes it in the mixer, so the page shows it unmuted.
    fn set_volume(&mut self, target: VolumeTarget, ratio: f32, now: f64) {
        let unmutes = matches!(target, VolumeTarget::Session(_)) && ratio > 0.001;
        self.note(target, (Some(ratio), unmutes.then_some(false)), now);
        self.link.write(MixerWrite::Volume(target, ratio));
    }

    fn toggle_mute(&mut self, target: VolumeTarget, muted_now: bool, now: f64) {
        self.note(target, (None, Some(!muted_now)), now);
        self.link.write(MixerWrite::Mute(target));
        log::info("AUDIO", &format!("{target:?} mute -> {}", !muted_now));
    }

    fn muted_now(&self, view: &MixerView, target: VolumeTarget, now: f64) -> bool {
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
        self.shown(target, polled, now).1
    }

    /// The target of the first visible row whose center passes `hit`.
    fn row_at(&self, frame: &Frame<'_>, y: f32, hit: impl Fn(f32) -> bool) -> Option<VolumeTarget> {
        if !frame.visible(y) {
            return None;
        }
        if self.system.open {
            let found = [VolumeTarget::Output, VolumeTarget::Input]
                .into_iter()
                .enumerate()
                .find(|&(i, _)| hit(frame.system_row(i)));
            if let Some((_, target)) = found {
                return Some(target);
            }
        }
        if !self.apps.open {
            return None;
        }
        frame
            .apps
            .iter()
            .enumerate()
            .find(|&(i, _)| hit(frame.app_row(i)))
            .map(|(_, s)| VolumeTarget::Session(s.process_id))
    }

    /// The system row's device pill under `(x, y)` that has devices to pick from.
    fn pill_at(&self, frame: &Frame<'_>, x: f32, y: f32) -> Option<VolumeTarget> {
        if !self.system.open || !frame.visible(y) {
            return None;
        }
        [VolumeTarget::Output, VolumeTarget::Input]
            .into_iter()
            .enumerate()
            .find(|&(i, t)| {
                in_pill(x, y, frame.system_row(i)) && !devices_of(frame.view, t).is_empty()
            })
            .map(|(_, target)| target)
    }

    /// Clicks on a section's chevron and title fold or unfold that section.
    fn header_at(frame: &Frame<'_>, x: f32, y: f32) -> Option<Which> {
        if !(10.0..=200.0).contains(&x) || !frame.visible(y) {
            return None;
        }
        let near = |center: f32| (center - 12.0..=center + 12.0).contains(&y);
        if near(frame.y(Sections::system_header())) {
            Some(Which::System)
        } else if near(frame.y(frame.sections.apps_header())) {
            Some(Which::Apps)
        } else {
            None
        }
    }

    /// What a click at `(x, y)` does, if the page takes it.
    fn click_action(&self, frame: &Frame<'_>, x: f32, y: f32) -> Option<Action> {
        if self.menu.is_some() {
            return Some(Action::Menu);
        }
        if let Some(which) = Self::header_at(frame, x, y) {
            return Some(Action::Fold(which));
        }
        if let Some(target) = self.row_at(frame, y, |row_y| in_speaker(x, y, row_y)) {
            return Some(Action::Mute(target));
        }
        self.pill_at(frame, x, y).map(Action::OpenMenu)
    }

    /// Page y of the top of the menu opened from the system row of `target`.
    fn menu_top(frame: &Frame<'_>, target: VolumeTarget) -> f32 {
        let index = usize::from(target == VolumeTarget::Input);
        frame.system_row(index) + PILL_SIZE.1 / 2.0 + MENU_GAP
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

    /// Carries a click out.
    fn perform(&mut self, action: Action, frame: &Frame<'_>, (x, y): (f32, f32)) {
        let now = frame.now;
        match action {
            Action::Menu => self.click_menu(frame, (x, y)),
            Action::Fold(Which::System) => self.system.toggle(now),
            Action::Fold(Which::Apps) => self.apps.toggle(now),
            Action::Mute(target) => {
                let muted = self.muted_now(frame.view, target, now);
                self.toggle_mute(target, muted, now);
            }
            Action::OpenMenu(target) => {
                let mut opened = Motion::at(0.0);
                opened.run(now, (0.0, 1.0), MENU_OPEN);
                self.menu = Some(DeviceMenu {
                    target,
                    opened,
                    hovered: None,
                });
            }
        }
    }

    /// While the device menu is open every click is consumed: an item picks that device, anything else closes the menu.
    fn click_menu(&mut self, frame: &Frame<'_>, (x, y): (f32, f32)) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        let devices = devices_of(frame.view, menu.target);
        if let Some(device) =
            Self::menu_item(frame, menu.target, (x, y)).and_then(|i| devices.get(i))
        {
            log::info(
                "AUDIO",
                &format!("default device -> {}", device.friendly_name),
            );
            self.link.write(match menu.target {
                VolumeTarget::Input => MixerWrite::InputDevice(device.id.clone()),
                _ => MixerWrite::OutputDevice(device.id.clone()),
            });
        }
    }

    /// The scrollbar thumb under `(x, y)`, as a drag.
    fn thumb_at(frame: &Frame<'_>, x: f32, y: f32) -> Option<Drag> {
        let viewport = frame.viewport;
        let (top, height) = viewport.thumb(frame.scroll)?;
        let thumb_top = frame.band().0 + top;
        let hit = (SCROLLBAR.0 - 4.0..=SCROLLBAR.0 + SCROLLBAR.1 + 4.0).contains(&x)
            && (thumb_top..=thumb_top + height).contains(&y);
        hit.then_some(Drag::Scroll {
            grab: y - thumb_top,
            viewport,
        })
    }

    /// A press at `(x, y)`: starts a slider or scrollbar drag, or arms a click. Returns whether the page owns the press;
    /// otherwise the shell gets it.
    fn press(&mut self, (x, y): (f32, f32), now: f64) -> bool {
        let Some(view) = self.link.latest() else {
            return false;
        };
        let frame = self.hit_frame(&view, now);
        if self.menu.is_none() && frame.visible(y) {
            let drag = Self::thumb_at(&frame, x, y).or_else(|| {
                self.row_at(&frame, y, |row_y| in_slider(x, y, row_y))
                    .map(Drag::Volume)
            });
            if let Some(drag) = drag {
                self.drag = Some(drag);
                if let Drag::Volume(target) = drag {
                    self.hover.slider = Some(target);
                }
                self.drag_to((x, y), now);
                return true;
            }
        }
        self.armed = self.click_action(&frame, x, y).is_some();
        self.armed
    }

    /// The pointer moved while a drag is held.
    fn drag_to(&mut self, (x, y): (f32, f32), now: f64) {
        match self.drag {
            Some(Drag::Volume(target)) => self.set_volume(target, SLIDER.ratio_at(x), now),
            Some(Drag::Scroll { grab, viewport }) => {
                self.scroll = viewport.offset_for_thumb(y - grab - VIEWPORT_TOP);
            }
            None => {}
        }
    }

    /// The left button went up at `(x, y)`: a drag ends (a slider shrinks back unless the pointer is still over it), or
    /// an armed click is carried out.
    fn release(&mut self, (x, y): (f32, f32), now: f64) {
        if self.drag.take().is_some() {
            match self.hover.at {
                Some((hx, hy)) => {
                    self.hover(hx, hy, now);
                }
                None => {
                    self.leave(now);
                }
            }
            return;
        }
        if !std::mem::take(&mut self.armed) {
            return;
        }
        let Some(view) = self.link.latest() else {
            return;
        };
        let frame = self.hit_frame(&view, now);
        if let Some(action) = self.click_action(&frame, x, y) {
            self.perform(action, &frame, (x, y));
        }
    }

    /// Scrolls the content by `steps` notches (positive = up) when the pointer is over it.
    fn wheel(&mut self, (x, y): (f32, f32), steps: f32, now: f64) -> bool {
        if self.menu.is_some() || !(0.0..=PAGE_WIDTH).contains(&x) {
            return false;
        }
        let Some(view) = self.link.latest() else {
            return false;
        };
        let frame = self.hit_frame(&view, now);
        if !frame.visible(y) {
            return false;
        }
        let next = frame.viewport.clamp(frame.scroll - steps * WHEEL_STEP);
        self.scroll = next;
        (next - frame.scroll).abs() > f32::EPSILON
    }

    /// The pointer moved to `(x, y)`: swell the slider under it, light the pill under it, track the menu item under it.
    /// Returns whether anything changed.
    fn hover(&mut self, x: f32, y: f32, now: f64) -> bool {
        self.hover.at = Some((x, y));
        let Some(view) = self.link.peek() else {
            return false;
        };
        let frame = self.hit_frame(&view, now);
        if let Some(menu) = self.menu.as_mut() {
            let item = Self::menu_item(&frame, menu.target, (x, y));
            return std::mem::replace(&mut menu.hovered, item) != item;
        }
        let held = match self.drag {
            Some(Drag::Volume(target)) => Some(target),
            _ => None,
        };
        let slider = held.or_else(|| self.row_at(&frame, y, |row_y| in_slider(x, y, row_y)));
        let pill = self.pill_at(&frame, x, y);
        self.set_hover(slider, pill, frame.now)
    }

    /// The pointer left the page. Returns whether anything changed.
    fn leave(&mut self, now: f64) -> bool {
        self.hover.at = None;
        if let Some(menu) = self.menu.as_mut() {
            return menu.hovered.take().is_some();
        }
        let held = match self.drag {
            Some(Drag::Volume(target)) => Some(target),
            _ => None,
        };
        self.set_hover(held, None, now)
    }

    fn set_hover(
        &mut self,
        slider: Option<VolumeTarget>,
        pill: Option<VolumeTarget>,
        now: f64,
    ) -> bool {
        let hover = &mut self.hover;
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

    /// Hover emphasis of the slider of `target`.
    fn swell(&self, target: VolumeTarget, now: f64) -> f32 {
        self.hover
            .swell
            .get(&target)
            .map_or(0.0, |a| a.value(now) as f32)
    }

    /// Routes one pointer event from the page. Returns whether the shell must get the same event: a press on nothing of
    /// the page and what follows it (moves, release, cancel), and the buttons the page has no use for.
    #[allow(
        clippy::too_many_arguments,
        reason = "an event is its kind, button, position and the clock"
    )]
    fn pointer(&mut self, kind: &str, button: &str, at: (f32, f32), now: f64) -> bool {
        match (kind, button) {
            ("down", "left") => {
                self.forwarded = !self.press(at, now);
                self.forwarded
            }
            ("up", "left") => {
                if std::mem::take(&mut self.forwarded) {
                    return true;
                }
                self.release(at, now);
                false
            }
            ("move", _) => {
                if self.drag.is_some() {
                    self.drag_to(at, now);
                }
                self.hover(at.0, at.1, now);
                self.forwarded
            }
            ("cancel", _) => {
                self.drag = None;
                self.armed = false;
                std::mem::take(&mut self.forwarded)
            }
            ("leave", _) => {
                self.leave(now);
                false
            }
            _ => true,
        }
    }

    /// Starts the entrance when the page reappears after being off screen.
    fn note_frame(&mut self, now: f64, has_view: bool) {
        let gap = now - std::mem::replace(&mut self.last_draw, now);
        if gap <= ENTRY_GAP_MS {
            return;
        }
        self.scroll = 0.0;
        self.menu = None;
        self.content_in = None;
        if has_view {
            self.loading_since = None;
            self.reveal = Some(Reveal {
                start: now,
                base: ENTRY_REVEAL_DELAY,
            });
        } else {
            self.loading_since = Some(now);
            self.reveal = None;
        }
    }

    /// The first snapshot after the loading badge: the badge leaves and the rows fade up.
    fn content_arrived(&mut self, now: f64) {
        if self.loading_since.take().is_some() {
            self.content_in = Some(now);
            self.reveal = Some(Reveal {
                start: now,
                base: CONTENT_DELAY,
            });
        }
    }

    /// Opacity and downward offset of the whole content while it replaces the loading badge.
    fn content_motion(&self, now: f64) -> (f32, f32) {
        let Some(start) = self.content_in else {
            return (1.0, 0.0);
        };
        let mut anim = Motion::at(0.0);
        anim.run(start, (0.0, 1.0), CONTENT_IN.delayed(CONTENT_DELAY));
        let p = anim.value(now) as f32;
        (p, 10.0 * (1.0 - p))
    }

    fn loading_out(&self, now: f64) -> Option<LoadingOut> {
        let (alpha, rise, shimmer_from) = if let Some(since) = self.loading_since {
            (1.0, 0.0, since)
        } else {
            let left = self.content_in?;
            let mut anim = Motion::at(1.0);
            anim.run(left, (1.0, 0.0), LOADING_OUT);
            let a = anim.value(now) as f32;
            if a <= 0.001 {
                return None;
            }
            (a, -6.0 * (1.0 - a), left)
        };
        let phase = (((now - shimmer_from) % SHIMMER_MS) / SHIMMER_MS) as f32;
        Some(LoadingOut {
            alpha,
            rise,
            phase,
            label: i18n::tr("audio.loading"),
        })
    }

    /// The notch height fitting the content once its sections finish folding (C# `FitHeightRequested`).
    fn fit(&mut self, apps: usize) {
        let target = Sections {
            apps,
            system_open: self.system.target(),
            apps_open: self.apps.target(),
        };
        self.fitted = target.fit_height();
    }

    /// Opacity of the viewport's top and bottom edges: they fade out while content is hidden past them.
    fn edge_fades(&mut self, frame: &Frame<'_>) -> (f32, f32) {
        let hidden = frame.viewport.hidden_edges(frame.scroll);
        for (edge, hide) in self.edges.iter_mut().zip([hidden.0, hidden.1]) {
            let target = if hide { 0.0 } else { 1.0 };
            if (edge.target() - target).abs() > f64::EPSILON {
                edge.to(frame.now, target, EDGE_FADE);
            }
        }
        (
            self.edges[0].value(frame.now) as f32,
            self.edges[1].value(frame.now) as f32,
        )
    }

    /// Opacity and rise of revealed element `index` (headers and rows, top to bottom).
    fn reveal_at(&self, index: usize, now: f64) -> (f32, f32) {
        let Some(reveal) = self.reveal else {
            return (1.0, 0.0);
        };
        let begin = reveal.start + reveal_delay(index, reveal.base);
        let p = Ease::ExpOut(5.0).apply((now - begin) / REVEAL_MS);
        (p as f32, (REVEAL_RISE * (1.0 - p)) as f32)
    }

    /// Whether any of the page's own motion is running and needs frames.
    fn animating(&self, rows: usize, now: f64) -> bool {
        let reveal = self
            .reveal
            .is_some_and(|r| now < r.start + reveal_end(2 + SYSTEM_ROWS + rows, r.base));
        let content = self
            .content_in
            .is_some_and(|t| now < t + CONTENT_DELAY + CONTENT_IN.duration_ms);
        let menu = self.menu.as_ref().is_some_and(|m| !m.opened.done(now));
        let hover = self.hover.swell.values().any(|a| !a.done(now));
        let edges = self.edges.iter().any(|a| !a.done(now));
        reveal
            || content
            || menu
            || hover
            || edges
            || self.system.busy(now)
            || self.apps.busy(now)
            || self.loading_since.is_some()
    }

    /// One sync: advances the entrance, lays the page out for `now` and works out the notch height it wants.
    fn step(&mut self, now: f64) -> Out {
        let view = self.link.latest();
        self.note_frame(now, view.is_some());
        let loading = self.loading_out(now);
        let Some(view) = view else {
            self.fitted = MAX_HEIGHT;
            return Out {
                loading,
                content: None,
                menu: None,
                fit: MAX_HEIGHT,
                animating: self.animating(0, now),
            };
        };
        self.content_arrived(now);
        let (alpha, shift) = self.content_motion(now);
        let frame = self.frame(&view, Folds::Animated, (now, shift));
        self.scroll = frame.scroll;
        self.fit(frame.apps.len());
        let content = self.content_out(&frame, alpha);
        let menu = self.menu_out(&frame);
        Out {
            loading,
            content: Some(content),
            menu,
            fit: self.fitted,
            animating: self.animating(frame.apps.len(), now),
        }
    }

    fn content_out(&mut self, frame: &Frame<'_>, alpha: f32) -> ContentOut {
        let edges = self.edge_fades(frame);
        let band = frame.band();
        let (system, system_rows) = self.system_out(frame, alpha);
        let (apps, app_rows) = self.apps_out(frame, alpha);
        let open = |panel_top: f32, panel_h: f32, open: f32| {
            (panel_top, if open > 0.001 { panel_h } else { 0.0 })
        };
        ContentOut {
            system,
            apps,
            system_panel: open(
                frame.y(Sections::system_rows_top()),
                frame.sections.system_rows_height(),
                frame.sections.system_open,
            ),
            apps_panel: open(
                frame.y(frame.sections.app_rows_top()),
                frame.sections.app_rows_height(),
                frame.sections.apps_open,
            ),
            system_rows,
            app_rows,
            viewport_h: frame.viewport.height,
            edges,
            thumb: frame
                .viewport
                .thumb(frame.scroll)
                .map(|(top, height)| (band.0 + top - VIEWPORT_TOP, height)),
        }
    }

    fn system_out(&self, frame: &Frame<'_>, alpha: f32) -> (HeaderOut, Vec<RowOut>) {
        let (reveal, rise) = self.reveal_at(0, frame.now);
        let header = HeaderOut {
            y: frame.y(Sections::system_header()) + rise,
            alpha: alpha * reveal,
            title: i18n::tr("audio.system"),
            volume: Some(i18n::tr("audio.volume")),
            device: i18n::tr("audio.device"),
            open: frame.sections.system_open,
        };
        let open = frame.sections.system_open;
        if open <= 0.001 {
            return (header, Vec::new());
        }
        let rows = system_rows(frame.view)
            .iter()
            .enumerate()
            .filter_map(|(i, row)| self.system_row_out(frame, (i, row), alpha * open))
            .collect();
        (header, rows)
    }

    fn system_row_out(
        &self,
        frame: &Frame<'_>,
        (index, row): (usize, &SystemRow<'_>),
        alpha: f32,
    ) -> Option<RowOut> {
        let (reveal, rise) = self.reveal_at(1 + index, frame.now);
        let y = frame.system_row(index) + rise;
        if !frame.row_visible(y) {
            return None;
        }
        let (volume, muted) = self.shown(row.target, (row.volume, row.muted), frame.now);
        let ratio = level(volume, muted);
        Some(RowOut {
            y,
            alpha: alpha * reveal,
            kind: row.kind,
            label: i18n::tr(row.label),
            label_max: SYSTEM_NAME_MAX,
            percent: percent(ratio),
            muted,
            fill_w: SLIDER.fill_width(ratio),
            thumb_x: SLIDER.thumb_center(ratio),
            hover: self.swell(row.target, frame.now),
            exe: None,
            icon: None,
            pill_label: default_name(row.devices, &i18n::tr(row.fallback)),
            pill_interactive: !row.devices.is_empty(),
            pill_hovered: self.hover.pill == Some(row.target),
        })
    }

    fn apps_out(&self, frame: &Frame<'_>, alpha: f32) -> (HeaderOut, Vec<RowOut>) {
        let header_index = 1 + if self.system.open { SYSTEM_ROWS } else { 0 };
        let (reveal, rise) = self.reveal_at(header_index, frame.now);
        let header = HeaderOut {
            y: frame.y(frame.sections.apps_header()) + rise,
            alpha: alpha * reveal,
            title: i18n::tr("audio.applications"),
            volume: None,
            device: i18n::tr("audio.redirectTo"),
            open: frame.sections.apps_open,
        };
        let open = frame.sections.apps_open;
        if open <= 0.001 {
            return (header, Vec::new());
        }
        let no_redirect = i18n::tr("audio.noRedirect");
        let rows = frame
            .apps
            .iter()
            .enumerate()
            .filter_map(|(i, session)| {
                self.app_row_out(
                    frame,
                    ((i, header_index + 1 + i), session),
                    (alpha * open, &no_redirect),
                )
            })
            .collect();
        (header, rows)
    }

    fn app_row_out(
        &self,
        frame: &Frame<'_>,
        ((row, index), session): ((usize, usize), &AudioSessionInfo),
        (alpha, no_redirect): (f32, &str),
    ) -> Option<RowOut> {
        let (reveal, rise) = self.reveal_at(index, frame.now);
        let y = frame.app_row(row) + rise;
        if !frame.row_visible(y) {
            return None;
        }
        let target = VolumeTarget::Session(session.process_id);
        let (volume, muted) = self.shown(target, (session.volume, session.is_muted), frame.now);
        let ratio = level(volume, muted);
        let icon = session
            .exe_path
            .as_deref()
            .and_then(|exe| match self.link.icon(exe) {
                IconLookup::Ready(icon) => Some(icon),
                IconLookup::Pending | IconLookup::Missing => None,
            });
        Some(RowOut {
            y,
            alpha: alpha * reveal,
            kind: 2,
            label: session.display_name.clone(),
            label_max: APP_NAME_MAX,
            percent: percent(ratio),
            muted,
            fill_w: SLIDER.fill_width(ratio),
            thumb_x: SLIDER.thumb_center(ratio),
            hover: self.swell(target, frame.now),
            exe: session.exe_path.clone(),
            icon,
            pill_label: no_redirect.to_owned(),
            pill_interactive: false,
            pill_hovered: false,
        })
    }

    /// The open menu from the devices of the latest poll; it closes once no device is left.
    fn menu_out(&mut self, frame: &Frame<'_>) -> Option<MenuOut> {
        let menu = self.menu.as_ref()?;
        let devices = devices_of(frame.view, menu.target);
        if devices.is_empty() {
            self.menu = None;
            return None;
        }
        let hovered = menu.hovered.filter(|&i| i < devices.len());
        Some(MenuOut {
            top: Self::menu_top(frame, menu.target),
            open: menu.opened.value(frame.now) as f32,
            items: devices
                .iter()
                .enumerate()
                .map(|(i, d)| (d.friendly_name.clone(), d.is_default, hovered == Some(i)))
                .collect(),
        })
    }
}

/// `"{n}%"` of a ratio.
fn percent(ratio: f32) -> String {
    format!("{}%", (ratio * 100.0).round())
}

/// Replaces the model's rows with `rows`, touching only the rows that changed.
fn push_rows<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if model.row_count() == rows.len() {
        for (i, row) in rows.into_iter().enumerate() {
            if model.row_data(i).as_ref() != Some(&row) {
                model.set_row_data(i, row);
            }
        }
    } else {
        model.set_vec(rows);
    }
}

/// An application icon as a Slint image; `None` for an empty or inconsistent bitmap.
fn to_image(icon: &RgbaIcon) -> Option<Image> {
    let pixels = icon.bgra.as_chunks::<4>().0;
    if pixels.len() != icon.width as usize * icon.height as usize {
        return None;
    }
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(icon.width, icon.height);
    for (out, px) in buffer
        .make_mut_bytes()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(pixels)
    {
        *out = [px[2], px[1], px[0], px[3]];
    }
    Some(Image::from_rgba8_premultiplied(buffer))
}

/// The Audio page: the shared [`Mixer`] model, the Slint models it feeds and the icons converted so far.
pub(crate) struct Audio {
    mixer: Rc<RefCell<Mixer>>,
    system_rows: Rc<VecModel<AudioRowData>>,
    app_rows: Rc<VecModel<AudioRowData>>,
    menu_items: Rc<VecModel<AudioMenuItem>>,
    /// Slint images by executable path, with the icon they were made from.
    icons: HashMap<String, (usize, Image)>,
    /// The notch height the content fits, read by [`NotchPage::size`].
    fitted: Cell<f32>,
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            mixer: Rc::new(RefCell::new(Mixer::new(Link::Live(AudioFeed::start())))),
            system_rows: Rc::default(),
            app_rows: Rc::default(),
            menu_items: Rc::default(),
            icons: HashMap::new(),
            fitted: Cell::new(MAX_HEIGHT),
        }
    }
}

impl Audio {
    /// The Slint image of `icon` for `exe`, converted once per icon.
    fn image(&mut self, exe: &str, icon: &Arc<RgbaIcon>) -> Option<Image> {
        let id = Arc::as_ptr(icon) as usize;
        if let Some((held, image)) = self.icons.get(exe)
            && *held == id
        {
            return Some(image.clone());
        }
        let image = to_image(icon)?;
        self.icons.insert(exe.to_owned(), (id, image.clone()));
        Some(image)
    }

    fn row_data(&mut self, row: RowOut) -> AudioRowData {
        let image = match (&row.exe, &row.icon) {
            (Some(exe), Some(icon)) => self.image(exe, icon),
            _ => None,
        };
        AudioRowData {
            y: row.y,
            alpha: row.alpha,
            kind: row.kind,
            label: row.label.into(),
            label_max: row.label_max,
            percent: row.percent.into(),
            muted: row.muted,
            fill_w: row.fill_w,
            thumb_x: row.thumb_x,
            hover: row.hover,
            has_icon: image.is_some(),
            icon: image.unwrap_or_default(),
            pill_label: row.pill_label.into(),
            pill_interactive: row.pill_interactive,
            pill_hovered: row.pill_hovered,
        }
    }

    fn push(&mut self, bridge: &AudioBridge<'_>, out: Out) {
        bridge.set_accent(accent());
        bridge.set_loading_visible(out.loading.is_some());
        if let Some(loading) = out.loading {
            bridge.set_loading_alpha(loading.alpha);
            bridge.set_loading_rise(loading.rise);
            bridge.set_loading_phase(loading.phase);
            bridge.set_loading_label(loading.label.into());
        }
        bridge.set_content_visible(out.content.is_some());
        if let Some(content) = out.content {
            self.push_content(bridge, content);
        }
        bridge.set_menu_visible(out.menu.is_some());
        if let Some(menu) = out.menu {
            bridge.set_menu_top(menu.top);
            bridge.set_menu_open(menu.open);
            let items = menu
                .items
                .into_iter()
                .map(|(name, current, hovered)| AudioMenuItem {
                    name: name.into(),
                    current,
                    hovered,
                })
                .collect();
            push_rows(&self.menu_items, items);
        }
    }

    fn push_content(&mut self, bridge: &AudioBridge<'_>, content: ContentOut) {
        bridge.set_viewport_h(content.viewport_h);
        bridge.set_system_header(header_data(content.system));
        bridge.set_apps_header(header_data(content.apps));
        bridge.set_system_top(content.system_panel.0);
        bridge.set_system_h(content.system_panel.1);
        bridge.set_apps_top(content.apps_panel.0);
        bridge.set_apps_h(content.apps_panel.1);
        let system: Vec<_> = content
            .system_rows
            .into_iter()
            .map(|r| self.row_data(r))
            .collect();
        push_rows(&self.system_rows, system);
        let apps: Vec<_> = content
            .app_rows
            .into_iter()
            .map(|r| self.row_data(r))
            .collect();
        push_rows(&self.app_rows, apps);
        bridge.set_edge_top(content.edges.0);
        bridge.set_edge_bottom(content.edges.1);
        bridge.set_has_thumb(content.thumb.is_some());
        if let Some((top, height)) = content.thumb {
            bridge.set_thumb_top(top);
            bridge.set_thumb_h(height);
        }
    }

    /// Opens the state an offscreen snapshot asks for through `VNOTCH_SNAPSHOT_AUDIO` (comma separated): `fixture` (a
    /// fixed mixer with many applications instead of this PC's), `menu=output|input` (that device menu open) and
    /// `scroll=<dips>`. Without `fixture` the PC's own mixer is polled once.
    fn prepare_snapshot(&mut self) {
        let wanted = std::env::var("VNOTCH_SNAPSHOT_AUDIO").unwrap_or_default();
        let mut mixer = self.mixer.borrow_mut();
        let mut menu = None;
        let mut fixture = false;
        for token in wanted.split(',').map(str::trim) {
            match token.split_once('=') {
                Some(("menu", "output")) => menu = Some(VolumeTarget::Output),
                Some(("menu", "input")) => menu = Some(VolumeTarget::Input),
                Some(("scroll", dips)) => mixer.scroll = dips.parse().unwrap_or(0.0),
                _ => fixture |= token == "fixture",
            }
        }
        if fixture {
            mixer.link = Link::Fixed {
                view: Arc::new(fixture_view()),
                writes: Vec::new(),
            };
        } else if let Link::Live(feed) = &mixer.link {
            feed.refresh_now();
        }
        // No entrance: the snapshot is one frame of the settled page.
        mixer.last_draw = f64::INFINITY;
        mixer.menu = menu.map(|target| DeviceMenu {
            target,
            opened: Motion::at(1.0),
            hovered: None,
        });
    }
}

/// The accent colour as a Slint colour.
fn accent() -> slint::Color {
    let c = crate::theme::accent();
    slint::Color::from_argb_u8(c.3, c.0, c.1, c.2)
}

/// The header chevron (`M0,0 L8,0 L4,5 Z`, pointing down) turned `-90 * (1 - open)` degrees about its centre, in a 16 x 16
/// box centred on it.
fn chevron(open: f32) -> String {
    let (sin, cos) = (-90.0_f32 * (1.0 - open)).to_radians().sin_cos();
    let at = |(x, y): (f32, f32)| {
        format!(
            "{:.3},{:.3}",
            x * cos - y * sin + 8.0,
            x * sin + y * cos + 8.0
        )
    };
    format!(
        "M{} L{} L{} Z",
        at((-4.0, -2.5)),
        at((4.0, -2.5)),
        at((0.0, 2.5))
    )
}

fn header_data(h: HeaderOut) -> AudioHeaderData {
    AudioHeaderData {
        y: h.y,
        alpha: h.alpha,
        chevron: chevron(h.open).into(),
        title: h.title.into(),
        volume: h.volume.unwrap_or_default().into(),
        device: h.device.into(),
        open: h.open,
    }
}

impl NotchPage for Audio {
    fn id(&self) -> &'static str {
        "audio"
    }

    fn view(&self) -> NotchView {
        NotchView::AudioMixer
    }

    fn size(&self, island: bool) -> (f64, f64) {
        let (width, _) = crate::widgets::page_size(NotchView::AudioMixer, island);
        (width, f64::from(self.fitted.get()))
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        let bridge = cx.ui.global::<AudioBridge<'_>>();
        bridge.set_output_icon(icon_data::AUDIO_OUTPUT.into());
        bridge.set_input_icon(icon_data::AUDIO_INPUT.into());
        bridge.set_system_rows(ModelRc::from(Rc::clone(&self.system_rows)));
        bridge.set_app_rows(ModelRc::from(Rc::clone(&self.app_rows)));
        bridge.set_menu_items(ModelRc::from(Rc::clone(&self.menu_items)));
        let (mixer, frames, ui) = (Rc::clone(&self.mixer), cx.frames.clone(), cx.ui.as_weak());
        bridge.on_pointer(move |kind, button, x, y| {
            let forward = mixer
                .try_borrow_mut()
                .is_ok_and(|mut m| m.pointer(&kind, &button, (x, y), now_ms()));
            frames.request();
            if forward && let Some(ui) = ui.upgrade() {
                let notch = ui.global::<NotchBridge<'_>>();
                notch.invoke_pointer(
                    kind,
                    button,
                    notch.get_notch_x() + x,
                    notch.get_notch_y() + y,
                );
            }
        });
        let (mixer, frames) = (Rc::clone(&self.mixer), cx.frames.clone());
        bridge.on_wheel(move |dy, x, y| {
            let scrolled = mixer
                .try_borrow_mut()
                .is_ok_and(|mut m| m.wheel((x, y), dy / WHEEL_NOTCH_PX, now_ms()));
            frames.request();
            scrolled
        });
    }

    fn sync(&mut self, cx: &PageCx<'_>, _now: Instant) -> Wake {
        let notch_h = cx.ui.global::<NotchBridge<'_>>().get_notch_h();
        let out = {
            let Ok(mut mixer) = self.mixer.try_borrow_mut() else {
                return Wake::Frame;
            };
            mixer.height = if notch_h > 1.0 { notch_h } else { MAX_HEIGHT };
            mixer.step(now_ms())
        };
        self.fitted.set(out.fit);
        let animating = out.animating;
        self.push(&cx.ui.global::<AudioBridge<'_>>(), out);
        if animating {
            Wake::Frame
        } else {
            Wake::After(POLL_LOOK)
        }
    }

    fn shown(&mut self, cx: &PageCx<'_>, shown: bool) {
        if let Ok(mut mixer) = self.mixer.try_borrow_mut() {
            mixer.reset();
        }
        if shown && cx.ui.get_snapshot() {
            self.prepare_snapshot();
        }
    }
}

/// A mixer with two devices per direction and a dozen applications, for offscreen snapshots and tests.
#[allow(clippy::too_many_lines, reason = "a fixture is a list of data")]
fn fixture_view() -> MixerView {
    let device = |id: &str, name: &str, is_default: bool| AudioDeviceInfo {
        id: id.to_owned(),
        friendly_name: name.to_owned(),
        is_default,
    };
    let session = |pid: u32, name: &str, volume: f32, is_muted: bool| AudioSessionInfo {
        process_id: pid,
        display_name: name.to_owned(),
        exe_path: None,
        raw_identifier: name.to_owned(),
        volume,
        is_muted,
        is_system_sounds: false,
    };
    let names = [
        "Spotify",
        "Firefox",
        "Discord",
        "A very long application name that must be cut",
        "OBS Studio",
        "Steam",
        "VLC media player",
        "Telegram",
        "Zoom",
        "Slack",
        "Teams",
        "Notepad",
    ];
    let sessions = names
        .iter()
        .zip(1_u32..)
        .map(|(name, pid)| session(pid, name, 0.1 + 0.07 * pid as f32, pid % 3 == 0))
        .collect();
    MixerView {
        snapshot: AudioMixerSnapshot {
            output: vec![
                device("o1", "Speakers (Realtek High Definition Audio)", true),
                device("o2", "Headphones (USB Audio)", false),
                device("o3", "Monitor (NVIDIA High Definition Audio)", false),
            ],
            input: vec![device("i1", "Microphone (USB Audio)", true)],
            sessions,
            master: 0.64,
            capture: 0.9,
        },
        master_muted: false,
        capture_muted: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed() -> Mixer {
        Mixer::new(Link::Fixed {
            view: Arc::new(fixture_view()),
            writes: Vec::new(),
        })
    }

    /// A page already past its entrance, as the notch shows it, in the tallest notch.
    fn settled() -> Mixer {
        let mut m = fixed();
        m.last_draw = f64::INFINITY;
        m
    }

    fn writes(m: &Mixer) -> &[MixerWrite] {
        match &m.link {
            Link::Fixed { writes, .. } => writes,
            Link::Live(_) => &[],
        }
    }

    fn rows(m: &mut Mixer, now: f64) -> ContentOut {
        m.step(now).content.expect("fixture has content")
    }

    /// Page y of the output row's centre with nothing scrolled.
    const OUTPUT_Y: f32 = 92.9;

    #[test]
    fn rows_land_where_the_old_page_drew_them() {
        let mut m = settled();
        let c = rows(&mut m, 1_000.0);
        assert!((c.system_rows[0].y - OUTPUT_Y).abs() < 0.1);
        assert!((c.system.y - 57.2).abs() < 0.1);
        assert_eq!(
            c.system_rows[0].pill_label,
            "Speakers (Realtek High Definition Audio)"
        );
        assert_eq!(c.system_rows[0].percent, "64%");
        assert_eq!(c.app_rows[0].percent, "17%");
        assert_eq!(c.app_rows[2].percent, "0%", "muted shows an empty bar");
        assert!(c.thumb.is_some(), "a dozen applications scroll");
    }

    #[test]
    fn a_press_on_nothing_of_the_page_goes_to_the_shell_with_what_follows_it() {
        let mut m = settled();
        rows(&mut m, 1_000.0);
        assert!(
            m.pointer("down", "left", (5.0, 60.0), 1_000.0),
            "left of the title goes to the shell"
        );
        assert!(
            m.pointer("move", "other", (9.0, 60.0), 1_005.0),
            "and so do the moves that follow"
        );
        assert!(
            m.pointer("up", "left", (5.0, 60.0), 1_010.0),
            "and its release"
        );
    }

    #[test]
    fn a_press_on_a_slider_drags_its_volume() {
        let mut m = settled();
        rows(&mut m, 1_000.0);
        let mid = SLIDER.left + SLIDER.width / 2.0;
        assert!(
            !m.pointer("down", "left", (mid, OUTPUT_Y), 1_020.0),
            "a slider press stays on the page"
        );
        let Some(MixerWrite::Volume(VolumeTarget::Output, v)) = writes(&m).last().cloned() else {
            panic!("a press on the slider writes the output volume");
        };
        assert!((v - SLIDER.ratio_at(mid)).abs() < 1e-6);
        let end = (SLIDER.left + SLIDER.width, OUTPUT_Y);
        m.pointer("move", "other", (end.0, end.1 + 40.0), 1_050.0);
        let Some(MixerWrite::Volume(_, v)) = writes(&m).last().cloned() else {
            panic!("a drag keeps writing");
        };
        assert!(
            (v - 1.0).abs() < 1e-6,
            "past the end the drag clamps to full"
        );
        assert_eq!(
            m.hover.slider,
            Some(VolumeTarget::Output),
            "held slider stays swollen"
        );
        m.pointer("up", "left", end, 1_100.0);
        assert!(m.drag.is_none());
    }

    #[test]
    fn the_value_just_set_stays_until_the_hold_ends() {
        let mut m = settled();
        m.pointer("down", "left", (SLIDER.left, OUTPUT_Y), 1_000.0);
        m.pointer("up", "left", (SLIDER.left, OUTPUT_Y), 1_010.0);
        assert_eq!(rows(&mut m, 1_500.0).system_rows[0].percent, "0%");
        assert_eq!(
            rows(&mut m, 3_000.0).system_rows[0].percent,
            "64%",
            "the poll takes over again"
        );
    }

    #[test]
    fn the_speaker_mutes_and_the_pill_opens_a_menu_that_picks_a_device() {
        let mut m = settled();
        rows(&mut m, 1_000.0);
        m.pointer("down", "left", (222.0, OUTPUT_Y), 1_000.0);
        m.pointer("up", "left", (222.0, OUTPUT_Y), 1_010.0);
        assert!(matches!(
            writes(&m).last(),
            Some(MixerWrite::Mute(VolumeTarget::Output))
        ));
        assert_eq!(rows(&mut m, 1_100.0).system_rows[0].percent, "0%");

        let pill = (PILL_LEFT + 20.0, OUTPUT_Y);
        m.pointer("down", "left", pill, 1_200.0);
        m.pointer("up", "left", pill, 1_210.0);
        let menu = m.step(1_300.0).menu.expect("the pill opens its menu");
        assert_eq!(menu.items.len(), 3);
        assert!(menu.items[0].1, "the default device is checked");
        let second = (PILL_LEFT + 20.0, menu.top + MENU_INSET + MENU_ITEM * 1.5);
        m.pointer("move", "other", second, 1_400.0);
        assert!(
            m.step(1_450.0).menu.is_some_and(|menu| menu.items[1].2),
            "the item under the pointer lights"
        );
        m.pointer("down", "left", second, 1_500.0);
        m.pointer("up", "left", second, 1_510.0);
        assert!(matches!(writes(&m).last(), Some(MixerWrite::OutputDevice(id)) if id == "o2"));
        assert!(m.step(1_600.0).menu.is_none());
    }

    #[test]
    fn any_click_closes_the_menu_and_the_page_keeps_it() {
        let mut m = settled();
        rows(&mut m, 1_000.0);
        m.pointer("down", "left", (PILL_LEFT + 20.0, OUTPUT_Y), 1_000.0);
        m.pointer("up", "left", (PILL_LEFT + 20.0, OUTPUT_Y), 1_010.0);
        assert!(m.menu.is_some());
        assert!(
            !m.pointer("down", "left", (300.0, 300.0), 1_100.0),
            "not forwarded: the menu consumes it"
        );
        m.pointer("up", "left", (300.0, 300.0), 1_110.0);
        assert!(m.menu.is_none());
        assert_eq!(writes(&m), []);
    }

    #[test]
    fn the_wheel_scrolls_in_whole_steps_and_stops_at_the_ends() {
        let mut m = settled();
        rows(&mut m, 1_000.0);
        assert!(!m.wheel((300.0, 100.0), 1.0, 1_000.0), "already at the top");
        assert!(m.wheel((300.0, 100.0), -1.0, 1_000.0));
        assert!((m.scroll - WHEEL_STEP).abs() < 1e-4);
        assert!(m.wheel((300.0, 100.0), -100.0, 1_000.0));
        let max = m.hit_frame(&fixture_view(), 1_000.0).viewport.max_scroll();
        assert!((m.scroll - max).abs() < 1e-4);
        assert!(!m.wheel((300.0, 100.0), -1.0, 1_000.0), "at the bottom");
        assert!(
            !m.wheel((300.0, 20.0), 1.0, 1_000.0),
            "above the viewport is not ours"
        );
    }

    #[test]
    fn dragging_the_scrollbar_thumb_scrolls() {
        let mut m = settled();
        let c = rows(&mut m, 1_000.0);
        let (top, height) = c.thumb.expect("thumb");
        let (x, y) = (SCROLLBAR.0 + 2.0, VIEWPORT_TOP + top + height / 2.0);
        assert!(!m.pointer("down", "left", (x, y), 1_000.0));
        assert!(m.drag.is_some());
        m.pointer("move", "other", (x, y + 60.0), 1_050.0);
        assert!(m.scroll > 0.0);
        assert!(!m.pointer("up", "left", (x, y + 60.0), 1_100.0));
    }

    #[test]
    fn folding_both_sections_shrinks_the_notch_it_asks_for() {
        let mut m = settled();
        rows(&mut m, 1_000.0);
        assert!(
            (m.fitted - MAX_HEIGHT).abs() < 1e-3,
            "a dozen applications want the tallest notch"
        );
        let view = fixture_view();
        let header = |m: &Mixer, which: Which| {
            let frame = m.hit_frame(&view, 1_000.0);
            match which {
                Which::System => frame.y(Sections::system_header()),
                Which::Apps => frame.y(frame.sections.apps_header()),
            }
        };
        for which in [Which::System, Which::Apps] {
            let y = header(&m, which);
            m.pointer("down", "left", (30.0, y), 1_000.0);
            m.pointer("up", "left", (30.0, y), 1_010.0);
        }
        assert!(!m.system.open && !m.apps.open);
        m.step(1_100.0);
        assert!(
            (m.fitted
                - Sections {
                    apps: 12,
                    system_open: 0.0,
                    apps_open: 0.0
                }
                .fit_height())
            .abs()
                < 1e-3
        );
        assert!(m.fitted < MAX_HEIGHT);
        let folded = m.step(1_300.0).content.expect("content");
        assert!(folded.system_rows.is_empty() && folded.system_panel.1 == 0.0);
    }

    #[test]
    fn the_entrance_fades_rows_up_and_a_reappearing_page_replays_it() {
        let mut m = fixed();
        let first = rows(&mut m, 1_000.0);
        assert!(first.system_rows[0].alpha < 0.05, "just started");
        for now in [1_200.0, 1_400.0, 1_600.0] {
            rows(&mut m, now);
        }
        let settled = rows(&mut m, 1_700.0);
        assert!((settled.system_rows[0].alpha - 1.0).abs() < 0.01);
        m.scroll = 50.0;
        let again = rows(&mut m, 5_000.0);
        assert!(
            again.system_rows[0].alpha < 0.05,
            "a long gap replays the reveal"
        );
        assert!(m.scroll.abs() < f32::EPSILON, "and starts at the top");
    }

    #[test]
    fn rows_scrolled_out_of_the_viewport_are_not_laid_out() {
        let mut m = settled();
        m.scroll = 1_000.0;
        let c = rows(&mut m, 1_000.0);
        assert!(c.system_rows.is_empty(), "system rows are far above");
        assert!(!c.app_rows.is_empty());
        assert!(
            c.app_rows
                .iter()
                .all(|r| r.y + ROW_PITCH / 2.0 >= VIEWPORT_TOP)
        );
    }

    #[test]
    fn no_poll_yet_shows_the_loading_badge_and_the_tallest_notch() {
        let mut m = Mixer::new(Link::Fixed {
            view: Arc::new(fixture_view()),
            writes: Vec::new(),
        });
        // Entry with no data: simulate the worker not having answered.
        m.note_frame(1_000.0, false);
        assert!(m.loading_since.is_some());
        let loading = m.loading_out(1_400.0).expect("badge");
        assert!((loading.alpha - 1.0).abs() < f32::EPSILON && loading.rise.abs() < f32::EPSILON);
        assert!((loading.phase - 0.25).abs() < 1e-4);
        assert!((m.fitted - MAX_HEIGHT).abs() < f32::EPSILON);
    }

    #[test]
    fn the_wheel_is_one_detent_per_sixty_pixels() {
        assert!((WHEEL_NOTCH_PX - 60.0).abs() < f32::EPSILON);
    }

    #[test]
    fn menu_rows_use_the_old_geometry() {
        let m = settled();
        let view = fixture_view();
        let frame = m.hit_frame(&view, 0.0);
        assert!(
            (Mixer::menu_top(&frame, VolumeTarget::Output) - (OUTPUT_Y + 14.0 + MENU_GAP)).abs()
                < 0.1
        );
    }
}
