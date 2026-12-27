//! The notch shell's state on Slint: the expansion and page-size tweens ([`Runtime`], the same timing source as the
//! `layered-window` notch), the navigation tabs and their reorder, the folded pill's liquid motion, and the pages.
//! Every tick it pushes the frame to [`NotchBridge`] and asks the active page to sync. It never touches the window:
//! `host.rs` owns the HWND, the region, input routing and the timers.

use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::settings::model::NotchSettings;

use super::bridge::{FrameRequest, Wake};
use super::dictation;
use super::geometry::{Flares, NotchRect, notch_rect, sag_amount, sag_path};
use super::overlay::{Overlays, PushIn, StepIn};
use super::pages::{self, NotchPage, PageCx};
use super::pill::{PillIn, PillModel};
use super::pill_cx::PillCx;
use super::pill_gesture::{ACTION_DEBOUNCE_MS, GestureFx, MIDDLE_DEBOUNCE_MS, Outcome, Pulse};
use super::pill_hover::Fx;
use super::thumb_morph::{self, ThumbMorph};
use crate::visualizer_math::{THUMB_RADIUS, THUMB_SIZE};
use crate::nav::{self, Reorder};
use crate::notch::pill_flow::{PillFlow, Placement};
use crate::notch::pin;
use crate::pill_motion::PillMotion;
use crate::easing::{APPLE_OUT, Ease};
use crate::runtime::{Metrics, Reveal, Runtime};
use crate::slint_ui::generated::{MediaBridge, NotchBridge, NotchTab, NotchWindow, PillBridge, PillItem};
use crate::widgets::canvas::Canvas;
use crate::widgets::notch_chrome::{
    GEAR_RIGHT, PIN_RIGHT, icon_for, initial_tabs, persist_tab_order, status_target_hit,
};
use crate::widgets::notch_chrome::{
    NotchSpace, PIN_RIGHT_BATTERY, PIN_RIGHT_TRAY, STATUS_TARGET, STATUS_TOP, UPDATE_GREEN,
    UPDATE_RIGHT, update_offered, update_progress_label,
};
use crate::widgets::pill_look::PillLook;
use crate::{i18n, icon_data, log, theme};

/// The pet's body: taller and rounder than the notch, and the garland's capsule drop, in DIPs (`pill_pet`, `pill_garland`).
const PET_HEIGHT_DIP: f32 = 38.5;
const PET_RADIUS_DIP: f32 = 18.5;
const GARLAND_DROP_DIP: f32 = 9.14;

/// Tick period of the folded pill's liquid edge while it reaches toward the pointer or ripples with the music
/// (`Shell::ambient_frame_ms` while collapsed).
const LIQUID_PERIOD: Duration = Duration::from_millis(33);
/// The longest tick period of the drift alone: `PillFlow::step` clamps a frame's time step to 100 ms.
const DRIFT_PERIOD_MAX: Duration = Duration::from_millis(100);
/// How far the drifting edge may move between two frames, in pixels: an antialiased step this small does not show,
/// and a slow drift needs far fewer frames than the animation rate. Every frame costs a repaint of the full-size GL
/// window, so the drift runs at about 10 fps (it cost 10% of a core at 21 fps on a laptop).
const DRIFT_STEP_PX: f64 = 0.5;
/// Around the pill, in DIPs, where the pointer keeps the edge at [`LIQUID_PERIOD`]: past the reach range (90 DIPs
/// below, 24 to the sides), so the edge ticks fast before the pointer starts pulling it.
const NEAR_DIP: f64 = 120.0;

/// A tab switch in flight: the new page slides in over 320 ms while the old one slides out and fades over 190 ms
/// (`NotchContentTransitionPresenter`: `enterDuration`, `exitDuration`, `AnimatePageOffset`).
#[derive(Clone, Copy)]
struct PageSwitch {
    /// When it started, on the runtime clock.
    since: f64,
    /// The page being left and the box it had.
    from: &'static str,
    size: (f64, f64),
    /// `1` when the new tab sits after the old one, `-1` before it: the direction the pages travel.
    dir: f64,
}

const SWITCH_IN_MS: f64 = 320.0;
const SWITCH_OUT_MS: f64 = 190.0;
const SWITCH_IN_DIP: f64 = 22.0;
const SWITCH_OUT_DIP: f64 = 14.0;

/// What a tab switch shows `ms` after it started: the new page's offset and opacity, then the old page's.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SwitchFrame {
    enter: (f64, f64),
    leave: (f64, f64),
    done: bool,
}

fn switch_frame(ms: f64, dir: f64) -> SwitchFrame {
    let t_in = (ms / SWITCH_IN_MS).clamp(0.0, 1.0);
    let t_out = (ms / SWITCH_OUT_MS).clamp(0.0, 1.0);
    SwitchFrame {
        enter: (
            dir * SWITCH_IN_DIP * (1.0 - APPLE_OUT.apply(t_in)),
            Ease::CubicInOut.apply(t_in),
        ),
        leave: (
            -dir * SWITCH_OUT_DIP * APPLE_OUT.apply(t_out),
            1.0 - Ease::QuadInOut.apply(t_out),
        ),
        done: ms >= SWITCH_IN_MS,
    }
}

/// One frame's input from the host: the window width and the pointer, both in window DIPs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameIn {
    /// Window width in DIPs.
    pub window_w: f64,
    /// The pointer in window DIPs.
    pub cursor: (f64, f64),
}

/// What the tick drew and when it wants the next one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameOut {
    /// The notch drawn, in window DIPs.
    pub rect: NotchRect,
    /// What the window must keep visible: `rect` and the swipe feedback's shifted and scaled copy of it.
    pub bounds: NotchRect,
    /// When the next tick is due.
    pub wake: Wake,
}

/// The tab strip as last pushed, so an unchanged strip does not touch the model.
#[derive(PartialEq)]
struct TabsShown {
    tabs: Vec<NotchView>,
    active: i32,
    glide: Vec<(f64, f64, f64)>,
    plain: bool,
}

/// The shell's state; lives on the Slint thread.
pub(crate) struct Shell {
    metrics: Metrics,
    rt: Runtime,
    tabs: Vec<NotchView>,
    view: NotchView,
    reorder: Reorder,
    nav_layout: nav::Layout,
    nav_label: Option<String>,
    nav_label_extra: f32,
    flow: PillFlow,
    pages: Vec<Box<dyn NotchPage>>,
    tab_model: Rc<VecModel<NotchTab>>,
    tabs_shown: Option<TabsShown>,
    sag_shown: String,
    page_shown: Option<NotchView>,
    /// The box the page had when last pushed, and the tab switch in flight.
    page_box: (f64, f64),
    switch: Option<PageSwitch>,
    /// The notch is sliding in or out of the screen: it has no flares then.
    sliding: bool,
    /// The greeting, banner queue, volume HUD and debug panel.
    overlays: Overlays,
    /// The folded pill's feeds and painters.
    pill: PillModel,
    pill_rows: Vec<PillItem>,
    status_rows: Vec<PillItem>,
    /// The models behind `PillBridge.items` and `status-items`, updated row by row (`pages::set_rows`).
    pill_model: Rc<VecModel<PillItem>>,
    status_model: Rc<VecModel<PillItem>>,
    pin_right: f32,
    thumb_shown: bool,
    /// The artwork's flight between the pill and the Media cover, while it runs.
    thumb_morph: Option<ThumbMorph>,
    saver_seen: bool,
    look: PillLook,
    /// The folded pill's swipe, double-tap and bounce feedback.
    gesture: GestureFx,
    /// The thumbnail hover and the clipboard peek.
    fx: Fx,
    /// When the last collapse began, while the folded content is still entering.
    collapsed_at: Option<f64>,
    was_expanded: bool,
    /// Copies saved by the clipboard feed, drained each frame.
    clip_events: std::sync::mpsc::Receiver<crate::clipboard_feed::FeedEvent>,
    /// The visualizer's check mark as last pushed.
    copied_shown: bool,
    /// Pixels per DIP of the monitor the notch is on; the pill's painters draw in pixels.
    scale: f32,
    last_accent: Option<(u8, u8, u8)>,
    last_theme: &'static str,
    last_look: crate::theme::Look,
    /// The glass look last pushed (`Some(None)`: pushed as off), so a settings change re-pushes it once.
    last_glass: Option<Option<crate::glass::GlassLook>>,
}

