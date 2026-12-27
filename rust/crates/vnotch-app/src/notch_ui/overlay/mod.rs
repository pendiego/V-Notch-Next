//! The notch overlays on Slint: the startup greeting, the banner queue (system notifications, AI quota alerts, reminders and
//! the coding agents' ask card), the compact volume HUD and the debug panel.
//!
//! The logic is the old shell's, unchanged: [`crate::banner::Banners`] owns the queue, the dismiss timer and every card
//! motion; [`crate::greeting::Greeting`] the timeline; [`crate::widgets::volume_hud::VolumeHud`] the wheel, the mixer
//! worker and the morph; [`crate::debug_hud::DebugHud`] the sampler. What moved is the drawing: each overlay is laid
//! out as a display list ([`items`], [`banner`], [`scenes`]) that `ui/notch/overlay.slint` paints.
//!
//! The overlays act on the outline through [`Runtime`]: the greeting and the volume HUD replace it with
//! [`Runtime::set_overlay`], a banner morphs it with [`Runtime::morph_banner`] and drags it with
//! [`Runtime::set_banner_offset`]. All overlay time is [`crate::easing::now_ms`] ([`Overlays::now`]), the clock the Media page drives the shared volume HUD with.
//!
//! Feeds this module does not own register through [`set_quota_source`] and [`set_reminder_source`]: the AI page holds the
//! usage monitor whose alerts the banner shows, the Notes page the reminder store whose due reminder it shows.

mod banner;
mod items;
mod scenes;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Weak};
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, VecModel};
use vnotch_core::settings::model::NotchSettings;

use super::bridge::{FrameRequest, Wake, rest_wake};
use super::geometry::NotchRect;
use crate::banner::{AppNotice, Banners, Frame, Gate, NoticeOptions, Step};
use crate::debug_hud::DebugHud;
use crate::greeting::{Greeting, NotchSize};
use crate::runtime::{Metrics, Outline, Overlay, Runtime};
use crate::slint_ui::generated::{NotchWindow, OverlayBridge, OverlayItem};
use crate::widgets::banner_card::TextMeasure;
use crate::widgets::volume_hud::{Pill, VolumeHud, Wheel};
use crate::{agents, local_time, notification_feed, reminders};
use vnotch_core::ai_usage::AiQuotaAlert;

/// How often an idle notch looks for a notification, an alert or a due reminder (the former notch's idle clock).
const POLL: Duration = Duration::from_millis(100);
/// The debug panel's repaint and resampling period (`debug_hud::PANEL_PERIOD_MS`).
const PANEL_PERIOD: Duration = Duration::from_millis(200);
/// Content opacity above which the open page, and so the debug panel, is drawn.
const CONTENT_VISIBLE: f32 = 0.01;

type QuotaSource = Box<dyn FnMut() -> Vec<AiQuotaAlert>>;
type ReminderSource = Box<dyn FnMut(i64) -> Option<String>>;

thread_local! {
    static QUOTA: RefCell<Option<QuotaSource>> = const { RefCell::new(None) };
    static REMINDERS: RefCell<Option<ReminderSource>> = const { RefCell::new(None) };
    static VOLUME: Rc<VolumeHud> = Rc::new(VolumeHud::new());
}

/// Registers where the banner takes the AI quota alerts raised since its last look (`AiUsageFeed::take_alerts`). Call on
/// the Slint thread.
pub(crate) fn set_quota_source(source: impl FnMut() -> Vec<AiQuotaAlert> + 'static) {
    QUOTA.with(|q| *q.borrow_mut() = Some(Box::new(source)));
}

/// Registers where the banner takes the reminder due at a Unix second (`Reminders::poll_next`): it fires one only when a
/// card can really show, so the source must mark it shown only when it returns it. Call on the Slint thread.
pub(crate) fn set_reminder_source(source: impl FnMut(i64) -> Option<String> + 'static) {
    REMINDERS.with(|r| *r.borrow_mut() = Some(Box::new(source)));
}

