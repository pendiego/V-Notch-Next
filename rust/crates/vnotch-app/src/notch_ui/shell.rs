//! The notch shell's state on Slint: the expansion and page-size tweens ([`Runtime`], the same timing source as the
//! `DirectComposition` notch), the navigation tabs and their reorder, the folded pill's liquid motion, and the pages.
//! Every tick it pushes the frame to [`NotchBridge`] and asks the active page to sync. It never touches the window:
//! `host.rs` owns the HWND, the region, input routing and the timers.

use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::settings::model::NotchSettings;

use super::bridge::{FrameRequest, Wake};
use super::geometry::{Flares, NotchRect, notch_rect, sag_amount, sag_path};
use super::pages::{self, NotchPage, PageCx};
use crate::gfx::PillMotion;
use crate::nav::{self, Reorder};
use crate::notch::pill_flow::{PillFlow, Placement};
use crate::notch::pin;
use crate::runtime::{Metrics, Runtime};
use crate::slint_ui::generated::{NotchBridge, NotchTab, NotchWindow};
use crate::widgets::shell::{
    GEAR_RIGHT, PIN_RIGHT, icon_for, initial_tabs, persist_tab_order, status_target_hit,
};
use crate::{i18n, icon_data, log};

/// Tick period of the folded pill's drifting liquid edge (`Shell::ambient_frame_ms` while collapsed).
const LIQUID_PERIOD: Duration = Duration::from_millis(33);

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
    flow: PillFlow,
    pages: Vec<Box<dyn NotchPage>>,
    tab_model: Rc<VecModel<NotchTab>>,
    tabs_shown: Option<TabsShown>,
    sag_shown: String,
    page_shown: Option<NotchView>,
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
            flow: PillFlow::default(),
            pages,
            tab_model: Rc::new(VecModel::default()),
            tabs_shown: None,
            sag_shown: String::new(),
            page_shown: None,
        }
    }

    /// Sets the properties that never change and wires every page. Call once, after the window exists.
    pub(crate) fn bind(&mut self, ui: &NotchWindow, frames: &FrameRequest) {
        let bridge = ui.global::<NotchBridge<'_>>();
        bridge.set_tabs(ModelRc::from(Rc::clone(&self.tab_model)));
        bridge.set_pin_icon(icon_data::NAV_PIN.into());
        bridge.set_pin_on_icon(icon_data::NAV_PIN_ON.into());
        bridge.set_gear_icon(icon_data::NAV_SETTINGS.into());
        bridge.set_ear_left(icon_data::EAR_LEFT.into());
        bridge.set_ear_right(icon_data::EAR_RIGHT.into());
        let cx = PageCx { ui, frames };
        for page in &mut self.pages {
            page.bind(&cx);
        }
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

    /// Whether the notch is expanded or expanding.
    pub(crate) fn is_expanded(&self) -> bool {
        self.rt.is_expanded()
    }

    /// Whether the notch rests collapsed with no animation running.
    pub(crate) fn is_resting(&self) -> bool {
        !self.rt.is_expanded() && !self.rt.animating()
    }

    /// Reduced motion (battery saver): expands and resizes jump. Hook for the wave-N1 battery feed.
    pub(crate) const fn set_reduce_motion(&mut self, on: bool) {
        self.rt.set_reduce_motion(on);
    }

    /// Whether the active page holds the keyboard while the notch is open.
    pub(crate) fn wants_keys(&self) -> bool {
        self.rt.is_expanded() && self.active_page().is_some_and(NotchPage::wants_keys)
    }

    /// The flares the region keeps: none for the island and glass looks, with edge room while folded.
    pub(crate) fn flares(&self) -> Flares {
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

    /// Starts expanding or collapsing; returns whether anything changed. Opening shows the Media page unless the
    /// settings reopen the last page.
    pub(crate) fn set_expanded(&mut self, expanded: bool, cfg: &NotchSettings) -> bool {
        if self.rt.is_expanded() == expanded {
            return false;
        }
        if expanded && !cfg.reopen_last_view_on_expand {
            self.set_view(NotchView::Media);
        }
        self.rt.set_expanded(expanded, &self.metrics);
        log::info("NOTCH", &format!("expanded={expanded} (slint)"));
        true
    }

    /// Switches to the page of `view` and tweens the panel to its size.
    pub(crate) fn set_view(&mut self, view: NotchView) {
        if self.view == view {
            return;
        }
        self.view = view;
        self.rt.set_page_size(self.page_size(), &self.metrics);
        log::info("NOTCH", &format!("view={view:?} (slint)"));
    }

    /// Re-reads the live settings: geometry, speed, hover margin and the tab bar. `scale` is the monitor's DPI scale.
    pub(crate) fn apply_settings(&mut self, cfg: &NotchSettings, scale: f64) {
        self.metrics = crate::metrics_from(cfg, scale);
        self.tabs = initial_tabs(cfg);
        if !self.tabs.contains(&self.view) {
            self.view = self.tabs.first().copied().unwrap_or(NotchView::Media);
        }
        self.rt.set_page_size(self.page_size(), &self.metrics);
        self.rt.hover.hover_zone_margin = self.metrics.hover_margin;
        self.tabs_shown = None;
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

    /// The tab cells `(left, width)` as drawn: plain slots, the active one widened by its label (`label_extra`).
    fn tab_cells(&self, label_extra: f32) -> Vec<(f32, f32)> {
        let active = self.tabs.iter().position(|t| *t == self.view);
        let mut cells = nav::uniform_cells(self.tabs.len());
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
        self.reorder.move_to(x, now, self.tabs.len())
    }

    /// Ends a tab press: a reorder moves the tab and saves the order; a plain press opens the tab. Returns whether
    /// anything changed.
    pub(crate) fn nav_release(&mut self, index: usize) -> bool {
        let now = self.rt.now_ms();
        match self.reorder.release(now, self.tabs.len()) {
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

    /// Whether page point `p` is on the settings gear.
    pub(crate) fn gear_hit(&self, (x, y): (f32, f32)) -> bool {
        status_target_hit(x, y, self.page_width() - GEAR_RIGHT)
    }

    /// Whether page point `p` is on the pin.
    pub(crate) fn pin_hit(&self, (x, y): (f32, f32)) -> bool {
        status_target_hit(x, y, self.page_width() - PIN_RIGHT)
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
        // Wave-N1 hooks: the pill content's width (music, readout, pet) and the greeting / volume HUD overlay.
        self.rt.set_pill_width(self.metrics.width, &self.metrics);
        self.rt.set_overlay(None);
        let o = self.rt.outline(&self.metrics);
        let rect = notch_rect(input.window_w, &o, self.metrics.top_offset_dip());
        let ears = self.metrics.ears();
        let bridge = cx.ui.global::<NotchBridge<'_>>();
        bridge.set_notch_x(rect.x as f32);
        bridge.set_notch_y(rect.y as f32);
        bridge.set_notch_w(rect.w as f32);
        bridge.set_notch_h(rect.h as f32);
        bridge.set_radius(rect.radius as f32);
        bridge.set_round_top(self.metrics.island);
        bridge.set_ears(ears);
        bridge.set_notch_alpha(o.notch_alpha);
        bridge.set_content_alpha(o.content_alpha);
        let mut wake = if self.rt.animating() {
            Wake::Frame
        } else {
            Wake::Idle
        };
        let sag = sag_amount(ears, o.content_alpha);
        bridge.set_sag(sag.is_some());
        if let Some(amount) = sag {
            let motion = self.pill_motion(&rect, input.cursor, cfg);
            let path = sag_path(&rect, motion, amount, self.metrics.island);
            if path != self.sag_shown {
                bridge.set_sag_path(path.as_str().into());
                self.sag_shown = path;
            }
            if self.liquid_moving(cfg) {
                wake = wake.min(Wake::After(LIQUID_PERIOD));
            }
        }
        if o.content_alpha > 0.01 {
            wake = wake.min(self.push_tabs(&bridge, now_ms));
            wake = wake.min(self.push_page(cx, &bridge));
        }
        bridge.set_pinned(pin::pinned());
        FrameOut { rect, wake }
    }

    /// The liquid edge's drift and reach toward the pointer, in window DIPs.
    #[allow(clippy::cast_possible_truncation, reason = "DIP geometry fits in f32")]
    fn pill_motion(
        &mut self,
        rect: &NotchRect,
        cursor: (f64, f64),
        cfg: &NotchSettings,
    ) -> PillMotion {
        let at = Placement {
            pill: (rect.x as f32, rect.w as f32, (rect.y + rect.h) as f32),
            cursor: (cursor.0 as f32, cursor.1 as f32),
            scale: 1.0,
        };
        // Wave-N1 hook: the music ripple (`Shell::pill_ripple`) rides on this motion.
        self.flow.step(self.rt.now_ms(), &at, cfg)
    }

    /// Pushes the tab strip when it changed; the strip animates while a tab glides.
    fn push_tabs(&mut self, bridge: &NotchBridge<'_>, now_ms: f64) -> Wake {
        let active = self
            .tabs
            .iter()
            .position(|t| *t == self.view)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1);
        let glide: Vec<(f64, f64, f64)> = (0..self.tabs.len())
            .map(|i| self.reorder.visual(i, now_ms))
            .collect();
        let plain = self.reorder.dragging() || self.reorder.animating(now_ms);
        let next = TabsShown {
            tabs: self.tabs.clone(),
            active,
            glide,
            plain,
        };
        if self.tabs_shown.as_ref() != Some(&next) {
            push_tab_model(&self.tab_model, &next);
            bridge.set_active(active);
            bridge.set_active_label(i18n::tr(nav::tab_key(self.view)).into());
            bridge.set_plain(plain);
            self.tabs_shown = Some(next);
        }
        if self.reorder.animating(now_ms) {
            Wake::Frame
        } else {
            Wake::Idle
        }
    }

    /// Pushes the page box and syncs the active page; a tab without a Slint page shows the placeholder.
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
            }
            let id = match self.pages.iter_mut().find(|p| p.view() == self.view) {
                Some(page) => {
                    page.shown(cx, true);
                    page.id()
                }
                None => "",
            };
            bridge.set_page(id.into());
            bridge.set_placeholder(
                format!(
                    "{} is drawn by the Direct2D notch until wave N1 ports it.\nRun without --slint-notch for this page.",
                    i18n::tr(nav::tab_key(self.view))
                )
                .into(),
            );
            self.page_shown = Some(self.view);
        }
        let view = self.view;
        self.pages
            .iter_mut()
            .find(|p| p.view() == view)
            .map_or(Wake::Idle, |page| page.sync(cx, Instant::now()))
    }
}

/// The page box of `view`: its Slint page's size, or the Direct2D page's size while it has none.
fn page_size(pages: &[Box<dyn NotchPage>], view: NotchView, island: bool) -> (f64, f64) {
    pages.iter().find(|p| p.view() == view).map_or_else(
        || crate::widgets::page_size(view, island),
        |p| p.size(island),
    )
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
        .map(|(i, (view, (dx, dy, scale)))| NotchTab {
            icon: icon_for(*view).into(),
            label: i18n::tr(nav::tab_key(*view)).into(),
            active: i32::try_from(i).is_ok_and(|i| i == shown.active),
            dx: *dx as f32,
            dy: *dy as f32,
            scale: *scale as f32,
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