impl Shell {
    /// A collapsed shell on the settings' tabs, with every ported page.
    pub(crate) fn new(metrics: &Metrics, cfg: &NotchSettings) -> Self {
        let tabs = initial_tabs(cfg);
        let view = if tabs.contains(&NotchView::Media) {
            NotchView::Media
        } else {
            tabs.first().copied().unwrap_or(NotchView::Media)
        };
        let pages = pages::all();
        let size = page_size(&pages, view, metrics.island);
        Self {
            rt: Runtime::new(metrics, size),
            metrics: *metrics,
            tabs,
            view,
            reorder: Reorder::new(),
            nav_layout: nav::Layout::normal(),
            nav_label: None,
            nav_label_extra: 0.0,
            flow: PillFlow::default(),
            pages,
            tab_model: Rc::new(VecModel::default()),
            tabs_shown: None,
            sag_shown: String::new(),
            page_shown: None,
            page_box: size,
            switch: None,
            sliding: false,
            overlays: Overlays::new(cfg),
            pill: PillModel::new(cfg),
            pill_rows: Vec::new(),
            status_rows: Vec::new(),
            pill_model: Rc::new(VecModel::default()),
            status_model: Rc::new(VecModel::default()),
            pin_right: PIN_RIGHT,
            thumb_shown: false,
            thumb_morph: None,
            saver_seen: false,
            look: PillLook::Notch,
            gesture: GestureFx::default(),
            fx: Fx::default(),
            collapsed_at: None,
            was_expanded: false,
            clip_events: crate::clipboard_feed::subscribe(),
            copied_shown: false,
            scale: 1.0,
            last_accent: None,
            last_theme: "",
            last_look: crate::theme::Look::DEFAULT,
            last_glass: None,
        }
    }

    /// Sets the properties that never change and wires every page. Call once, after the window exists.
    pub(crate) fn bind(&mut self, ui: &NotchWindow, frames: &FrameRequest) {
        let bridge = ui.global::<NotchBridge<'_>>();
        bridge.set_tabs(ModelRc::from(Rc::clone(&self.tab_model)));
        let pill_bridge = ui.global::<PillBridge<'_>>();
        pill_bridge.set_items(ModelRc::from(Rc::clone(&self.pill_model)));
        pill_bridge.set_status_items(ModelRc::from(Rc::clone(&self.status_model)));
        bridge.set_pin_icon(pages::svg::commands(icon_data::NAV_PIN).into());
        bridge.set_pin_on_icon(pages::svg::commands(icon_data::NAV_PIN_ON).into());
        bridge.set_gear_icon(pages::svg::commands(icon_data::NAV_SETTINGS).into());
        bridge.set_ear_left(icon_data::EAR_LEFT.into());
        bridge.set_ear_right(icon_data::EAR_RIGHT.into());
        let request = frames.clone();
        bridge.on_dictation_stop(move || {
            if crate::speech::transcript_done() {
                crate::speech::copy_transcript();
            } else {
                crate::speech::stop();
            }
            request.request();
        });
        let request = frames.clone();
        bridge.on_dictation_cancel(move || {
            if crate::speech::transcript_done() {
                crate::speech::dismiss_transcript();
            } else {
                crate::speech::cancel();
            }
            request.request();
        });
        self.overlays.bind(ui, frames);
        let cx = PageCx { ui, frames };
        for page in &mut self.pages {
            page.bind(&cx);
        }
    }

    /// Sets the monitor's DPI scale for the pill's pixel painters.
    pub(crate) const fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// The geometry and behaviour the shell runs with.
    pub(crate) const fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// The tween state: expansion, page size, hover hysteresis.
    pub(crate) const fn runtime(&self) -> &Runtime {
        &self.rt
    }

    /// The tween state, mutably (the host's hover step).
    pub(crate) const fn runtime_mut(&mut self) -> &mut Runtime {
        &mut self.rt
    }

    /// The active page's tab.
    pub(crate) const fn view(&self) -> NotchView {
        self.view
    }

    /// Whether `view` is one of the tabs the settings show.
    pub(crate) fn has_tab(&self, view: NotchView) -> bool {
        self.tabs.contains(&view)
    }

    /// Whether the notch is expanded or expanding.
    pub(crate) fn is_expanded(&self) -> bool {
        self.rt.is_expanded()
    }

    /// Whether the notch rests collapsed with no animation running.
    pub(crate) fn is_resting(&self) -> bool {
        !self.rt.is_expanded() && !self.rt.animating()
    }

    /// Reduced motion (battery saver): expands and resizes jump. [`Self::frame`] follows the battery saver with it.
    pub(crate) fn set_reduce_motion(&mut self, on: bool) {
        self.rt.set_reduce_motion(on);
        self.overlays.set_reduce_motion(on);
        crate::easing::set_reduce_motion(on);
    }

    /// Whether the active page holds the keyboard while the notch is open.
    pub(crate) fn wants_keys(&self) -> bool {
        (self.rt.is_expanded() && self.active_page().is_some_and(NotchPage::wants_keys))
            || self.overlays.wants_keys()
    }

    /// The flares the region keeps: none for the island and glass looks, with edge room while folded.
    pub(crate) fn flares(&self) -> Flares {
        if self.look == PillLook::Garland {
            return Flares::Capsule;
        }
        if self.sliding {
            return Flares::None;
        }
        match (self.metrics.ears(), self.rt.is_expanded()) {
            (false, _) => Flares::None,
            (true, true) => Flares::Open,
            (true, false) => Flares::Folded,
        }
    }

    fn active_page(&self) -> Option<&dyn NotchPage> {
        self.pages
            .iter()
            .find(|p| p.view() == self.view)
            .map(AsRef::as_ref)
    }

    /// The page box of the active tab in DIPs.
    pub(crate) fn page_size(&self) -> (f64, f64) {
        page_size(&self.pages, self.view, self.metrics.island)
    }

    /// Starts expanding or collapsing; returns whether anything changed. Opening shows the Media page (the first tab
    /// when Media is hidden) unless the settings reopen the last page.
    pub(crate) fn set_expanded(&mut self, expanded: bool, cfg: &NotchSettings) -> bool {
        if self.rt.is_expanded() == expanded {
            return false;
        }
        if expanded && !cfg.reopen_last_view_on_expand {
            let home = if self.tabs.contains(&NotchView::Media) {
                NotchView::Media
            } else {
                self.tabs.first().copied().unwrap_or(NotchView::Media)
            };
            self.set_view(home);
        }
        if expanded {
            // Opening the notch another way removes the completion overlay.
            pages::timer::dismiss_completion();
            if self.overlays.on_expand() {
                self.rt.cancel_banner();
            }
            self.start_thumb_morph(true);
            self.pill.on_expanded();
        } else {
            self.start_thumb_morph(false);
        }
        self.rt.set_expanded(expanded, &self.metrics);
        log::info("NOTCH", &format!("expanded={expanded} (slint)"));
        true
    }

    /// Starts the artwork's flight between the folded music pill and the Media cover when the notch opens onto or
    /// closes from the Media page with a decoded thumbnail and motion on (`morphMediaArtwork`).
    #[allow(clippy::cast_possible_truncation, reason = "the pill height fits in f32")]
    fn start_thumb_morph(&mut self, expanding: bool) {
        let running = self.thumb_morph.take();
        if self.view != NotchView::Media || self.saver_seen || !self.pill.music_shown() {
            return;
        }
        let now = crate::easing::now_ms();
        let ms = crate::runtime::speed_ms(thumb_morph::MS, self.metrics.speed);
        // A flight still running turns round from where it is instead of jumping to the cover.
        self.thumb_morph = running.and_then(|m| m.reversed(now, ms, expanding)).or_else(|| {
            let image = self.pill.thumb_image()?;
            Some(ThumbMorph::new(now, ms, expanding, image, self.metrics.height as f32))
        });
    }