/// The one volume HUD of the notch's thread: the folded pill's wheel steps it, and the Media page's volume row reads and
/// sets the same session through it (`page_sync`, `page_drag`, `page_wheel`, `page_mute`, `page_level`).
pub(crate) fn volume() -> Rc<VolumeHud> {
    VOLUME.with(Rc::clone)
}

/// A key the card on screen takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CardKey {
    /// Dismisses the card.
    Escape,
    /// Activates the sending app and dismisses.
    Activate,
}

/// The display lists last pushed, so an unchanged frame touches no model.
#[derive(Default)]
struct Shown {
    card: Vec<OverlayItem>,
    greeting: Vec<OverlayItem>,
    hud: Vec<OverlayItem>,
    debug: Vec<OverlayItem>,
}

/// The four display-list models the window's [`OverlayBridge`] shows.
struct Models {
    card: Rc<VecModel<OverlayItem>>,
    greeting: Rc<VecModel<OverlayItem>>,
    hud: Rc<VecModel<OverlayItem>>,
    debug: Rc<VecModel<OverlayItem>>,
}

/// What shows on the notch's face by priority: the greeting, then the volume HUD, then a banner card.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    None,
    Greeting,
    Hud,
    Card,
}

/// The overlays' state; lives on the Slint thread inside the shell.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches: greeting setting, reduced motion, expanded, key focus, forced debug"
)]
pub(super) struct Overlays {
    banners: Banners,
    greeting: Option<Greeting>,
    greeting_enabled: bool,
    language: String,
    volume: Rc<VolumeHud>,
    debug: DebugHud,
    measure: TextMeasure,
    notice: NoticeOptions,
    reduce_motion: bool,
    /// The media session's app id, whose audio session the HUD steps.
    source: String,
    /// Added to [`crate::easing::now_ms`]: the snapshot's greeting fixture moves the overlays' clock forward.
    skew_ms: f64,
    /// The notch rests collapsed (as of the last step): banners may appear.
    expanded: bool,
    /// A system notification card was pressed and holds the keyboard.
    keys: bool,
    key_press: Rc<Cell<Option<CardKey>>>,
    layer: Layer,
    /// An agent ask card the offscreen snapshot forces; the running notch takes it from `agents::front_card`.
    forced_agent: Option<crate::banner::AgentCard>,
    /// The offscreen snapshot forces the debug panel on whatever the setting says.
    forced_debug: bool,
    logo: Option<(Weak<crate::app_icon::RgbaIcon>, slint::Image)>,
    models: Option<Models>,
    shown: Shown,
}

/// What [`Overlays::push`] needs of the frame just computed.
pub(super) struct PushIn<'a> {
    /// The outline of the frame.
    pub outline: &'a Outline,
    /// The notch in window DIPs.
    pub rect: &'a NotchRect,
    /// The pointer in window DIPs.
    pub cursor: (f64, f64),
    /// A size, banner or expansion tween is still moving.
    pub animating: bool,
}

/// The shell's input to one overlay step.
pub(super) struct StepIn<'a> {
    /// The collapsed pill and expanded geometry.
    pub metrics: &'a Metrics,
    /// The live settings.
    pub cfg: &'a NotchSettings,
    /// Expanded page width in DIPs, the width system notification cards size from.
    pub expanded_width: f64,
}

fn notice_options(cfg: &NotchSettings) -> NoticeOptions {
    NoticeOptions {
        auto_dismiss: cfg.auto_dismiss_notifications,
        duration_ms: cfg.notification_duration,
        ..NoticeOptions::default()
    }
}

impl Overlays {
    /// Overlays at rest, with no greeting and no feed started: [`Self::start`] begins the live ones.
    pub(super) fn new(cfg: &NotchSettings) -> Self {
        Self {
            banners: Banners::default(),
            greeting: None,
            greeting_enabled: cfg.enable_hello_greeting,
            language: cfg.language.clone(),
            volume: volume(),
            debug: DebugHud::new(cfg.enable_debug_mode),
            measure: TextMeasure::new(),
            notice: notice_options(cfg),
            reduce_motion: false,
            source: String::new(),
            skew_ms: 0.0,
            expanded: false,
            keys: false,
            key_press: Rc::new(Cell::new(None)),
            layer: Layer::None,
            forced_agent: None,
            forced_debug: false,
            logo: None,
            models: None,
            shown: Shown::default(),
        }
    }