    /// Switches to the page of `view` and tweens the panel to its size.
    pub(crate) fn set_view(&mut self, view: NotchView) {
        if self.view == view {
            return;
        }
        self.view = view;
        // The artwork flies to the Media cover only: another page opening ends the flight.
        if view != NotchView::Media {
            self.thumb_morph = None;
        }
        self.rt.set_page_size(self.page_size(), &self.metrics);
        log::info("NOTCH", &format!("view={view:?} (slint)"));
    }

    /// Re-reads the live settings: geometry, speed, hover margin and the tab bar. `scale` is the monitor's DPI scale.
    pub(crate) fn apply_settings(&mut self, cfg: &NotchSettings, scale: f64) {
        self.metrics = crate::metrics_from(cfg);
        #[allow(clippy::cast_possible_truncation, reason = "a DPI scale fits in f32")]
        self.set_scale(scale as f32);
        self.tabs = initial_tabs(cfg);
        if !self.tabs.contains(&self.view) {
            self.view = self.tabs.first().copied().unwrap_or(NotchView::Media);
        }
        self.rt.set_page_size(self.page_size(), &self.metrics);
        self.rt.hover.hover_zone_margin = self.metrics.hover_margin;
        self.tabs_shown = None;
        self.overlays.apply_settings(cfg);
        self.pill.apply_settings(cfg);
        for page in &mut self.pages {
            page.apply_settings(cfg);
        }
    }