    /// Milliseconds on the overlays' clock.
    fn now(&self) -> f64 {
        crate::easing::now_ms() + self.skew_ms
    }

    /// Wires the models and the key callback once, after the window exists.
    pub(super) fn bind(&mut self, ui: &NotchWindow, frames: &FrameRequest) {
        let models = Models {
            card: Rc::new(VecModel::default()),
            greeting: Rc::new(VecModel::default()),
            hud: Rc::new(VecModel::default()),
            debug: Rc::new(VecModel::default()),
        };
        let bridge = ui.global::<OverlayBridge<'_>>();
        bridge.set_card(ModelRc::from(Rc::clone(&models.card)));
        bridge.set_greeting(ModelRc::from(Rc::clone(&models.greeting)));
        bridge.set_hud(ModelRc::from(Rc::clone(&models.hud)));
        bridge.set_debug(ModelRc::from(Rc::clone(&models.debug)));
        self.models = Some(models);
        let press = Rc::clone(&self.key_press);
        let frames = frames.clone();
        bridge.on_key(move |key| {
            press.set(match key.as_str() {
                "escape" => Some(CardKey::Escape),
                "activate" => Some(CardKey::Activate),
                _ => None,
            });
            frames.request();
        });
    }

    /// Starts what only the live notch runs: the notification listener, the agents' server and the startup greeting
    /// (when its setting is on) from the collapsed notch to the page `expanded`.
    pub(super) fn start(&mut self, cfg: &NotchSettings, metrics: &Metrics, expanded: (f64, f64)) {
        notification_feed::start(cfg.show_system_notifications);
        notification_feed::set_favicons(
            cfg.enable_online_artwork_lookup && !cfg.enable_local_only_mode,
        );
        agents::apply_settings(cfg);
        self.start_greeting(metrics, expanded);
    }

    /// Starts the greeting when its setting is on.
    fn start_greeting(&mut self, metrics: &Metrics, expanded: (f64, f64)) {
        if !self.greeting_enabled {
            return;
        }
        let collapsed = NotchSize {
            width_dip: metrics.width,
            height_dip: metrics.height,
            radius_dip: metrics.radius,
        };
        let open = NotchSize {
            width_dip: expanded.0,
            height_dip: expanded.1,
            radius_dip: metrics.expanded_radius,
        };
        self.greeting = Some(Greeting::start(self.now(), &self.language, collapsed, open));
    }

    /// Applies the live settings (`Shell::apply_settings` of the former notch).
    pub(super) fn apply_settings(&mut self, cfg: &NotchSettings) {
        self.debug.set_enabled(cfg.enable_debug_mode);
        agents::apply_settings(cfg);
        notification_feed::set_enabled(cfg.show_system_notifications);
        notification_feed::set_favicons(
            cfg.enable_online_artwork_lookup && !cfg.enable_local_only_mode,
        );
        self.notice = NoticeOptions {
            reduce_motion: self.notice.reduce_motion,
            ..notice_options(cfg)
        };
    }

    /// Reduced motion from the battery saver: banner cards morph and fade faster.
    pub(super) fn set_reduce_motion(&mut self, on: bool) {
        self.reduce_motion = on;
        self.notice.reduce_motion = on;
    }

    /// The media session whose audio the folded pill's wheel steps.
    pub(crate) fn set_media_source(&mut self, source: &str) {
        if self.source != source {
            source.clone_into(&mut self.source);
        }
    }

    /// Whether the greeting or a banner card covers the page, tabs and status row.
    pub(super) fn covers(&self) -> bool {
        matches!(self.layer, Layer::Greeting | Layer::Card)
    }

    /// Whether the greeting, the volume HUD or a banner card fills the folded pill in place of its content.
    pub(super) fn covers_pill(&self) -> bool {
        self.layer != Layer::None
    }