    /// The page-space point (DIPs from the notch's top-left, below the island margin) of window point `(x, y)`.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "DIP coordinates of the notch fit in f32"
    )]
    pub(crate) fn page_point(&self, rect: &NotchRect, (x, y): (f64, f64)) -> (f32, f32) {
        (
            (x - rect.x) as f32,
            (y - self.metrics.top_offset_dip()) as f32,
        )
    }

    fn measure_nav_label(&self, label: &str) -> f32 {
        let cx = PillCx::new(self.scale);
        let block = crate::widgets::canvas::text(label, 12.5, theme::ink(), &cx);
        let width = cx.text_width(&block).map_or(0.0, |px| px / self.scale);
        nav::PILL_GAP + width + nav::PILL_PAD + 2.0
    }

    fn nav_layout(&self, label_extra: f32) -> nav::Layout {
        let battery_shown =
            self.pill.sensors().battery_present() && self.view != NotchView::AiUsage;
        let battery_reserve = if battery_shown {
            self.pill.sensors().battery_far().unwrap_or(0.0)
        } else {
            0.0
        };
        let reserve = (self.pin_right + STATUS_TARGET / 2.0).max(battery_reserve);
        let row_end = self.page_width() - reserve - 8.0;
        nav::fit_layout(self.tabs.len(), (row_end - nav::LEFT).max(0.0), label_extra)
    }

    /// The tab cells `(left, width)` as drawn: plain slots, the active one widened by its label (`label_extra`).
    fn tab_cells(&self, label_extra: f32) -> Vec<(f32, f32)> {
        let active = self.tabs.iter().position(|t| *t == self.view);
        let mut cells = nav::uniform_cells(self.tabs.len(), self.nav_layout);
        for (i, cell) in cells.iter_mut().enumerate() {
            match active {
                Some(a) if i == a => cell.1 += label_extra,
                Some(a) if i > a => cell.0 += label_extra,
                _ => {}
            }
        }
        cells
    }

    /// The tab under page point `(x, y)`.
    pub(crate) fn tab_at(&self, (x, y): (f32, f32), label_extra: f32) -> Option<usize> {
        nav::cell_hit(&self.tab_cells(label_extra), x, y)
    }

    /// Presses tab `index` at page x `x` (the start of a click or a reorder).
    pub(crate) fn nav_press(&mut self, index: usize, x: f32) {
        let now = self.rt.now_ms();
        self.reorder.press(index, x, now);
    }

    /// The held tab follows the pointer at page x `x`; returns whether the strip changed.
    pub(crate) fn nav_move(&mut self, x: f32) -> bool {
        let now = self.rt.now_ms();
        let pitch = self.nav_layout.pitch;
        self.reorder.move_to(x, now, self.tabs.len(), pitch)
    }

    /// Ends a tab press: a reorder moves the tab and saves the order; a plain press opens the tab. Returns whether
    /// anything changed.
    pub(crate) fn nav_release(&mut self, index: usize) -> bool {
        let now = self.rt.now_ms();
        let pitch = self.nav_layout.pitch;
        match self.reorder.release(now, self.tabs.len(), pitch) {
            Some((from, to)) if from < self.tabs.len() && to < self.tabs.len() => {
                let (dragged, target) = (self.tabs[from], self.tabs[to]);
                let moved = self.tabs.remove(from);
                self.tabs.insert(to, moved);
                persist_tab_order(dragged, target);
                true
            }
            Some(_) => false,
            None => match self.tabs.get(index).copied() {
                Some(view) => {
                    self.set_view(view);
                    true
                }
                None => false,
            },
        }
    }

    /// Drops a tab press whose pointer was cancelled, returning the strip to rest.
    pub(crate) fn nav_cancel(&mut self) {
        self.reorder.cancel();
    }

    /// Whether page point `p` is on the settings gear.
    pub(crate) fn gear_hit(&self, (x, y): (f32, f32)) -> bool {
        status_target_hit(x, y, self.page_width() - GEAR_RIGHT)
    }

    /// Whether the status row shows the update icon.
    pub(crate) fn update_shown(&self) -> bool {
        matches!(self.view, NotchView::Media | NotchView::AiUsage) && update_offered()
    }

    /// Whether page point `p` is on the update icon.
    pub(crate) fn update_hit(&self, (x, y): (f32, f32)) -> bool {
        self.update_shown() && status_target_hit(x, y, self.page_width() - UPDATE_RIGHT)
    }

    /// A press on the battery indicator opens its Windows page; returns whether it was on it.
    pub(crate) fn press_battery(&self, (x, y): (f32, f32)) -> bool {
        self.pill.sensors().battery_present()
            && self.view != NotchView::AiUsage
            && self.pill.sensors().press_battery(x, y, self.page_width())
    }

    /// Whether the folded pill's voice Stop or Cancel button is at pill point `p`, and stops or cancels dictation.
    pub(crate) fn click_recording((x, y): (f32, f32), size: (f32, f32)) -> bool {
        crate::widgets::recording_glance::click_stop(x, y, size)
    }

    /// Handles a press at `(x, y)` in a pill of `size` (DIPs): the meeting mic disc toggles the input mute when the
    /// meeting glance is what the pill draws.
    pub(crate) fn click_meeting(&self, (x, y): (f32, f32), size: (f32, f32)) -> bool {
        self.pill.meeting_shown() && crate::widgets::meeting_glance::click_mute(x, y, size)
    }

    /// A press on the folded pill's Join button: opens the call's link and stops announcing the event.
    pub(crate) fn click_event(&self, (x, _): (f32, f32)) -> bool {
        let Some(event) = self.pill.event_shown() else {
            return false;
        };
        let Some(url) = event.join_url.as_deref() else {
            return false;
        };
        if !crate::widgets::event_glance::join_hit(x) {
            return false;
        }
        crate::settings_ui::open_url(url);
        crate::calendar_feed::dismiss_upcoming(&event);
        true
    }

    /// Whether a press on the compact artwork keeps the notch folded: gesture controls on and media playing.
    pub(crate) fn artwork_keeps_folded(
        &self,
        (x, y): (f32, f32),
        size: (f32, f32),
        gestures: bool,
    ) -> bool {
        gestures && self.pill.thumb_at(x, y, size) && self.pill.media_playing()
    }

    /// A press on the folded pill that may become a swipe or a double tap: gesture controls on and media playing.
    /// Returns whether the press is tracked.
    pub(crate) fn gesture_begin(&mut self, at: (f64, f64), gestures: bool) -> bool {
        if !gestures || self.rt.is_expanded() || !self.pill.media_playing() {
            return false;
        }
        self.gesture.begin(at);
        true
    }

    /// The pointer moved with a tracked press: the pill follows, and a swipe plays its media action and feedback.
    pub(crate) fn gesture_move(&mut self, at: (f64, f64)) -> Outcome {
        let now = crate::easing::now_ms();
        let outcome = self.gesture.moved(at, now);
        match outcome {
            Outcome::Next | Outcome::Previous => {
                self.gesture.swipe_feedback(outcome == Outcome::Next, now);
                if self.gesture.media_ready(now, ACTION_DEBOUNCE_MS) {
                    self.pill.skip(outcome == Outcome::Next);
                }
            }
            Outcome::Down => self.gesture.pulse(Pulse::Down, now),
            Outcome::Nothing | Outcome::DoubleTap => {}
        }
        outcome
    }

    /// The tracked press ended: a double tap plays or pauses. Returns what it decided and whether a swipe fired.
    pub(crate) fn gesture_end(&mut self, at: (f64, f64)) -> (Outcome, bool) {
        let now = crate::easing::now_ms();
        let swiped = self.gesture.triggered();
        let outcome = self.gesture.end(at, now);
        if outcome == Outcome::DoubleTap {
            self.gesture.pulse(Pulse::DoubleTap, now);
            if self.gesture.media_ready(now, ACTION_DEBOUNCE_MS) {
                self.pill.toggle_play_pause();
            }
        }
        (outcome, swiped)
    }

    /// The tracked press was lost.
    pub(crate) fn gesture_cancel(&mut self) {
        self.gesture.cancel(crate::easing::now_ms());
    }

    /// The middle click: plays or pauses, at most once per media-action debounce shared with swipes and double taps
    /// (C# `_lastMediaActionTime`). The squash (`PlayGestureMiddleClickFeedback`) shows only on the folded music pill
    /// at rest.
    pub(crate) fn middle_click(&mut self) {
        let now = crate::easing::now_ms();
        if !self.gesture.media_ready(now, MIDDLE_DEBOUNCE_MS) {
            return;
        }
        self.pill.toggle_play_pause();
        if self.is_resting() && self.pill.music_shown() {
            self.gesture.pulse(Pulse::Middle, now);
        }
    }

    /// The wheel over the folded pill, `raw` in `WM_MOUSEWHEEL` units. Returns whether a frame is needed.
    /// The volume HUD steps the pill's media session, and shows only while the pill shows music.
    pub(crate) fn compact_wheel(&mut self, raw: i32) -> bool {
        if self.rt.is_expanded() {
            return false;
        }
        self.overlays
            .compact_wheel(raw, &self.pill.media_source(), self.pill.music_shown())
    }

    /// A press on the folded pill makes the volume wheel ignore the next moments.
    pub(crate) fn suppress_compact_wheel(&self) {
        self.overlays.suppress_compact_wheel();
    }

    /// Whether dictation, music or a timer keeps the folded notch from idling away.
    pub(crate) fn keeps_awake(&self) -> bool {
        self.pill.keeps_awake()
    }

    /// Whether the drawn notch rounds its top corners too (island or garland), as `NotchBridge.round-top`.
    pub(crate) fn round_top(&self) -> bool {
        self.metrics.island || self.look == PillLook::Garland
    }

    /// Whether page point `p` is on the pin.
    pub(crate) fn pin_hit(&self, (x, y): (f32, f32)) -> bool {
        status_target_hit(x, y, self.page_width() - self.pin_right)
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "a page width in DIPs fits in f32"
    )]
    fn page_width(&self) -> f32 {
        self.rt.page_target().0 as f32
    }

    /// Whether the folded pill's liquid edge drifts (`Shell::pill_liquid_moving`).
    fn liquid_moving(&self, cfg: &NotchSettings) -> bool {
        !self.rt.is_expanded()
            && cfg.pill_animate
            && !self.metrics.island
            && !self.saver_seen
            && !crate::glass::is_glass_style(&cfg.notch_style)
    }

    /// One tick: tweens, the folded pill's liquid edge, the navigation row and the active page, pushed to `ui`.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::too_many_lines,
        reason = "DIP geometry and opacities pushed to Slint fit in f32; one property per line"
    )]
    pub(crate) fn frame(
        &mut self,
        cx: &PageCx<'_>,
        input: FrameIn,
        cfg: &NotchSettings,
    ) -> FrameOut {
        let now_ms = self.rt.now_ms();
        let accent = theme::accent();
        let accent = (accent.0, accent.1, accent.2);
        let theme_id = theme::palette().id;
        let theme_look = theme::look();
        if self.last_accent != Some(accent)
            || self.last_theme != theme_id
            || self.last_look != theme_look
        {
            self.last_accent = Some(accent);
            self.last_theme = theme_id;
            self.last_look = theme_look;
            crate::slint_ui::sync_theme(cx.ui);
            crate::slint_ui::sync_notch_look(cx.ui);
        }
        let glass = crate::glass::look(cfg, accent);
        if self.last_glass != Some(glass) {
            self.last_glass = Some(glass);
            push_glass(&cx.ui.global::<NotchBridge<'_>>(), glass);
        }
        let saver = self.pill.battery_saver();
        if saver != self.saver_seen {
            self.saver_seen = saver;
            self.set_reduce_motion(saver);
        }
        // The folded pill's content sets its width.
        let width = self.pill.target_width(cfg);
        self.rt.set_pill_width(width, &self.metrics);
        // A page whose box follows its content (the audio rows, the AI quota rows) re-tweens the panel when it changed.
        let size = self.page_size();
        let target = self.rt.page_target();
        if (size.0 - target.0).abs() > 0.5 || (size.1 - target.1).abs() > 0.5 {
            self.rt.set_page_size(size, &self.metrics);
        }
        // The greeting, banner queue and volume HUD shape the outline before it is read.
        let expanded_width = size.0;
        self.overlays.step(
            &mut self.rt,
            &StepIn {
                metrics: &self.metrics,
                cfg,
                expanded_width,
            },
        );
        // The greeting or a banner card covers the pill; the volume HUD also replaces its content (as of the last push).
        let covered = self.overlays.covers();
        let hidden = covered || self.overlays.covers_pill();
        let look = if self.rt.is_expanded() || hidden {
            PillLook::Notch
        } else {
            self.pill.look()
        };
        let mut o = self.rt.outline(&self.metrics);
        match look {
            PillLook::Notch => {}
            PillLook::Pet => {
                o.height = f64::from(PET_HEIGHT_DIP);
                o.radius = f64::from(PET_RADIUS_DIP);
            }
            PillLook::Garland => o.radius = o.height / 2.0,
        }
        // The folded pill grows 8% while the pointer rests on it; the test uses the unscaled body, so the growth
        // cannot make the pointer leave it.
        let top = self.metrics.top_offset_dip();
        let at_rest = notch_rect(input.window_w, &o, top);
        let hovered = look == PillLook::Notch
            && !covered
            && !self.rt.is_expanded()
            && !self.rt.animating()
            && self.rt.wants_shown()
            && (at_rest.x..=at_rest.x + at_rest.w).contains(&input.cursor.0)
            && (at_rest.y..=at_rest.y + at_rest.h).contains(&input.cursor.1);
        self.rt.set_hover(hovered, &self.metrics);
        let fx_now = crate::easing::now_ms();
        let music_folded = look == PillLook::Notch
            && !covered
            && !self.rt.is_expanded()
            && !self.rt.animating()
            && self.rt.wants_shown()
            && self.pill.music_shown();
        let copied = self
            .clip_events
            .try_iter()
            .any(|e| matches!(e, crate::clipboard_feed::FeedEvent::Captured(_)));
        if copied && !self.rt.is_expanded() && !self.rt.animating() && !covered {
            self.gesture.pulse(Pulse::ClipboardPeek, fx_now);
            if self.pill.music_shown() {
                self.fx.peek(fx_now);
            }
        }
        if !music_folded {
            self.fx.cancel_peek();
        }
        // Snapshots: `VNOTCH_PILL_FX=hover|peek` with `--pill music` shows the state settled.
        let forced = crate::debug_samples::pill_fx().filter(|_| music_folded);
        if forced == Some("peek") && !self.fx.peeking() {
            self.fx.peek(fx_now - 800.0);
        }
        let island = self.metrics.island;
        let (gw, gh) = if island { (24.0, 22.0) } else { (32.0, 36.0) };
        let want_hover = music_folded && !self.fx.peeking() && !cfg.enable_hover_expand && {
            let (px, py) = (input.cursor.0 - at_rest.x, input.cursor.1 - at_rest.y);
            if self.fx.hovered() {
                // The exit zone is the grown pill plus 22 DIPs (`CompactThumbnailHoverExitMargin`).
                (-22.0 - gw / 2.0..=at_rest.w + gw / 2.0 + 22.0).contains(&px)
                    && (-22.0..=at_rest.h + gh + 22.0).contains(&py)
            } else {
                self.pill.thumb_at(px as f32, py as f32, (at_rest.w as f32, at_rest.h as f32))
            }
        };
        let want_hover = want_hover || forced == Some("hover");
        if want_hover && !self.fx.hovered() && forced.is_some() {
            self.fx.set_hover(true, fx_now - 1e4);
        }
        self.fx.set_hover(want_hover, fx_now);
        self.fx.set_glow(hovered, fx_now);
        let fx_live = self.fx.animating(fx_now);
        let fx_look = self.fx.look(fx_now, island);
        let reveal = self.rt.reveal();
        if look == PillLook::Notch {
            o.width *= 1.0 + (reveal.hover_scale - 1.0) * (1.0 - f64::from(o.content_alpha));
            if o.content_alpha <= 0.01 {
                o.width += f64::from(fx_look.grow.0);
                o.height += f64::from(fx_look.grow.1);
                let grown = f64::from(fx_look.grow.1) / gh;
                o.radius += (if island { o.height / 2.0 } else { 24.0 } - o.radius) * grown;
            }
        }
        // Auto-hide: the notch slides up out of the screen by its height plus 10 DIPs while it fades.
        self.sliding = reveal.shown < 1.0;
        if self.sliding {
            o.offset.1 -= (1.0 - reveal.shown) * (o.height + 10.0);
            o.notch_alpha *= reveal.shown_alpha;
        }
        let mut rect = notch_rect(input.window_w, &o, top);
        let garland = look == PillLook::Garland;
        if garland {
            rect.y += f64::from(GARLAND_DROP_DIP);
        }
        self.look = look;
        let ears = self.metrics.ears() && !garland && !self.sliding;
        let bridge = cx.ui.global::<NotchBridge<'_>>();
        bridge.set_notch_x(rect.x as f32);
        bridge.set_notch_y(rect.y as f32);
        bridge.set_notch_w(rect.w as f32);
        bridge.set_notch_h(rect.h as f32);
        bridge.set_radius(rect.radius as f32);
        bridge.set_round_top(self.metrics.island || garland);
        bridge.set_ears(ears);
        bridge.set_notch_alpha(o.notch_alpha);
        bridge.set_content_alpha(o.content_alpha);
        bridge.set_glow_alpha(self.fx.glow(fx_now));
        let morph_look = self.thumb_morph.as_ref().and_then(|m| m.look(crate::easing::now_ms()));
        if morph_look.is_none() {
            self.thumb_morph = None;
        }
        let pill_bridge = cx.ui.global::<PillBridge<'_>>();
        pill_bridge.set_morph_on(morph_look.is_some());
        if let (Some(look), Some(morph)) = (morph_look, &self.thumb_morph) {
            pill_bridge.set_morph_image(morph.image.clone());
            pill_bridge.set_morph_x(look.x);
            pill_bridge.set_morph_y(look.y);
            pill_bridge.set_morph_size(look.size);
            pill_bridge.set_morph_radius(look.radius);
        }
        cx.ui.global::<MediaBridge<'_>>().set_cover_hold(morph_look.is_some());
        let (pill_alpha, pill_scale) = self.pill_enter(fx_now, self.rt.is_expanded(), o.content_alpha <= 0.01);
        bridge.set_pill_alpha(pill_alpha);
        bridge.set_pill_scale(pill_scale);
        let gesture_now = crate::easing::now_ms();
        if self.pill.take_track_bounce() && !self.rt.is_expanded() {
            self.gesture.pulse(Pulse::TrackChange, gesture_now);
        }
        let gesture_live = self.gesture.animating(gesture_now);
        let gesture = self.gesture.look(gesture_now);
        let bounds = super::geometry::gesture_bounds(
            &rect,
            f64::from(gesture.dx),
            (f64::from(gesture.sx), f64::from(gesture.sy)),
        );
        bridge.set_gesture_dx(gesture.dx);
        bridge.set_gesture_sx(gesture.sx);
        bridge.set_gesture_sy(gesture.sy);
        if fx_look.copied != self.copied_shown {
            self.copied_shown = fx_look.copied;
            self.pill.set_copied(fx_look.copied);
        }
        let mut wake = if self.rt.animating() || self.rt.ambient_animating() || gesture_live || fx_live || self.collapsed_at.is_some() || morph_look.is_some() {
            Wake::Frame
        } else {
            Wake::Idle
        };
        wake = wake.min(self.overlays.push(
            cx.ui,
            &PushIn {
                outline: &o,
                rect: &rect,
                cursor: input.cursor,
                animating: self.rt.animating(),
            },
        ));
        let folded = o.content_alpha <= 0.01;
        // A covered pill is not compact either.
        self.pill.set_compact(self.is_resting() && !covered);
        let expanded = self.rt.is_expanded();
        self.pill.tick(
            now_ms,
            crate::bluetooth_feed::NotchFlags {
                visible: true,
                animating: self.rt.animating(),
                expanded,
                music_expanded: expanded && self.view == NotchView::Media,
            },
            covered,
        );
        let motion = folded.then(|| self.pill_motion(&rect, input.cursor, (cfg, look)));
        // The sag path is refreshed only while folded; mid-tween the solid body follows the growing rectangle instead.
        let sag = sag_amount(ears, o.content_alpha).filter(|_| motion.is_some());
        let motion = motion.map(|m| if sag.is_some() { m } else { m.at_rest() });
        bridge.set_sag(sag.is_some());
        if let (Some(amount), Some(motion)) = (sag, motion) {
            let path = sag_path(&rect, motion, amount, self.metrics.island);
            if path != self.sag_shown {
                bridge.set_sag_path(path.as_str().into());
                self.sag_shown = path;
            }
            // The reach keeps easing back after the liquid animation is switched off, so it needs frames to finish.
            let settling = self.flow.settling();
            if (self.liquid_moving(cfg) || settling)
                && let Some(period) = self.liquid_period(
                    cfg,
                    settling || pointer_pulls(&rect, input.cursor, motion, cfg.pill_cursor_reach),
                )
            {
                wake = wake.min(Wake::After(period));
            }
        }
        if let (true, false, Some(motion)) = (folded, hidden, motion) {
            let pill_in = self.pill_in(&rect, input.cursor, motion, fx_look);
            wake = wake.min(self.push_pill(&pill_bridge, &pill_in, now_ms));
        } else if !self.pill_rows.is_empty() || self.thumb_shown {
            self.pill_rows.clear();
            pages::set_rows(&self.pill_model, Vec::new());
            pill_bridge.set_thumb_visible(false);
            self.thumb_shown = false;
        }
        let content = o.content_alpha > 0.01 && !covered;
        wake = wake.min(push_dictation(&bridge, content, self.saver_seen));
        if content {
            wake = wake.min(self.push_tabs(&bridge, now_ms));
            if self.view == NotchView::Media {
                // The Media page's weather slot reads the folded pill's feed, the notch's one weather feed.
                pages::media::set_weather(self.pill.sensors().weather_state());
            }
            push_reveal(&bridge, &reveal);
            wake = wake.min(self.push_page(cx, &bridge));
            wake = wake.min(self.push_switch(&bridge));
            wake = wake.min(self.push_status(&bridge, &rect));
        } else if let Some(old) = self.page_shown.take() {
            // The content faded out: the page is no longer shown (a page with typing ends it and saves).
            if let Some(page) = self.pages.iter_mut().find(|p| p.view() == old) {
                page.shown(cx, false);
            }
        }
        bridge.set_pinned(pin::pinned());
        // The countdown-complete overlay on the folded pill, the collapse a
        // completion asks for and the restart button's request to open the Timer page.
        wake = wake.min(pages::timer::pill_frame(
            cx.ui,
            self.rt.is_expanded(),
            (rect.w, rect.h),
        ));
        if pages::timer::take_collapse() {
            self.set_expanded(false, cfg);
            wake = Wake::Frame;
        }
        if pages::timer::take_open() {
            self.set_expanded(true, cfg);
            self.set_view(NotchView::Timer);
            wake = Wake::Frame;
        }
        // A card, HUD, glance or layout can end during this frame, after the rows and width were decided: draw once
        // more, or the folded pill stays blank or at the old width until the next resting tick.
        if (self.overlays.covers() || self.overlays.covers_pill()) != hidden
            || (!self.rt.is_expanded() && (self.pill.target_width(cfg) - width).abs() >= 0.5)
        {
            wake = Wake::Frame;
        }
        FrameOut { rect, bounds, wake }
    }

    /// The folded content's entrance after a collapse (`CollapseNotch`): the music layout fades in after 180 ms over
    /// 220 ms (power-out 3), any other content over 400 ms with a spring zoom from 0.8. Returns opacity and scale.
    #[allow(clippy::cast_possible_truncation, reason = "opacity and scale fit in f32")]
    fn pill_enter(&mut self, now: f64, expanded: bool, folded: bool) -> (f32, f32) {
        if expanded {
            self.collapsed_at = None;
            self.was_expanded = true;
        } else if self.was_expanded && folded {
            // The entrance starts when the folded pill first shows, not when the collapse starts.
            self.collapsed_at = Some(now);
            self.was_expanded = false;
        }
        let Some(at) = self.collapsed_at else {
            return (1.0, 1.0);
        };
        let e = now - at;
        let music = self.pill.music_shown();
        let (delay, fade_ms) = if music { (180.0, 220.0) } else { (0.0, 400.0) };
        let alpha = Ease::PowerOut(3.0).apply((e - delay) / fade_ms);
        let scale = if music { 1.0 } else { 0.8 + 0.2 * Ease::Spring.apply(e / 400.0) };
        if e >= delay + fade_ms.max(400.0) {
            self.collapsed_at = None;
        }
        (alpha as f32, scale as f32)
    }

    /// How often the moving liquid edge ticks: at [`LIQUID_PERIOD`] while the pointer pulls it or the music ripples
    /// it; else as often as the drift moves it [`DRIFT_STEP_PX`], at most [`DRIFT_PERIOD_MAX`] apart. `None` when
    /// nothing moves it (a flat wave).
    fn liquid_period(&self, cfg: &NotchSettings, pulled: bool) -> Option<Duration> {
        if pulled {
            return Some(LIQUID_PERIOD);
        }
        // The fastest the wave's edge moves vertically: amplitude times angular speed, in pixels per second.
        let speed = f64::from(crate::pill_motion::WAVE_DEPTH_DIP)
            * cfg.pill_wave_depth
            * std::f64::consts::TAU
            * 1000.0
            / f64::from(crate::notch::pill_flow::DRIFT_PERIOD_MS)
            * cfg.pill_wave_speed
            * f64::from(self.scale);
        (speed > 1e-3).then(|| {
            Duration::from_secs_f64(DRIFT_STEP_PX / speed).clamp(LIQUID_PERIOD, DRIFT_PERIOD_MAX)
        })
    }

    /// What the pill draws with this frame: its size, the pointer in it and the liquid edge's motion.
    #[allow(clippy::cast_possible_truncation, reason = "DIP geometry fits in f32")]
    fn pill_in(
        &self,
        rect: &NotchRect,
        cursor: (f64, f64),
        motion: PillMotion,
        fx: super::pill_hover::Look,
    ) -> PillIn {
        PillIn {
            size: (rect.w as f32, rect.h as f32),
            scale: self.scale,
            pointer: ((cursor.0 - rect.x) as f32, (cursor.1 - rect.y) as f32),
            motion: motion.with_reach_in_pill_px(rect.x, self.scale),
            radius_dip: rect.radius as f32,
            reduce_motion: self.saver_seen,
            privacy_alpha: self.overlays.privacy_alpha(),
            fx,
        }
    }

    /// Pushes the pill's content: rows, artwork thumbnail, and returns its next wake.
    fn push_pill(&mut self, bridge: &PillBridge<'_>, input: &PillIn, now_ms: f64) -> Wake {
        let frame = self.pill.frame(input, now_ms);
        if frame.rows != self.pill_rows {
            pages::set_rows(&self.pill_model, frame.rows.clone());
            self.pill_rows = frame.rows;
        }
        // The collapse flight carries the artwork until it lands on the pill's slot.
        let landing = self.thumb_morph.as_ref().is_some_and(|m| !m.expanding());
        match &frame.thumb {
            Some(thumb) if !landing => {
                bridge.set_thumb(thumb.image.clone());
                bridge.set_thumb_x(thumb.at.0);
                bridge.set_thumb_y(thumb.at.1);
                bridge.set_thumb_size(THUMB_SIZE * thumb.scale);
                bridge.set_thumb_radius(THUMB_RADIUS * thumb.scale);
                bridge.set_thumb_visible(true);
            }
            _ => bridge.set_thumb_visible(false),
        }
        self.thumb_shown = frame.thumb.is_some();
        if let Some(thumb) = frame.thumb.as_ref().filter(|_| !landing) {
            bridge.set_thumb_prev_visible(thumb.prev.is_some());
            if let Some(prev) = &thumb.prev {
                bridge.set_thumb_prev(prev.clone());
            }
            bridge.set_thumb_alpha(thumb.look.alpha);
            bridge.set_thumb_scale(thumb.look.scale);
            bridge.set_thumb_prev_alpha(thumb.look.prev_alpha);
            bridge.set_thumb_prev_scale(thumb.look.prev_scale);
        }
        frame.wake
    }

    /// The status row's battery and update glyphs, and the pin's place beside them.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::too_many_lines,
        reason = "DIP geometry fits in f32; the battery, the update glyph and the pin's place read best together"
    )]
    fn push_status(&mut self, bridge: &NotchBridge<'_>, rect: &NotchRect) -> Wake {
        let cx = PillCx::new(self.scale);
        let space = NotchSpace::for_popup(self.scale, rect.w as f32, rect.h as f32);
        let view = self.view;
        let battery = self.pill.sensors().battery_present() && view != NotchView::AiUsage;
        let update = matches!(view, NotchView::Media | NotchView::AiUsage) && update_offered();
        if battery && let Err(e) = self.pill.sensors().draw_battery(&cx, &space) {
            log::error("NOTCH", &format!("status battery failed: {e}"));
        }
        if update {
            let from_right = |dip: f32| space.width - dip;
            let size = (18.0, 18.0);
            let at = space.centered((from_right(UPDATE_RIGHT), STATUS_TOP), size);
            let _ = cx.icon(icon_data::UPDATE, at, UPDATE_GREEN);
            if let Some(progress) = update_progress_label() {
                let label = crate::widgets::canvas::text(&progress, 10.0, theme::ink_dim(), &cx);
                let _ = cx.text_anchored(
                    &label,
                    (space.x(space.width - 14.0), space.y(35.5)),
                    crate::draw::Anchor::Right,
                );
            }
        }
        let battery_shown = battery;
        // On the Clipboard tray the pin sits left of the page's own header icons.
        self.pin_right = if view == NotchView::Secondary || (battery_shown && update) {
            PIN_RIGHT_TRAY
        } else if battery_shown {
            PIN_RIGHT_BATTERY
        } else {
            PIN_RIGHT
        };
        bridge.set_pin_right(self.pin_right);
        let battery_reserve = if battery_shown {
            self.pill.sensors().battery_far().unwrap_or(0.0)
        } else {
            0.0
        };
        bridge.set_battery_reserve(battery_reserve);
        let rows = cx.rows();
        if rows != self.status_rows {
            pages::set_rows(&self.status_model, rows.clone());
            self.status_rows = rows;
        }
        // The charging battery pulses, and a running update download shows its progress; keep ticking while they show.
        if update && update_progress_label().is_some() {
            Wake::After(Duration::from_millis(33))
        } else if battery && !self.pill.sensors().battery_snapshot().is_charging {
            // Keep the battery reading fresh: the feed polls once a second.
            Wake::After(Duration::from_secs(1))
        } else if battery && self.pill.sensors().battery_snapshot().is_charging {
            Wake::After(Duration::from_millis(50))
        } else {
            Wake::Idle
        }
    }

    /// The liquid edge's drift and reach toward the pointer, in window DIPs, with the music ripple and the pet's
    /// flat body. `style` is the settings and the pill's look.
    #[allow(clippy::cast_possible_truncation, reason = "DIP geometry fits in f32")]
    fn pill_motion(
        &mut self,
        rect: &NotchRect,
        cursor: (f64, f64),
        style: (&NotchSettings, PillLook),
    ) -> PillMotion {
        let at = Placement {
            pill: (rect.x as f32, rect.w as f32, (rect.y + rect.h) as f32),
            cursor: (cursor.0 as f32, cursor.1 as f32),
            scale: 1.0,
        };
        let motion = self.flow.step(self.rt.now_ms(), &at, style.0);
        PillMotion {
            ripple: if style.0.pill_animate { self.pill.ripple(self.rt.now_ms()) } else { None },
            depth: if style.1 == PillLook::Pet {
                0.0
            } else {
                motion.depth
            },
            ..motion
        }
    }

    /// Pushes the tab strip when it changed; the strip animates while a tab glides.
    fn push_tabs(&mut self, bridge: &NotchBridge<'_>, now_ms: f64) -> Wake {
        let plain = self.reorder.dragging() || self.reorder.animating(now_ms);
        let label = i18n::tr(nav::tab_key(self.view));
        if self.nav_label.as_deref() != Some(label.as_str()) {
            self.nav_label_extra = self.measure_nav_label(&label);
            self.nav_label = Some(label);
        }
        let layout = self.nav_layout(self.nav_label_extra);
        self.nav_layout = layout;
        bridge.set_nav_slot(layout.slot);
        bridge.set_nav_pitch(layout.pitch);
        bridge.set_nav_icon(layout.icon);
        let active = self
            .tabs
            .iter()
            .position(|t| *t == self.view)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1);
        let glide: Vec<(f64, f64, f64)> = (0..self.tabs.len())
            .map(|i| self.reorder.visual(i, now_ms))
            .collect();
        let next = TabsShown {
            tabs: self.tabs.clone(),
            active,
            glide,
            plain,
        };
        if self.tabs_shown.as_ref() != Some(&next) {
            push_tab_model(&self.tab_model, &next);
            bridge.set_active(active);
            bridge.set_active_label(self.nav_label.clone().unwrap_or_default().into());
            bridge.set_plain(plain);
            self.tabs_shown = Some(next);
        }
        if self.reorder.animating(now_ms) {
            Wake::Frame
        } else {
            Wake::Idle
        }
    }

    /// Pushes the tab switch's offsets and opacities; the old page is dropped when it ends.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "offsets in DIPs and opacities fit in f32"
    )]
    fn push_switch(&mut self, bridge: &NotchBridge<'_>) -> Wake {
        let Some(switch) = self.switch else {
            if !bridge.get_prev_page().is_empty() {
                bridge.set_prev_page("".into());
                bridge.set_page_dx(0.0);
                bridge.set_page_alpha(1.0);
            }
            return Wake::Idle;
        };
        let frame = switch_frame(self.rt.now_ms() - switch.since, switch.dir);
        if frame.done {
            self.switch = None;
            return self.push_switch(bridge);
        }
        bridge.set_prev_page(switch.from.into());
        bridge.set_prev_w(switch.size.0 as f32);
        bridge.set_prev_h(switch.size.1 as f32);
        bridge.set_prev_dx(frame.leave.0 as f32);
        bridge.set_prev_alpha(frame.leave.1 as f32);
        bridge.set_page_dx(frame.enter.0 as f32);
        bridge.set_page_alpha(frame.enter.1 as f32);
        Wake::Frame
    }

    /// Pushes the page box and syncs the active page.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a page box in DIPs fits in f32"
    )]
    fn push_page(&mut self, cx: &PageCx<'_>, bridge: &NotchBridge<'_>) -> Wake {
        let (w, h) = self.page_size();
        bridge.set_page_w(w as f32);
        bridge.set_page_h(h as f32);
        if self.page_shown != Some(self.view) {
            if let Some(old) = self.page_shown
                && let Some(page) = self.pages.iter_mut().find(|p| p.view() == old)
            {
                page.shown(cx, false);
                // A tab switch inside the open notch glides; the first page of an opening does not.
                if !self.saver_seen && self.rt.is_expanded() && !page.id().is_empty() {
                    let at = |v| self.tabs.iter().position(|t| *t == v);
                    let dir = match (at(old), at(self.view)) {
                        (Some(from), Some(to)) if to < from => -1.0,
                        _ => 1.0,
                    };
                    self.switch = Some(PageSwitch {
                        since: self.rt.now_ms(),
                        from: page.id(),
                        size: self.page_box,
                        dir,
                    });
                }
            }
            let id = match self.pages.iter_mut().find(|p| p.view() == self.view) {
                Some(page) => {
                    page.shown(cx, true);
                    page.id()
                }
                None => "",
            };
            bridge.set_page(id.into());
            self.page_shown = Some(self.view);
        }
        self.page_box = (w, h);
        let view = self.view;
        let wake = self
            .pages
            .iter_mut()
            .find(|p| p.view() == view)
            .map_or(Wake::Idle, |page| page.sync(cx, Instant::now()));
        // A page whose box follows its state (LocalSend) learns that state in `sync`: draw this frame at the new box.
        let (sw, sh) = self.page_size();
        if (sw - w).abs() > 0.5 || (sh - h).abs() > 0.5 {
            bridge.set_page_w(sw as f32);
            bridge.set_page_h(sh as f32);
            self.page_box = (sw, sh);
        }
        wake
    }
}