    /// Whether the greeting or a banner card is on screen: pointer clicks and hover expansion are held meanwhile, and
    /// the notch is not idle.
    pub(super) fn blocks(&self) -> bool {
        let now = self.now();
        self.greeting_active(now) || self.banners.is_active()
    }

    /// Whether a system notification card holds the keyboard.
    pub(super) fn wants_keys(&self) -> bool {
        self.keys && self.banners.is_app_interactive()
    }

    fn greeting_active(&self, now: f64) -> bool {
        self.greeting.as_ref().is_some_and(|g| g.is_active(now))
    }

    /// The privacy dot's opacity: hidden while the greeting plays, fading in after it.
    pub(crate) fn privacy_alpha(&self) -> f32 {
        let now = self.now();
        self.greeting.as_ref().map_or(1.0, |g| g.privacy_alpha(now))
    }

    // ---- the volume HUD ----

    /// A wheel notch over the collapsed pill steps the media session's volume and shows the HUD (C#
    /// `NotchWrapper_MouseWheel`). Ignored while the notch is open or hover expansion takes the wheel. `compact_shown` is
    /// whether the pill shows media (a HUD appears only then). Returns whether the HUD needs a frame.
    pub(crate) fn compact_wheel(&mut self, raw: i32, source: &str, compact_shown: bool) -> bool {
        if self.expanded || crate::settings_ui::live::current().enable_hover_expand {
            return false;
        }
        self.set_media_source(source);
        let now = self.now();
        let may_show = compact_shown && !self.banners.is_active() && !self.greeting_active(now);
        self.volume.wheel(Wheel {
            raw,
            now,
            source: &self.source,
            may_show,
        })
    }

    /// A press on the collapsed pill makes the wheel ignore the next moments (C# `SuppressCompactVolumeWheelForClick`).
    pub(crate) fn suppress_compact_wheel(&self) {
        self.volume.suppress_wheel(crate::ticks::now_ticks());
    }

    /// The notch expands: the volume HUD goes at once, and a banner card is dropped without a morph. Returns whether the
    /// outline must drop its banner shape.
    pub(super) fn on_expand(&mut self) -> bool {
        self.volume.dismiss();
        self.keys = false;
        self.banners.cancel_immediate()
    }

    // ---- ticking ----

    /// One step before the outline is read: steps the volume HUD and the banner queue, and sets what the greeting, the
    /// volume HUD and a banner ask of the outline.
    pub(super) fn step(&mut self, rt: &mut Runtime, input: &StepIn<'_>) {
        let now = self.now();
        self.expanded = rt.is_expanded();
        self.debug
            .set_enabled(input.cfg.enable_debug_mode || self.forced_debug);
        self.volume.tick(now);
        let step = self.banner_step(rt, input, now);
        apply_step(rt, step);
        rt.set_banner_offset(self.banners.shell_offset(now));
        rt.set_overlay(
            self.greeting_overlay(now)
                .or_else(|| self.volume_overlay(now, input.metrics, input.cfg)),
        );
    }

    /// Steps the banner queue: the gate, the feeds it takes from, and the outline step a key or the queue asks for.
    fn banner_step(&mut self, rt: &Runtime, input: &StepIn<'_>, now: f64) -> Step {
        let greeting = self.greeting_active(now);
        let gate = Gate {
            can_present: !rt.is_expanded() && !rt.animating() && !greeting,
            closed: rt.banner_closed(),
        };
        let geometry = input.metrics.geometry();
        let mut options = self.notice;
        options.expanded_width = input.expanded_width;
        self.banners.set_options(options);
        let agent = self
            .forced_agent
            .clone()
            .or_else(|| agents::front_card(&geometry));
        let notices = self.take_notices(gate, agent.is_some(), input.cfg);
        let alerts = QUOTA.with(|q| q.borrow_mut().as_mut().map_or_else(Vec::new, |f| f()));
        let step = self.banners.step(Frame {
            now_ms: now,
            now_unix_sec: local_time::now_unix_sec(),
            gate,
            alerts,
            notices,
            agent,
            geometry,
            measure: &self.measure,
        });
        self.key_step(now).unwrap_or(step)
    }