// The host's input reaches the banner queue, the greeting and the volume HUD through these.
impl Shell {
    /// Starts the live overlays: the startup greeting (when its setting is on), the notification listener and the
    /// agents' server. Not part of [`Shell::new`] so a snapshot starts nothing.
    pub(crate) fn start_overlays(&mut self, cfg: &NotchSettings) {
        let expanded = self.page_size();
        self.overlays.start(cfg, &self.metrics, expanded);
    }

    /// Forces an overlay for the offscreen snapshot (`VNOTCH_OVERLAY`); returns whether `spec` named one.
    pub(crate) fn fixture_overlay(&mut self, spec: &str) -> bool {
        self.overlays.fixture(&mut self.rt, &self.metrics, spec)
    }

    /// Whether the greeting or a banner card is on screen: clicks, hover expansion and idle hiding wait for it.
    pub(crate) fn overlay_blocks(&self) -> bool {
        self.overlays.blocks()
    }

    /// A left press at window point `w` (DIPs) lands on a banner card.
    pub(crate) fn overlay_press(&mut self, w: (f64, f64)) -> bool {
        self.overlays.press(w)
    }

    /// The pointer moved with a card pressed; returns whether the notch moved.
    pub(crate) fn overlay_move(&mut self, w: (f64, f64)) -> bool {
        self.overlays.drag(&mut self.rt, w)
    }