    /// The step a key on the card asks for (C# `AppNotificationBanner_KeyDown`): Escape dismisses; Enter or Space activates
    /// the sending app and dismisses.
    fn key_step(&mut self, now: f64) -> Option<Step> {
        let key = self.key_press.take()?;
        if !self.banners.is_app_interactive() {
            return None;
        }
        let step = match key {
            CardKey::Escape => self.banners.dismiss(now),
            CardKey::Activate => self.banners.activate_and_dismiss(now),
        };
        if let Some(app_id) = self.banners.take_activation() {
            notification_feed::activate(app_id);
        }
        Some(step)
    }

    /// The notices the banner takes this tick: system notifications, then capture results, then at most one due reminder.
    /// A reminder fires only when the queue is empty, no card is showing, the notch rests and no agent card is up;
    /// otherwise it stays due for a later tick. A break or water reminder waits the same way, and for a call to end.
    fn take_notices(
        &mut self,
        gate: Gate,
        agent_card: bool,
        cfg: &NotchSettings,
    ) -> Vec<AppNotice> {
        let mut notices = notification_feed::take();
        if gate.can_present {
            notices.extend(crate::capture::notice::take());
        }
        let free = gate.can_present
            && !agent_card
            && notices.is_empty()
            && !self.banners.is_active()
            && !self.banners.has_pending_notices();
        if free
            && cfg.reminders_enabled
            && let Some(text) = REMINDERS.with(|r| {
                r.borrow_mut()
                    .as_mut()
                    .and_then(|poll| poll(local_time::now_unix_sec()))
            })
        {
            reminders::chime();
            notices.push(reminders::notice(text));
        }
        crate::breaks::tick(cfg);
        if free
            && notices.is_empty()
            && !crate::widgets::meeting_glance::active()
            && let Some(notice) = crate::breaks::take(cfg)
        {
            notices.push(notice);
        }
        notices
    }

    fn greeting_overlay(&self, now: f64) -> Option<Overlay> {
        self.greeting.as_ref()?.shape(now).map(|g| Overlay {
            width: g.width_dip,
            height: g.height_dip,
            radius: g.radius_dip,
            content_alpha: g.content_alpha,
            notch_alpha: g.notch_alpha,
        })
    }

    /// The collapsed pill grown into the volume HUD, which draws its own content (so the outline's is invisible).
    fn volume_overlay(&self, now: f64, metrics: &Metrics, cfg: &NotchSettings) -> Option<Overlay> {
        let (width, height, radius) = self.volume.outline(
            now,
            Pill {
                width: metrics.width,
                height: metrics.height,
                radius: metrics.radius,
                island: metrics.island,
                blur: cfg.enable_blur_effects,
            },
        )?;
        Some(Overlay {
            width,
            height,
            radius,
            content_alpha: 0.0,
            notch_alpha: 1.0,
        })
    }

    /// After the outline is read: the banner's hover, then every layer pushed to the window. Returns when the overlays want
    /// their next tick.
    pub(super) fn push(&mut self, ui: &NotchWindow, input: &PushIn<'_>) -> Wake {
        let PushIn {
            outline: o,
            rect,
            cursor,
            animating,
        } = *input;
        let now = self.now();
        self.choose_layer(now, rect, cursor);
        let bridge = ui.global::<OverlayBridge<'_>>();
        bridge.set_covers(self.covers());
        bridge.set_keys(self.wants_keys());
        self.push_card(&bridge, now);
        self.push_greeting(&bridge, now, o);
        self.push_hud(&bridge, now, o);
        let panel = self.push_debug(&bridge, o);
        let wake = self.wake(now, animating);
        if panel {
            wake.min(Wake::After(PANEL_PERIOD))
        } else {
            wake
        }
    }