    /// The card's press ended at window point `w`: a swipe, a click or a button of the agent card.
    pub(crate) fn overlay_release(&mut self, rect: &NotchRect, w: (f64, f64)) {
        self.overlays
            .release(&mut self.rt, w, (w.0 - rect.x, w.1 - rect.y));
    }

    /// The card's press was lost.
    pub(crate) fn overlay_cancel(&mut self) {
        self.overlays.cancel(&mut self.rt);
    }

    /// A right click dismisses the banner card; returns whether one was up.
    pub(crate) fn overlay_dismiss(&mut self) -> bool {
        self.overlays.dismiss(&mut self.rt)
    }
}

/// Whether the pointer or the music pulls the folded pill's liquid edge now (`Shell::liquid_period`): with the cursor
/// reach on, the pointer within [`NEAR_DIP`] of the pill, or a reach or ripple in progress.
fn pointer_pulls(rect: &NotchRect, (x, y): (f64, f64), motion: PillMotion, reach_on: bool) -> bool {
    let near = reach_on
        && x > rect.x - NEAR_DIP
        && x < rect.x + rect.w + NEAR_DIP
        && y < rect.y + rect.h + NEAR_DIP * 1.5;
    near || motion.reach > 0.001 || motion.ripple.is_some()
}

/// The page box of `view`: its Slint page's size, or the former page's size while it has none.
fn page_size(pages: &[Box<dyn NotchPage>], view: NotchView, island: bool) -> (f64, f64) {
    pages.iter().find(|p| p.view() == view).map_or_else(
        || crate::widgets::notch_chrome::page_size(view, island),
        |p| p.size(island),
    )
}

/// Pushes the open notch's content motion: the page's rise, the rows' slide and the gear's pop.
#[allow(
    clippy::cast_possible_truncation,
    reason = "offsets in DIPs fit in f32"
)]
fn push_reveal(bridge: &NotchBridge<'_>, reveal: &Reveal) {
    bridge.set_page_dy(reveal.page_dy as f32);
    bridge.set_chrome_alpha(reveal.chrome_alpha);
    bridge.set_chrome_dy(reveal.chrome_dy as f32);
    bridge.set_gear_alpha(reveal.gear_alpha);
    bridge.set_gear_scale(reveal.gear_scale);
}

/// Shows the dictation strip while voice typing runs and the open notch's content is visible; returns the wake that
/// keeps its bars moving (the elapsed time and a partial only need a slower one while `still`).
fn push_dictation(bridge: &NotchBridge<'_>, content: bool, still: bool) -> Wake {
    let Some(live) = content.then(dictation::current).flatten() else {
        bridge.set_dictating(false);
        return Wake::Idle;
    };
    let strip = dictation::strip(&live, still);
    bridge.set_dictating(true);
    bridge.set_dictation_busy(strip.busy);
    bridge.set_dictation_done(strip.done);
    bridge.set_dictation_copied(strip.copied);
    bridge.set_dictation_text(strip.text.into());
    bridge.set_dictation_pulse(strip.opacity);
    bridge.set_dictation_l0(strip.levels[0]);
    bridge.set_dictation_l1(strip.levels[1]);
    bridge.set_dictation_l2(strip.levels[2]);
    let slow = still || strip.done;
    Wake::After(Duration::from_millis(if slow { 100 } else { 33 }))
}