    /// The banner's hover from the pointer, and what shows on the notch's face.
    fn choose_layer(&mut self, now: f64, rect: &NotchRect, cursor: (f64, f64)) {
        if self.banners.is_active() {
            let over = cursor.0 >= rect.x
                && cursor.0 <= rect.x + rect.w
                && cursor.1 >= rect.y
                && cursor.1 <= rect.y + rect.h;
            self.banners.set_hovered(over, now);
        }
        let greeting = self.greeting_active(now);
        let hud_up = !greeting && self.volume.visible(now);
        self.layer = if greeting {
            Layer::Greeting
        } else if hud_up {
            Layer::Hud
        } else if self.banners.is_active() {
            Layer::Card
        } else {
            Layer::None
        };
    }

    /// The banner card layer.
    #[allow(clippy::cast_possible_truncation, reason = "DIP geometry fits in f32")]
    fn push_card(&mut self, bridge: &OverlayBridge<'_>, now: f64) {
        let view = (self.layer == Layer::Card)
            .then(|| self.banners.visible(now))
            .flatten();
        let Some(view) = view else {
            bridge.set_hover(0.0);
            self.set_card(Vec::new());
            return;
        };
        let shape = view.card.shape;
        let logo = logo_for(&mut self.logo, &view);
        let list = banner::card(&view, logo.as_ref());
        bridge.set_hover(view.hover_surface);
        bridge.set_hover_radius(shape.radius as f32);
        bridge.set_card_opacity(view.opacity);
        bridge.set_card_scale_x(view.scale.0 as f32);
        bridge.set_card_scale_y(view.scale.1 as f32);
        bridge.set_card_pivot((shape.width / 2.0) as f32);
        bridge.set_card_dx(view.offset.0 as f32);
        bridge.set_card_dy(view.offset.1 as f32);
        self.set_card(list);
    }

    fn set_card(&mut self, list: Vec<OverlayItem>) {
        if self.shown.card != list {
            if let Some(m) = &self.models {
                super::pages::set_rows(&m.card, list.clone());
            }
            self.shown.card = list;
        }
    }

    /// The greeting's handwriting layer.
    #[allow(clippy::cast_possible_truncation, reason = "DIP geometry fits in f32")]
    fn push_greeting(&mut self, bridge: &OverlayBridge<'_>, now: f64, o: &Outline) {
        let list = if self.layer == Layer::Greeting {
            let area = (o.width as f32, o.height as f32);
            self.greeting
                .as_ref()
                .and_then(|g| g.trace(now, area))
                .map_or_else(Vec::new, |t| scenes::greeting(&t, area))
        } else {
            Vec::new()
        };
        bridge.set_greeting_opacity(o.content_alpha);
        if self.shown.greeting != list {
            if let Some(m) = &self.models {
                super::pages::set_rows(&m.greeting, list.clone());
            }
            self.shown.greeting = list;
        }
    }

    /// The volume HUD layer.
    #[allow(clippy::cast_possible_truncation, reason = "DIP geometry fits in f32")]
    fn push_hud(&mut self, bridge: &OverlayBridge<'_>, now: f64, o: &Outline) {
        let scene = (self.layer == Layer::Hud)
            .then(|| self.volume.scene(now, (o.width as f32, o.height as f32)))
            .flatten();
        let list = scene.as_ref().map_or_else(Vec::new, scenes::hud);
        if let Some(scene) = &scene {
            bridge.set_hud_opacity(scene.alpha);
            bridge.set_hud_scale(scene.pulse_scale as f32);
            bridge.set_hud_pivot((o.width * scene.origin_x) as f32);
        }
        if self.shown.hud != list {
            if let Some(m) = &self.models {
                super::pages::set_rows(&m.hud, list.clone());
            }
            self.shown.hud = list;
        }
    }

    /// The debug panel over the open page; returns whether it is up.
    #[allow(clippy::cast_possible_truncation, reason = "DIP geometry fits in f32")]
    fn push_debug(&mut self, bridge: &OverlayBridge<'_>, o: &Outline) -> bool {
        let visible = o.content_alpha > CONTENT_VISIBLE;
        let panel = self.debug.tick(visible);
        let list = match (&panel, visible) {
            (Some(p), true) => scenes::debug(p, (o.width as f32, o.height as f32)),
            _ => Vec::new(),
        };
        bridge.set_debug_opacity(o.content_alpha);
        let up = !list.is_empty();
        if self.shown.debug != list {
            if let Some(m) = &self.models {
                super::pages::set_rows(&m.debug, list.clone());
            }
            self.shown.debug = list;
        }
        up
    }