/// Pushes the glass skin's look to the notch body, or switches the skin off.
#[allow(
    clippy::cast_precision_loss,
    reason = "an outline width in tenths of a DIP is far below f32's exact integers"
)]
fn push_glass(bridge: &NotchBridge<'_>, look: Option<crate::glass::GlassLook>) {
    let color = |(r, g, b, a): crate::glass::Rgba| slint::Color::from_argb_u8(a, r, g, b);
    bridge.set_glass(look.is_some());
    if let Some(look) = look {
        bridge.set_glass_fill(color(look.fill));
        bridge.set_glass_edge(color(look.edge));
        bridge.set_glass_edge_width(look.edge_tenths as f32 / 10.0);
        bridge.set_glass_sheen(color(look.sheen));
        bridge.set_glass_backdrop_opacity(f32::from(look.backdrop) / 255.0);
        bridge.set_glass_tint_opacity(f32::from(look.tint) / 255.0);
        bridge.set_glass_grain_opacity(f32::from(look.grain) / 255.0);
        if look.grain > 0 {
            bridge.set_glass_grain(crate::glass::grain_image());
        }
        bridge.set_glass_touch(f32::from(look.touch) / 127.5);
    }
}

/// Replaces the tab model's rows with `shown`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "glide offsets and scales fit in f32"
)]
fn push_tab_model(model: &VecModel<NotchTab>, shown: &TabsShown) {
    let rows: Vec<NotchTab> = shown
        .tabs
        .iter()
        .zip(&shown.glide)
        .enumerate()
        .map(|(i, (view, (dx, dy, scale)))| {
            let active = i32::try_from(i).is_ok_and(|i| i == shown.active);
            NotchTab {
                icon: icon_for(*view, active).into(),
                label: i18n::tr(nav::tab_key(*view)).into(),
                active,
                dx: *dx as f32,
                dy: *dy as f32,
                scale: *scale as f32,
            }
        })
        .collect();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pill() -> NotchRect {
        NotchRect {
            x: 300.0,
            y: 0.0,
            w: 200.0,
            h: 32.0,
            radius: 10.0,
        }
    }

    #[test]
    fn a_tab_switch_slides_the_new_page_in_and_the_old_one_out() {
        let start = switch_frame(0.0, 1.0);
        assert_eq!(start.enter, (SWITCH_IN_DIP, 0.0));
        assert_eq!(start.leave, (0.0, 1.0));
        let back = switch_frame(0.0, -1.0);
        assert_eq!(back.enter.0, -SWITCH_IN_DIP);
        // The old page is gone after 190 ms, well before the new one has landed.
        let mid = switch_frame(SWITCH_OUT_MS, 1.0);
        assert!(mid.leave.1.abs() < 1e-9 && (mid.leave.0 + SWITCH_OUT_DIP).abs() < 1e-9);
        assert!(!mid.done && mid.enter.1 < 1.0);
        let end = switch_frame(SWITCH_IN_MS, 1.0);
        assert!(end.done && end.enter == (0.0, 1.0));
    }

    #[test]
    fn the_pointer_pulls_the_edge_only_near_the_pill_and_with_the_reach_on() {
        let flat = PillMotion {
            phase: 0.0,
            depth: 1.0,
            reach_x: 0.0,
            reach: 0.0,
            ripple: None,
        };
        assert!(pointer_pulls(&pill(), (400.0, 10.0), flat, true));
        assert!(!pointer_pulls(&pill(), (400.0, 10.0), flat, false));
        assert!(!pointer_pulls(&pill(), (50.0, 900.0), flat, true));
        let reaching = PillMotion { reach: 0.5, ..flat };
        assert!(pointer_pulls(&pill(), (50.0, 900.0), reaching, false));
    }
}