    /// When the overlays want their next tick: every frame while something moves or a card is up; the panel's period while
    /// the debug panel is up; otherwise the poll while open and [`rest_wake`] while folded. The greeting's still hold
    /// (handwriting done, not yet faded) wakes at its end instead of every frame.
    fn wake(&self, now: f64, animating: bool) -> Wake {
        let hold = self.greeting.as_ref().and_then(|g| g.hold_for(now));
        let busy = animating
            || (self.greeting_active(now) && hold.is_none())
            || self.greeting.as_ref().is_some_and(|g| g.is_restoring(now))
            || self.banners.is_active()
            || self.banners.animating(now)
            || self.volume.busy(now);
        if busy {
            return Wake::Frame;
        }
        let poll = if self.expanded {
            Wake::After(POLL)
        } else {
            rest_wake()
        };
        hold.map_or(poll, |ms| {
            poll.min(Wake::After(Duration::from_secs_f64(ms / 1000.0)))
        })
    }

    // ---- the offscreen snapshot ----

    #[allow(
        clippy::too_many_lines,
        reason = "one arm per fixture, each building its sample card"
    )]
    /// Forces one overlay for the offscreen snapshot tool (`VNOTCH_OVERLAY`).
    pub(super) fn fixture(&mut self, rt: &mut Runtime, metrics: &Metrics, spec: &str) -> bool {
        use vnotch_core::agents::card::{Action, Rect, Tone};
        let now = self.now();
        let geometry = metrics.geometry();
        let step = match spec {
            "quota" => Some(self.banners.present(
                crate::debug_samples::quota_sample_card(geometry, &self.measure),
                now,
            )),
            "app" | "app:long" | "app:logo" | "app:reminder" => Some(self.banners.present(
                crate::banner::app_card(
                    &crate::debug_samples::notification(spec),
                    geometry,
                    &self.measure,
                    NoticeOptions {
                        expanded_width: 480.0,
                        ..self.notice
                    },
                ),
                now,
            )),
            "agent" => {
                let shape = crate::banner::Shape {
                    width: 420.0,
                    height: 112.0,
                    radius: 24.0,
                    content_top: 14.0,
                };
                let button = |action, label: &str, x, tone| crate::banner::AgentButton {
                    action,
                    label: label.to_owned(),
                    rect: Rect {
                        x,
                        y: 74.0,
                        w: 90.0,
                        h: 26.0,
                    },
                    tone,
                    selected: false,
                };
                let card = crate::banner::AgentCard {
                    ask_id: 1,
                    header: "Claude Code - vnotch".to_owned(),
                    body: vec![
                        "Run command".to_owned(),
                        "cargo test -p vnotch-app".to_owned(),
                    ],
                    buttons: vec![
                        button(Action::Allow, "Allow", 14.0, Tone::Accent),
                        button(Action::Deny, "Deny", 110.0, Tone::Danger),
                        button(Action::Terminal, "Terminal", 206.0, Tone::Plain),
                    ],
                    shape,
                };
                self.forced_agent = Some(card.clone());
                Some(self.banners.present(
                    crate::banner::Card {
                        shape,
                        look: crate::theme::look(),
                        content: crate::banner::Content::Agent(card),
                        action: None,
                        dismiss_ms: 0,
                        auto_dismiss: false,
                        morph_ms: 420.0,
                        fade_ms: 240.0,
                        ease: crate::easing::Ease::DampedSpring,
                    },
                    now,
                ))
            }
            "volume" => {
                self.volume.show_sample(now, 0.62);
                None
            }
            "debug" => {
                self.forced_debug = true;
                None
            }
            other => {
                let Some(ms) = other
                    .strip_prefix("greeting:")
                    .and_then(|m| m.parse::<u64>().ok())
                else {
                    return false;
                };
                self.greeting_enabled = true;
                self.start_greeting(metrics, (480.0, 147.0));
                #[allow(
                    clippy::cast_precision_loss,
                    reason = "a fixture offset in ms is far below 2^52"
                )]
                {
                    self.skew_ms += ms as f64;
                }
                None
            }
        };
        if let Some(step) = step {
            apply_step(rt, step);
        }
        true
    }

    // ---- pointer ----

    /// A left press at window point `point` (DIPs): takes it when a card is up and not leaving. The greeting holds it.
    pub(super) fn press(&mut self, point: (f64, f64)) -> bool {
        let now = self.now();
        if self.greeting_active(now) || !self.banners.is_interactive() {
            return false;
        }
        let took = self.banners.pointer_down(point, now);
        if took && self.banners.is_app_interactive() {
            self.keys = true;
        }
        took
    }

    /// The pointer moved with a card pressed: drags the notch with rubber-band resistance. Returns whether it moved.
    pub(super) fn drag(&mut self, rt: &mut Runtime, point: (f64, f64)) -> bool {
        let now = self.now();
        let moved = self.banners.pointer_move(point, now);
        rt.set_banner_offset(self.banners.shell_offset(now));
        moved
    }

    /// The card's press ended at window point `point`; `local` is the same point from the notch's top-left. A swipe far
    /// or fast enough dismisses, a press that never dragged is a click (a system notification activates its app, a
    /// capture result opens), an agent card's button answers its request.
    pub(super) fn release(&mut self, rt: &mut Runtime, point: (f64, f64), local: (f64, f64)) {
        let now = self.now();
        let hit = self.banners.agent_click(point, local);
        let step = self.banners.pointer_up(point, now);
        let step = if let Some((id, action)) = hit {
            if agents::press(id, action) {
                self.banners.close_agent(now)
            } else {
                step
            }
        } else {
            if let Some(app_id) = self.banners.take_activation() {
                notification_feed::activate(app_id);
            }
            if let Some(action) = self.banners.take_open() {
                crate::capture::actions::run(action);
            }
            step
        };
        apply_step(rt, step);
        rt.set_banner_offset(self.banners.shell_offset(now));
    }

    /// The press was lost: the card snaps back and its timer resumes.
    pub(super) fn cancel(&mut self, rt: &mut Runtime) {
        let now = self.now();
        self.banners.pointer_cancel(now);
        rt.set_banner_offset(self.banners.shell_offset(now));
    }

    /// Right click: dismisses the card with a fade. Returns whether one was up.
    pub(super) fn dismiss(&mut self, rt: &mut Runtime) -> bool {
        if !self.banners.is_active() {
            return false;
        }
        let step = self.banners.dismiss(self.now());
        apply_step(rt, step);
        true
    }
}

/// The Slint image of the card's app logo, cached in `cache` while the same logo shows.
fn logo_for(
    cache: &mut Option<(Weak<crate::app_icon::RgbaIcon>, slint::Image)>,
    view: &crate::banner::View<'_>,
) -> Option<slint::Image> {
    let crate::banner::Content::App(app) = &view.card.content else {
        return None;
    };
    let logo = app.logo.as_ref()?;
    if let Some((cached, image)) = cache
        && cached.as_ptr() == Arc::as_ptr(logo)
    {
        return Some(image.clone());
    }
    let image = items::logo_image(logo);
    *cache = Some((Arc::downgrade(logo), image.clone()));
    Some(image)
}

/// Applies what a banner step asks of the outline.
fn apply_step(rt: &mut Runtime, step: Step) {
    if let Step::Morph(morph) = step {
        rt.morph_banner(morph);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_notch_polls_its_feeds_and_a_moving_one_runs_every_frame() {
        assert_eq!(Wake::After(POLL).min(Wake::Frame), Wake::Frame);
        assert_eq!(
            Wake::After(POLL).min(Wake::After(PANEL_PERIOD)),
            Wake::After(POLL)
        );
    }
}
