//! Transient notch banners: system notifications and the AI quota alerts turn the collapsed notch into a card for a
//! few seconds.
//!
//! Based on `MainWindow.AppNotification*.cs` and `MainWindow.AiUsage.cs`:
//! - quota alerts wait until the notch is free and no card is up or leaving, then all show in one card;
//! - the dismiss timer pauses while the pointer is over the card or pressing it; the card can be clicked (a click on a
//!   system notification also activates its app), right-clicked, or swiped sideways away.
//!
//! The overlay draws [`View`] and morphs the outline in response to [`Step`].

use std::collections::VecDeque;
use std::sync::Arc;

use vnotch_core::agents::card::{Action, Rect, Tone};
use vnotch_core::ai_usage::AiQuotaAlert;
use vnotch_core::notify::{BannerInput, BannerMetrics, banner_metrics, initials};
use vnotch_core::platform::{
    DragReleaseInput, DragStepInput, NotificationDragState, eval_notification_drag_release,
    step_notification_drag,
};

use crate::app_icon::RgbaIcon;
use crate::banner_layout::{self as layout, Measure, NoticeBox, QuotaBox};
use crate::easing::{self, Anim, Ease, Motion};
use crate::{ai_feed, i18n, theme};

/// `NotificationFeedbackMs`.
const FEEDBACK_MS: f64 = 90.0;
/// `NotificationTransitionMs`.
const TRANSITION_MS: f64 = 240.0;
/// Morph duration of a quota card.
const QUOTA_OPEN_MS: f64 = 420.0;
/// Slide of a leaving card.
const EXIT_MS: f64 = 180.0;
/// Fade of a leaving quota card.
const QUOTA_EXIT_MS: f64 = 160.0;
/// Hover feedback settling back.
const FEEDBACK_OUT_MS: f64 = 180.0;
/// Scale-in of a quota card.
const QUOTA_SCALE_MS: f64 = 360.0;
/// Quota alerts always auto-dismiss after 5 s.
const QUOTA_DISMISS_MS: i32 = 5_000;
/// Longest dismiss timer (`Math.Clamp(durationMs, 1, 15000)`).
const MAX_DISMISS_MS: f64 = 15_000.0;
/// Narrowest quota card (`Math.Max(380, collapsedWidth)`).
const QUOTA_MIN_WIDTH: f64 = 380.0;
/// Corner radius of a quota card in Dynamic Island mode.
const QUOTA_ISLAND_RADIUS: f64 = 22.0;
/// Extra travel of a swiped-away card past its drag offset.
const SWIPE_TRAVEL: f64 = 80.0;
const NOTICE_MAX_WAIT_MS: f64 = 30_000.0;
const NOTICE_QUEUE_CAP: usize = 5;

/// Notch shape a card needs, in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// Card width.
    pub width: f64,
    /// Card height.
    pub height: f64,
    /// Bottom corner radius.
    pub radius: f64,
    /// Top margin of the card content below the notch's top edge.
    pub content_top: f64,
}

/// Collapsed-notch geometry and the display mode the card sizes from.
#[derive(Debug, Clone, Copy)]
pub struct Geometry {
    /// Collapsed width.
    pub collapsed_width: f64,
    /// Collapsed height.
    pub collapsed_height: f64,
    /// Collapsed bottom corner radius.
    pub radius_collapsed: f64,
    /// Expanded bottom corner radius.
    pub expanded_radius: f64,
    /// Whether Dynamic Island mode is on.
    pub dynamic_island: bool,
}

/// One alert of a quota card.
#[derive(Debug, Clone, PartialEq)]
pub struct QuotaRow {
    /// Provider name (`Codex`, `Claude`).
    pub provider: String,
    /// Whether this row starts its provider's group (logo and name above it).
    pub header: bool,
    /// Window label, with the bucket when it differs from the provider.
    pub label: String,
    /// Remaining allowance, percent.
    pub remaining: f64,
    /// Whether the alert crossed the 20% threshold (red) rather than a higher one (amber).
    pub critical: bool,
}

/// A quota card: every pending alert grouped by provider.
#[derive(Debug, Clone, PartialEq)]
pub struct QuotaCard {
    /// Rows in display order.
    pub rows: Vec<QuotaRow>,
    /// "Remaining allowance" caption of every row.
    pub context: String,
    /// Measured layout.
    pub layout: QuotaBox,
}

/// What a click on a banner card does besides dismissing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardAction {
    /// Opens a web link through the safe launcher.
    OpenLink(String),
    /// Opens a folder in Explorer.
    OpenFolder(String),
}

/// A system notification as the shell receives it: the filtered text and the sending app.
#[derive(Clone)]
pub struct AppNotice {
    /// Application user model ID or executable path, for activation on click.
    pub app_id: String,
    /// Display name of the sending app; may be empty.
    pub app_name: String,
    /// Title text.
    pub title: String,
    /// Body text; empty when there is none.
    pub body: String,
    /// Logo of the sending app, when the shell provided one.
    pub logo: Option<Arc<RgbaIcon>>,
    /// What a click does besides dismissing; `None` for a plain notification.
    pub action: Option<CardAction>,
}

/// The text and avatar of a system notification card.
#[derive(Clone)]
pub struct AppCard {
    /// Application user model ID or executable path, for activation on click.
    pub app_id: String,
    /// Sending app, omitted when absent or already shown as the title.
    pub source: String,
    /// Title line as drawn.
    pub title: String,
    /// Body text as drawn.
    pub body: String,
    /// Avatar text (C# `ExtractInitials`).
    pub initials: String,
    /// The sending app's logo, when available.
    pub logo: Option<Arc<RgbaIcon>>,
    /// Measured layout.
    pub layout: NoticeBox,
}

/// One button of the agent ask card, with its place in card coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentButton {
    /// What pressing it does.
    pub action: Action,
    /// Text on the button, already localised.
    pub label: String,
    /// Where it sits in the card, in DIPs from the card's top-left corner.
    pub rect: Rect,
    /// Colour family.
    pub tone: Tone,
    /// Whether it is chosen (multi-select options).
    pub selected: bool,
}

/// The agent ask card: a permission or question that waits for an answer. It never times out on screen; the request
/// leaves when it is answered, or when the server gives up on it.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentCard {
    /// The request this card answers.
    pub ask_id: u64,
    /// Header line: agent and project.
    pub header: String,
    /// Body lines: the tool call or the question.
    pub body: Vec<String>,
    /// Buttons of the current step.
    pub buttons: Vec<AgentButton>,
    /// Card shape in the notch.
    pub shape: Shape,
}

/// What a card shows.
#[derive(Clone)]
pub enum Content {
    /// The AI quota alerts.
    Quota(QuotaCard),
    /// One system notification.
    App(AppCard),
    /// A coding agent's permission request or question.
    Agent(AgentCard),
}

/// Settings system notification cards follow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoticeOptions {
    /// `AutoDismissNotifications`: the card leaves on its own after the duration.
    pub auto_dismiss: bool,
    /// `NotificationDuration` in milliseconds.
    pub duration_ms: i32,
    /// Expanded notch width in DIPs the card sizes from.
    pub expanded_width: f64,
    /// Reduced motion: shorter morph and fade.
    pub reduce_motion: bool,
}

impl Default for NoticeOptions {
    fn default() -> Self {
        Self {
            auto_dismiss: true,
            duration_ms: 5_000,
            expanded_width: 0.0,
            reduce_motion: false,
        }
    }
}

/// A card and the notch shape it needs.
#[derive(Clone)]
pub struct Card {
    /// What the card shows.
    pub content: Content,
    /// Notch shape.
    pub shape: Shape,
    pub look: theme::Look,
    /// Dismiss time when the card auto-dismisses.
    pub dismiss_ms: i32,
    /// The card leaves on its own after `dismiss_ms`.
    pub auto_dismiss: bool,
    /// Duration of the outline morph in milliseconds.
    pub morph_ms: f64,
    /// Duration of the content fade-in in milliseconds.
    pub fade_ms: f64,
    /// Easing of the outline morph.
    pub ease: Ease,
    /// What a click does besides dismissing the card.
    pub action: Option<CardAction>,
}

impl Card {
    /// Whether the card shows the quota alerts.
    const fn is_quota(&self) -> bool {
        matches!(self.content, Content::Quota(_))
    }

    /// The sending app of a system notification card.
    fn app_id(&self) -> Option<&str> {
        match &self.content {
            Content::App(app) if !app.app_id.is_empty() => Some(app.app_id.as_str()),
            Content::App(_) | Content::Quota(_) | Content::Agent(_) => None,
        }
    }

    /// Whether the card is an agent ask card.
    const fn is_agent(&self) -> bool {
        matches!(self.content, Content::Agent(_))
    }

    fn yields_to_notice(&self) -> bool {
        !self.is_agent() && (self.is_quota() || !self.auto_dismiss)
    }

    /// The request an agent ask card answers.
    fn ask_id(&self) -> Option<u64> {
        match &self.content {
            Content::Agent(card) => Some(card.ask_id),
            Content::App(_) | Content::Quota(_) => None,
        }
    }
}

/// A morph of the notch outline a banner step asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Morph {
    /// Target card shape, or `None` to return to the notch's own outline.
    pub shape: Option<Shape>,
    /// Duration; `0` jumps.
    pub duration_ms: f64,
    /// Easing.
    pub ease: Ease,
}

/// What the notch must do after a banner step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Nothing changed in the outline.
    Idle,
    /// Morph the outline.
    Morph(Morph),
}

/// The banner's share of the notch outline: how far the outline has morphed into the card, the card's
/// size, and the drag offset of the whole notch.
#[derive(Debug, Clone, Copy)]
pub struct BannerOutline {
    progress: Motion,
    width: Motion,
    height: Motion,
    radius: Motion,
    offset: (f64, f64),
}

impl Default for BannerOutline {
    fn default() -> Self {
        Self::new()
    }
}

impl BannerOutline {
    /// No banner.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            progress: Motion::at(0.0),
            width: Motion::at(0.0),
            height: Motion::at(0.0),
            radius: Motion::at(0.0),
            offset: (0.0, 0.0),
        }
    }

    /// Starts the morph a banner step asks for (`AnimateAppNotificationShell`).
    pub fn apply(&mut self, now_ms: f64, morph: Morph) {
        let (duration, ease) = (morph.duration_ms, morph.ease);
        let Some(shape) = morph.shape else {
            self.progress.retarget(now_ms, 0.0, (duration, ease));
            return;
        };
        if self.progress.value(now_ms) <= f64::EPSILON {
            self.width.set(shape.width);
            self.height.set(shape.height);
            self.radius.set(shape.radius);
        } else {
            self.width.retarget(now_ms, shape.width, (duration, ease));
            self.height.retarget(now_ms, shape.height, (duration, ease));
            self.radius.retarget(now_ms, shape.radius, (duration, ease));
        }
        self.progress.retarget(now_ms, 1.0, (duration, ease));
    }

    /// Drops the banner shape at once (`FreezeAppNotificationShell` on an immediate cancel).
    pub const fn cancel(&mut self) {
        self.progress.set(0.0);
        self.offset = (0.0, 0.0);
    }

    /// Sets the drag offset of the notch, in DIPs.
    pub const fn set_offset(&mut self, offset: (f64, f64)) {
        self.offset = offset;
    }

    /// The drag offset of the notch, in DIPs.
    #[must_use]
    pub const fn offset(&self) -> (f64, f64) {
        self.offset
    }

    /// Whether the outline is at rest.
    #[must_use]
    pub fn done(&self, now_ms: f64) -> bool {
        [self.progress, self.width, self.height, self.radius]
            .iter()
            .all(|m| m.done(now_ms))
    }

    /// Whether no banner shape remains: the outline is the notch's own again.
    #[must_use]
    pub fn closed(&self, now_ms: f64) -> bool {
        self.progress.target() < 0.5 && self.progress.done(now_ms)
    }

    /// Blends `base` `(width, height, radius)` toward the card; also returns whether the card is drawn.
    #[must_use]
    pub fn blend(&self, now_ms: f64, base: (f64, f64, f64)) -> ((f64, f64, f64), bool) {
        let p = self.progress.value(now_ms);
        let mix = |from: f64, to: f64| from + (to - from) * p;
        let shape = (
            mix(base.0, self.width.value(now_ms)),
            mix(base.1, self.height.value(now_ms)),
            mix(base.2, self.radius.value(now_ms)),
        );
        (shape, !self.closed(now_ms))
    }
}

/// Animated visuals of the card on screen (`AppNotification*Translate`, `*Scale`, opacities).
#[derive(Debug, Clone, Copy)]
struct Visuals {
    opacity: Motion,
    translate_x: Motion,
    translate_y: Motion,
    press_y: Motion,
    hover_surface: Motion,
    scale_x: Motion,
    scale_y: Motion,
    shell_x: Motion,
    shell_y: Motion,
}

impl Visuals {
    const fn rest() -> Self {
        Self {
            opacity: Motion::at(1.0),
            translate_x: Motion::at(0.0),
            translate_y: Motion::at(0.0),
            press_y: Motion::at(0.0),
            hover_surface: Motion::at(0.0),
            scale_x: Motion::at(1.0),
            scale_y: Motion::at(1.0),
            shell_x: Motion::at(0.0),
            shell_y: Motion::at(0.0),
        }
    }

    fn busy(&self, now_ms: f64) -> bool {
        [
            self.opacity,
            self.translate_x,
            self.translate_y,
            self.press_y,
            self.hover_surface,
            self.scale_x,
            self.scale_y,
            self.shell_x,
            self.shell_y,
        ]
        .iter()
        .any(|m| !m.done(now_ms))
    }
}

/// The dismiss timer: a deadline while running, the time left while paused.
#[derive(Debug, Clone, Copy, PartialEq)]
struct DismissTimer {
    remaining_ms: f64,
    deadline_ms: Option<f64>,
}

impl DismissTimer {
    fn expired(&self, now_ms: f64) -> bool {
        self.deadline_ms.is_some_and(|deadline| now_ms >= deadline)
    }
}

/// A press on the card that may become a swipe.
#[derive(Debug, Clone, Copy)]
struct Pointer {
    origin: (f64, f64),
    drag: NotificationDragState,
}

/// The card on screen.
struct Current {
    card: Card,
    timer: DismissTimer,
    hovered: bool,
    pointer: Option<Pointer>,
    exiting: bool,
    shown_ms: f64,
    exit_ms: f64,
    fx: Visuals,
}

/// What the card on screen shows this frame.
pub struct View<'a> {
    /// The card.
    pub card: &'a Card,
    /// Card opacity.
    pub opacity: f32,
    /// Card offset `(x, y)` from its resting place, press nudge included, in DIPs.
    pub offset: (f64, f64),
    /// Card scale `(x, y)` about its top centre.
    pub scale: (f64, f64),
    /// Opacity of the white hover surface over the notch.
    pub hover_surface: f32,
    /// Milliseconds since the card appeared (quota row entrance).
    pub since_shown_ms: f64,
    /// Milliseconds since the card began to leave, when it is leaving (quota row exit).
    pub since_exit_ms: Option<f64>,
    /// Share of the auto-dismiss time left, `0..=1`; `None` when the card does not auto-dismiss.
    pub progress: Option<f64>,
}

/// Whether the notch is in a state where banners may appear, and whether a leaving card's outline has closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    /// The notch is collapsed, idle and not greeting (or showing a countdown completion).
    pub can_present: bool,
    /// The outline has finished morphing back after a dismiss.
    pub closed: bool,
}

/// Inputs of one banner step, gathered by the notch each tick.
pub struct Frame<'a> {
    /// Monotonic milliseconds.
    pub now_ms: f64,
    /// Wall clock in Unix seconds, for quota windows that reset while waiting.
    pub now_unix_sec: i64,
    /// Presentation gate.
    pub gate: Gate,
    /// Quota alerts raised since the last step.
    pub alerts: Vec<AiQuotaAlert>,
    /// System notifications received since the last step, oldest first.
    pub notices: Vec<AppNotice>,
    /// The agent ask card to show now: the front request of the coding agents, when one waits.
    pub agent: Option<AgentCard>,
    /// Collapsed geometry for sizing the cards.
    pub geometry: Geometry,
    /// Text measurement for the card layout.
    pub measure: &'a dyn Measure,
}

struct PendingNotice {
    notice: AppNotice,
    arrived_ms: f64,
}

#[derive(Default)]
pub struct Banners {
    current: Option<Current>,
    pending_alerts: Vec<AiQuotaAlert>,
    pending_notices: VecDeque<PendingNotice>,
    options: NoticeOptions,
    activation: Option<String>,
    open: Option<CardAction>,
}

impl Banners {
    /// Whether a card is on screen, including while it leaves.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.current.is_some()
    }

    #[must_use]
    pub fn has_pending_notices(&self) -> bool {
        !self.pending_notices.is_empty()
    }

    /// Whether a card is on screen and not leaving, so it takes pointer input.
    #[must_use]
    pub fn is_interactive(&self) -> bool {
        self.current.as_ref().is_some_and(|c| !c.exiting)
    }

    /// Whether anything about the card is still moving or timing, so the notch keeps drawing frames.
    #[must_use]
    pub fn animating(&self, now_ms: f64) -> bool {
        self.current
            .as_ref()
            .is_some_and(|c| c.fx.busy(now_ms) || c.timer.deadline_ms.is_some())
    }

    /// Offset of the whole notch while the card is dragged (`AppNotificationShellTranslate`), in DIPs.
    #[must_use]
    pub fn shell_offset(&self, now_ms: f64) -> (f64, f64) {
        self.current.as_ref().map_or((0.0, 0.0), |c| {
            (c.fx.shell_x.value(now_ms), c.fx.shell_y.value(now_ms))
        })
    }

    /// The card on screen and its visuals at `now_ms`, for drawing.
    #[must_use]
    pub fn visible(&self, now_ms: f64) -> Option<View<'_>> {
        let c = self.current.as_ref()?;
        let fx = &c.fx;
        Some(View {
            card: &c.card,
            opacity: fx.opacity.value(now_ms).clamp(0.0, 1.0) as f32,
            offset: (
                fx.translate_x.value(now_ms),
                fx.translate_y.value(now_ms) + fx.press_y.value(now_ms),
            ),
            scale: (fx.scale_x.value(now_ms), fx.scale_y.value(now_ms)),
            hover_surface: fx.hover_surface.value(now_ms).clamp(0.0, 1.0) as f32,
            since_shown_ms: now_ms - c.shown_ms,
            since_exit_ms: c.exiting.then_some(now_ms - c.exit_ms),
            progress: c.card.auto_dismiss.then(|| c.progress(now_ms)),
        })
    }

    /// Sets the options system notification cards follow (the Show system notifications and duration settings).
    pub fn set_options(&mut self, options: NoticeOptions) {
        self.options = options;
    }

    /// The app to activate for the click that just dismissed a system notification card, once.
    pub fn take_activation(&mut self) -> Option<String> {
        self.activation.take()
    }

    /// The action of the card a click just dismissed, once.
    pub fn take_open(&mut self) -> Option<CardAction> {
        self.open.take()
    }

    /// Whether a system notification card is on screen and not leaving, so it takes keys (C# `Focusable`).
    #[must_use]
    pub fn is_app_interactive(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|c| !c.exiting && c.card.app_id().is_some())
    }

    /// Enter or Space on a system notification card: activates its app and dismisses the card (C#
    /// `ActivateAppNotification`).
    pub fn activate_and_dismiss(&mut self, now_ms: f64) -> Step {
        self.activation = self
            .current
            .as_ref()
            .and_then(|c| c.card.app_id())
            .map(str::to_owned);
        self.begin_dismiss(now_ms, 0, false)
    }

    /// Advances the banner state by one tick.
    pub fn step(&mut self, frame: Frame<'_>) -> Step {
        let now = frame.now_ms;
        if self
            .current
            .as_ref()
            .is_some_and(|c| c.exiting && frame.gate.closed)
        {
            self.current = None;
        }
        self.queue_notices(frame.notices, now);
        self.pending_notices
            .retain(|pending| now - pending.arrived_ms < NOTICE_MAX_WAIT_MS);
        if let Some(step) = self.step_agent(frame.agent, now) {
            self.pending_alerts.extend(frame.alerts);
            return step;
        }
        let mut step = Step::Idle;
        if self
            .current
            .as_ref()
            .is_some_and(|c| !c.exiting && c.timer.expired(now))
        {
            step = self.begin_dismiss(now, 0, false);
        }
        self.pending_alerts.extend(frame.alerts);
        if frame.gate.can_present
            && self.notice_may_take_over()
            && let Some(pending) = self.pending_notices.pop_front()
        {
            let card = app_card(&pending.notice, frame.geometry, frame.measure, self.options);
            return self.present(card, now);
        }
        if frame.gate.can_present && self.current.is_none() {
            step =
                self.step_pending_alerts(now, frame.now_unix_sec, (frame.geometry, frame.measure));
        }
        step
    }

    fn queue_notices(&mut self, notices: Vec<AppNotice>, now_ms: f64) {
        for notice in notices {
            while self.pending_notices.len() >= NOTICE_QUEUE_CAP {
                self.pending_notices.pop_front();
            }
            self.pending_notices.push_back(PendingNotice {
                notice,
                arrived_ms: now_ms,
            });
        }
    }

    fn notice_may_take_over(&self) -> bool {
        self.current
            .as_ref()
            .is_none_or(|current| current.card.yields_to_notice())
    }

    /// The agent card's part of a step: presents the card for the front request, updates it in place when its
    /// content changed, and leaves when the request is gone. `None` when the agent card has nothing to do.
    fn step_agent(&mut self, agent: Option<AgentCard>, now: f64) -> Option<Step> {
        let Some(card) = agent else {
            if self.agent_card_showing() {
                return Some(self.begin_dismiss(now, 0, false));
            }
            return None;
        };
        if let Some(c) = self
            .current
            .as_mut()
            .filter(|c| !c.exiting && c.card.ask_id() == Some(card.ask_id))
        {
            if matches!(&c.card.content, Content::Agent(old) if *old == card) {
                return Some(Step::Idle);
            }
            let reshaped = c.card.shape != card.shape;
            c.card.shape = card.shape;
            c.card.look = theme::look();
            c.card.content = Content::Agent(card);
            if !reshaped {
                return Some(Step::Idle);
            }
            return Some(Step::Morph(Morph {
                shape: Some(c.card.shape),
                duration_ms: TRANSITION_MS,
                ease: easing::APPLE_IN_OUT,
            }));
        }
        Some(self.present(Self::agent_card(card), now))
    }

    /// The banner card for an agent ask card. It stays until the request is answered; it never auto-dismisses.
    fn agent_card(card: AgentCard) -> Card {
        Card {
            shape: card.shape,
            look: theme::look(),
            content: Content::Agent(card),
            action: None,
            dismiss_ms: 0,
            auto_dismiss: false,
            morph_ms: QUOTA_OPEN_MS,
            fade_ms: TRANSITION_MS,
            ease: Ease::DampedSpring,
        }
    }

    /// Whether an agent ask card is on screen and not leaving.
    fn agent_card_showing(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|c| !c.exiting && c.card.is_agent())
    }

    /// The button of the agent ask card under `point` and the request it answers.
    #[must_use]
    pub fn agent_hit(&self, point: (f64, f64)) -> Option<(u64, Action)> {
        let c = self.current.as_ref().filter(|c| !c.exiting)?;
        let Content::Agent(card) = &c.card.content else {
            return None;
        };
        card.buttons
            .iter()
            .find(|b| b.rect.contains(point))
            .map(|b| (card.ask_id, b.action))
    }

    /// The button an agent card press answers: only when the press and release hit the same button and the
    /// pointer never dragged. `point` is the release in window DIPs, `local` the same point from the card's corner.
    #[must_use]
    pub fn agent_click(&self, point: (f64, f64), local: (f64, f64)) -> Option<(u64, Action)> {
        let c = self.current.as_ref().filter(|c| !c.exiting)?;
        let pointer = c.pointer?;
        if pointer.drag.is_dragging {
            return None;
        }
        let press_local = (
            local.0 - (point.0 - pointer.origin.0),
            local.1 - (point.1 - pointer.origin.1),
        );
        let released = self.agent_hit(local)?;
        (self.agent_hit(press_local) == Some(released)).then_some(released)
    }

    /// Leaves the agent ask card once its request is answered. Returns the outline step.
    pub fn close_agent(&mut self, now_ms: f64) -> Step {
        if self.agent_card_showing() {
            return self.begin_dismiss(now_ms, 0, false);
        }
        Step::Idle
    }

    fn step_pending_alerts(
        &mut self,
        now: f64,
        reset_after: i64,
        layout_ctx: (Geometry, &dyn Measure),
    ) -> Step {
        let (geometry, measure) = layout_ctx;
        self.pending_alerts.retain(|a| {
            a.window
                .resets_at_unix_sec
                .is_none_or(|reset| reset > reset_after)
        });
        dedupe_alerts(&mut self.pending_alerts);
        if self.pending_alerts.is_empty() {
            return Step::Idle;
        }
        let alerts = std::mem::take(&mut self.pending_alerts);
        let card = quota_card(&alerts, geometry, measure);
        self.present(card, now)
    }

    /// Puts `card` on screen (`PresentAppNotificationBanner`), replacing the card shown.
    pub fn present(&mut self, card: Card, now_ms: f64) -> Step {
        let replacing = self.is_interactive();
        let morph = Morph {
            shape: Some(card.shape),
            duration_ms: card.morph_ms,
            ease: card.ease,
        };
        let total = f64::from(card.dismiss_ms).clamp(1.0, MAX_DISMISS_MS);
        let mut current = Current {
            card,
            timer: DismissTimer {
                remaining_ms: total,
                deadline_ms: None,
            },
            hovered: false,
            pointer: None,
            exiting: false,
            shown_ms: now_ms,
            exit_ms: now_ms,
            fx: Visuals::rest(),
        };
        current.enter(now_ms, replacing);
        current.schedule(now_ms);
        self.current = Some(current);
        Step::Morph(morph)
    }

    /// The pointer entered or left the card (`AnimateAppNotificationHover`).
    pub fn set_hovered(&mut self, hovered: bool, now_ms: f64) {
        let Some(c) = self.current.as_mut().filter(|c| !c.exiting) else {
            return;
        };
        if c.hovered == hovered {
            return;
        }
        c.hovered = hovered;
        if hovered {
            c.pause(now_ms);
        } else if c.pointer.is_none() {
            c.schedule(now_ms);
        }
        c.feedback(now_ms);
    }

    /// A left press on the card at `point` (window DIPs). Returns whether the card took it.
    pub fn pointer_down(&mut self, point: (f64, f64), now_ms: f64) -> bool {
        let Some(c) = self
            .current
            .as_mut()
            .filter(|c| !c.exiting && c.pointer.is_none())
        else {
            return false;
        };
        c.pointer = Some(Pointer {
            origin: point,
            drag: NotificationDragState {
                last_x: point.0,
                last_y: point.1,
                last_timestamp: now_ms as i64,
                velocity: 0.0,
                is_dragging: false,
            },
        });
        c.pause(now_ms);
        c.feedback(now_ms);
        true
    }

    /// Pointer movement while pressed: drags the notch with rubber-band resistance. Returns whether it moved.
    pub fn pointer_move(&mut self, point: (f64, f64), now_ms: f64) -> bool {
        let Some(c) = self.current.as_mut() else {
            return false;
        };
        let Some(pointer) = c.pointer.as_mut() else {
            return false;
        };
        let out = step_notification_drag(
            &mut pointer.drag,
            DragStepInput {
                point_x: point.0,
                point_y: point.1,
                origin_x: pointer.origin.0,
                origin_y: pointer.origin.1,
                timestamp: now_ms as i64,
            },
        );
        if !out.moved {
            return false;
        }
        if out.started_dragging {
            let held = c.fx.translate_y.value(now_ms);
            c.fx.translate_y.set(held);
            c.feedback(now_ms);
        }
        c.fx.shell_x.set(out.translate_x);
        c.fx.shell_y.set(out.translate_y);
        c.fx.opacity.set(out.opacity);
        true
    }

    /// Release of a press on the card: a swipe far or fast enough dismisses it sideways, a press that never
    /// dragged is a click (dismisses, and a system notification activates its app), anything else snaps back.
    pub fn pointer_up(&mut self, point: (f64, f64), now_ms: f64) -> Step {
        let Some(c) = self.current.as_mut() else {
            return Step::Idle;
        };
        let Some(pointer) = c.pointer.take() else {
            return Step::Idle;
        };
        if c.card.is_agent() {
            c.snap_back(now_ms);
            return Step::Idle;
        }
        let release = eval_notification_drag_release(DragReleaseInput {
            point_x: point.0,
            origin_x: pointer.origin.0,
            last_timestamp: pointer.drag.last_timestamp,
            timestamp: now_ms as i64,
            velocity: pointer.drag.velocity,
            is_dragging: pointer.drag.is_dragging,
        });
        if release.dismiss {
            return self.begin_dismiss(now_ms, release.dismiss_direction, false);
        }
        c.snap_back(now_ms);
        if !release.is_click {
            return Step::Idle;
        }
        self.activation = self
            .current
            .as_ref()
            .and_then(|c| c.card.app_id())
            .map(str::to_owned);
        self.open = self.current.as_ref().and_then(|c| c.card.action.clone());
        self.begin_dismiss(now_ms, 0, false)
    }

    /// The press was lost (capture taken away): the card snaps back and its timer resumes.
    pub fn pointer_cancel(&mut self, now_ms: f64) {
        if let Some(c) = self.current.as_mut().filter(|c| !c.exiting)
            && c.pointer.take().is_some()
        {
            c.snap_back(now_ms);
        }
    }

    /// Dismisses the card with a fade (right click, timeout). [`Step::Idle`] when none is on screen.
    pub fn dismiss(&mut self, now_ms: f64) -> Step {
        if self.agent_card_showing() {
            return Step::Idle;
        }
        self.begin_dismiss(now_ms, 0, false)
    }

    /// Removes the card at once (`CancelAppNotificationBannerImmediate`), e.g. when the notch expands. Returns
    /// whether a card was removed; the outline must then drop the banner shape without a morph.
    pub fn cancel_immediate(&mut self) -> bool {
        self.current.take().is_some()
    }

    /// `BeginAppNotificationDismiss`: fades the card (sideways for a swipe) and collapses the outline.
    fn begin_dismiss(&mut self, now_ms: f64, direction: i32, immediate: bool) -> Step {
        let Some(c) = self.current.as_mut().filter(|c| !c.exiting) else {
            return Step::Idle;
        };
        c.pointer = None;
        c.exiting = true;
        c.hovered = false;
        c.exit_ms = now_ms;
        c.timer.deadline_ms = None;
        c.leave(now_ms, direction, immediate);
        Step::Morph(Morph {
            shape: None,
            duration_ms: if immediate { 0.0 } else { EXIT_MS },
            ease: easing::APPLE_OUT,
        })
    }
}

impl Current {
    /// `PresentAppNotification`: fade and slide in (half-faded when replacing); quota cards scale in too.
    fn enter(&mut self, now: f64, replacing: bool) {
        let quota = self.card.is_quota();
        let fade_ms = self.card.fade_ms;
        let fx = &mut self.fx;
        fx.opacity.set(if replacing { 0.5 } else { 0.0 });
        fx.translate_y.set(if replacing { 0.0 } else { 6.0 });
        if quota {
            let spring = Ease::DampedSpring;
            fx.scale_x
                .play(now, Anim::new(0.98, 1.0, QUOTA_SCALE_MS, spring));
            fx.scale_y
                .play(now, Anim::new(0.96, 1.0, QUOTA_SCALE_MS, spring));
        }
        fx.opacity.retarget(now, 1.0, (fade_ms, easing::APPLE_OUT));
        fx.translate_y
            .retarget(now, 0.0, (TRANSITION_MS, easing::APPLE_OUT));
        self.feedback(now);
    }

    /// `ScheduleAppNotificationDismiss`: runs the timer for the time left.
    fn schedule(&mut self, now: f64) {
        if !self.card.auto_dismiss
            || self.hovered
            || self.pointer.is_some()
            || self.exiting
            || self.timer.deadline_ms.is_some()
        {
            return;
        }
        let remaining = self.timer.remaining_ms.clamp(1.0, MAX_DISMISS_MS);
        self.timer = DismissTimer {
            remaining_ms: remaining,
            deadline_ms: Some(now + remaining),
        };
    }

    /// Share of the dismiss time left at `now`: from the deadline while running, else the time left when paused.
    fn progress(&self, now: f64) -> f64 {
        let left = self
            .timer
            .deadline_ms
            .map_or(self.timer.remaining_ms, |deadline| deadline - now);
        let total = f64::from(self.card.dismiss_ms).clamp(1.0, MAX_DISMISS_MS);
        (left / total).clamp(0.0, 1.0)
    }

    /// `PauseAppNotificationDismiss`: freezes the countdown.
    fn pause(&mut self, now: f64) {
        if let Some(deadline) = self.timer.deadline_ms.take() {
            self.timer.remaining_ms = (deadline - now).clamp(1.0, MAX_DISMISS_MS);
        }
    }

    /// `AnimateAppNotificationHoverFeedback`: hover tint and the 1 DIP press nudge.
    fn feedback(&mut self, now: f64) {
        let interactive = !self.exiting;
        let dragging = interactive && self.pointer.is_some_and(|p| p.drag.is_dragging);
        let pressed = interactive && self.pointer.is_some() && !dragging;
        let hovered = interactive && self.hovered;
        let duration = if pressed || hovered {
            FEEDBACK_MS
        } else {
            FEEDBACK_OUT_MS
        };
        let surface = if pressed {
            0.065
        } else if hovered && !dragging {
            0.035
        } else {
            0.0
        };
        let ease = easing::APPLE_OUT;
        self.fx
            .hover_surface
            .retarget(now, surface, (duration, ease));
        let nudge = if pressed { 1.0 } else { 0.0 };
        self.fx.press_y.retarget(now, nudge, (duration, ease));
    }

    /// `SnapAppNotificationBack` plus the timer restart that follows a release.
    fn snap_back(&mut self, now: f64) {
        let ease = easing::APPLE_OUT;
        self.fx.shell_x.retarget(now, 0.0, (TRANSITION_MS, ease));
        self.fx.shell_y.retarget(now, 0.0, (TRANSITION_MS, ease));
        self.fx
            .translate_y
            .retarget(now, 0.0, (TRANSITION_MS, ease));
        self.fx.opacity.retarget(now, 1.0, (FEEDBACK_OUT_MS, ease));
        self.feedback(now);
        if !self.hovered {
            self.schedule(now);
        }
    }

    /// The card's own exit motion inside `BeginAppNotificationDismiss`.
    fn leave(&mut self, now: f64, direction: i32, immediate: bool) {
        let fade_ms = if immediate { 0.0 } else { QUOTA_EXIT_MS };
        self.fx
            .opacity
            .retarget(now, 0.0, (fade_ms, easing::APPLE_OUT));
        self.feedback(now);
        let lift = if direction == 0 { -3.0 } else { 0.0 };
        self.fx
            .translate_y
            .retarget(now, lift, (EXIT_MS, Ease::QuadIn));
        if direction != 0 {
            let travel = f64::from(direction) * (self.fx.shell_x.value(now).abs() + SWIPE_TRAVEL);
            self.fx
                .translate_x
                .retarget(now, travel, (EXIT_MS, Ease::QuadIn));
        }
        self.fx
            .shell_x
            .retarget(now, 0.0, (TRANSITION_MS, easing::APPLE_OUT));
        self.fx
            .shell_y
            .retarget(now, 0.0, (TRANSITION_MS, easing::APPLE_OUT));
    }
}

/// `StringComparison.OrdinalIgnoreCase` over Unicode letters.
fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(char::to_uppercase)
        .eq(b.chars().flat_map(char::to_uppercase))
}

/// Card for the quota alerts that waited for the notch (`AiQuotaBanner.Present`): grouped by provider in
/// arrival order of each provider.
#[must_use]
pub fn quota_card(alerts: &[AiQuotaAlert], geometry: Geometry, measure: &dyn Measure) -> Card {
    let look = theme::look();
    let rows = quota_rows(alerts);
    let context = i18n::tr("aiUsage.remaining");
    let width = QUOTA_MIN_WIDTH.max(geometry.collapsed_width);
    let headers: Vec<bool> = rows.iter().map(|r| r.header).collect();
    let layout = layout::quota_box(
        measure,
        width,
        &headers,
        &context,
        f64::from(look.text_scale),
    );
    let content_top = if geometry.dynamic_island {
        8.0
    } else {
        (geometry.collapsed_height - 6.0).max(14.0)
    };
    let height = layout::quota_height(geometry.collapsed_height, content_top, &layout);
    let radius = if geometry.dynamic_island {
        QUOTA_ISLAND_RADIUS
    } else {
        geometry.radius_collapsed
    };
    Card {
        shape: Shape {
            width,
            height,
            radius: (radius * f64::from(look.radius_scale)).min(height / 2.0),
            content_top,
        },
        look,
        content: Content::Quota(QuotaCard {
            rows,
            context,
            layout,
        }),
        dismiss_ms: QUOTA_DISMISS_MS,
        auto_dismiss: true,
        morph_ms: QUOTA_OPEN_MS,
        fade_ms: TRANSITION_MS,
        ease: Ease::DampedSpring,
        action: None,
    }
}

/// Builds the notification and its outline from the visible rows.
#[must_use]
pub fn app_card(
    notice: &AppNotice,
    geometry: Geometry,
    measure: &dyn Measure,
    options: NoticeOptions,
) -> Card {
    app_card_with_look(notice, geometry, measure, options, theme::look())
}

#[must_use]
pub(crate) fn app_card_with_look(
    notice: &AppNotice,
    geometry: Geometry,
    measure: &dyn Measure,
    options: NoticeOptions,
    look: theme::Look,
) -> Card {
    let label = app_label(&notice.app_name);
    let title = notice.title.trim();
    let title = if title.is_empty() { &label } else { title };
    let body = notice.body.trim();
    let has_source = !notice.app_name.trim().is_empty() && !eq_ignore_case(title, &label);
    let metrics = app_metrics(title, body, &geometry, options);
    let content_top = layout::NOTICE_MARGIN;
    let card_width = (metrics.width - layout::CARD_INSET).max(220.0);
    let notice_box = layout::notice_box(
        measure,
        card_width,
        body,
        has_source,
        f64::from(look.text_scale),
    );
    let height = geometry
        .collapsed_height
        .max(notice_box.row_height + 2.0 * layout::NOTICE_MARGIN);
    let avatar = initials(title, &label);
    let content = Content::App(AppCard {
        app_id: notice.app_id.clone(),
        initials: avatar,
        title: title.to_owned(),
        source: if has_source { label } else { String::new() },
        body: body.to_owned(),
        logo: notice.logo.clone(),
        layout: notice_box,
    });
    Card {
        content,
        shape: Shape {
            width: metrics.width,
            height,
            radius: (metrics.corner_radius * f64::from(look.radius_scale)).min(height / 2.0),
            content_top,
        },
        look,
        dismiss_ms: metrics.dismiss_ms,
        auto_dismiss: options.auto_dismiss,
        morph_ms: f64::from(metrics.morph_ms),
        fade_ms: f64::from(metrics.fade_ms),
        ease: easing::APPLE_OUT,
        action: notice.action.clone(),
    }
}

/// Size, corner and timing of a system notification card from its text and the settings.
fn app_metrics(
    title: &str,
    body: &str,
    geometry: &Geometry,
    options: NoticeOptions,
) -> BannerMetrics {
    banner_metrics(&BannerInput {
        expanded_width: options.expanded_width,
        corner_radius_expanded: geometry.expanded_radius,
        dynamic_island: geometry.dynamic_island,
        reduce_motion: options.reduce_motion,
        configured_duration_ms: options.duration_ms,
        title,
        body,
    })
}

/// The name shown for a notification's app, or the generic `Notification` when it has none.
fn app_label(app_name: &str) -> String {
    let name = app_name.trim();
    if name.is_empty() {
        i18n::tr("notification.title")
    } else {
        name.to_owned()
    }
}

/// Rows of a quota card: `GroupBy(Provider, OrdinalIgnoreCase).SelectMany`, the first row of each provider
/// carrying its header.
fn quota_rows(alerts: &[AiQuotaAlert]) -> Vec<QuotaRow> {
    let mut order: Vec<String> = Vec::new();
    for alert in alerts {
        if !order.iter().any(|p| eq_ignore_case(p, &alert.provider)) {
            order.push(alert.provider.clone());
        }
    }
    let mut rows = Vec::with_capacity(alerts.len());
    for provider in &order {
        let group = alerts
            .iter()
            .filter(|a| eq_ignore_case(&a.provider, provider));
        for (i, alert) in group.enumerate() {
            rows.push(quota_row(alert, i == 0));
        }
    }
    rows
}

fn quota_row(alert: &AiQuotaAlert, header: bool) -> QuotaRow {
    QuotaRow {
        provider: alert.provider.clone(),
        header,
        label: quota_label(alert),
        remaining: (100.0 - alert.window.used_percent).clamp(0.0, 100.0),
        critical: alert.threshold_percent == 20,
    }
}

fn quota_label(alert: &AiQuotaAlert) -> String {
    let mut label = ai_feed::window_label(&alert.window);
    if let Some(bucket) = alert
        .window
        .bucket
        .as_deref()
        .filter(|b| !b.is_empty() && !eq_ignore_case(b, &alert.provider))
    {
        label.push_str(" \u{b7} ");
        label.push_str(bucket);
    }
    label
}

fn dedupe_alerts(alerts: &mut Vec<AiQuotaAlert>) {
    let mut i = 0;
    while i < alerts.len() {
        let provider = alerts[i].provider.clone();
        let label = quota_label(&alerts[i]);
        let superseded = alerts[i + 1..]
            .iter()
            .any(|later| eq_ignore_case(&later.provider, &provider) && quota_label(later) == label);
        if superseded {
            alerts.remove(i);
        } else {
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignore_case_compares_beyond_ascii() {
        assert!(eq_ignore_case("ÉCOLE", "école"));
        assert!(!eq_ignore_case("Mail", "Mails"));
    }

    fn notice(app: &str, title: &str, body: &str) -> AppNotice {
        AppNotice {
            app_id: "mail.exe".into(),
            app_name: app.into(),
            title: title.into(),
            body: body.into(),
            logo: None,
            action: None,
        }
    }

    fn options() -> NoticeOptions {
        NoticeOptions {
            expanded_width: 600.0,
            duration_ms: 4_000,
            ..NoticeOptions::default()
        }
    }

    #[test]
    fn title_stays_primary_and_only_distinct_apps_get_a_source_row() {
        for (app, title, body, source, primary) in [
            ("Slack", "Channel", "", "Slack", "Channel"),
            (" École ", "ÉCOLE", "Hello", "", "ÉCOLE"),
            ("Mail", "  ", "Hello", "", "Mail"),
            ("", "Inbox", "Hello", "", "Inbox"),
        ] {
            let card = app_card(&notice(app, title, body), geometry(), &OneLine, options());
            let Content::App(shown) = card.content else {
                panic!("expected app notification");
            };
            assert_eq!(shown.source, source);
            assert_eq!(shown.title, primary);
            assert_eq!(shown.body, body);
        }
    }

    #[test]
    fn countdown_pauses_on_hover_and_takes_no_extra_space() {
        let message = notice("Mail", "Inbox", " ");
        let card = app_card(&message, geometry(), &OneLine, options());
        let mut banners = Banners::default();
        let shape = card.shape;
        assert_eq!(shape.height, layout::NOTICE_ICON + 2.0 * shape.content_top);
        banners.present(card, 0.0);
        banners.set_hovered(true, 1_000.0);
        assert_eq!(
            banners.visible(8_000.0).expect("hovered").progress,
            Some(0.75)
        );
        banners.set_hovered(false, 8_000.0);
        assert_eq!(
            banners.visible(9_000.0).expect("resumed").progress,
            Some(0.5)
        );

        let persistent = NoticeOptions {
            auto_dismiss: false,
            ..options()
        };
        let card = app_card(&message, geometry(), &OneLine, persistent);
        assert_eq!(card.shape, shape);
        banners.present(card, 10_000.0);
        assert_eq!(
            banners.visible(11_000.0).expect("persistent").progress,
            None
        );
    }

    #[test]
    fn click_activates_once_but_swipe_only_dismisses() {
        let message = notice("Mail", "Inbox", "Hello");
        for swipe in [false, true] {
            let mut banners = Banners::default();
            banners.present(app_card(&message, geometry(), &OneLine, options()), 0.0);
            assert!(banners.pointer_down((20.0, 20.0), 100.0));
            let end = if swipe { (220.0, 20.0) } else { (20.0, 20.0) };
            if swipe {
                assert!(banners.pointer_move(end, 150.0));
            }
            banners.pointer_up(end, 160.0);
            assert!(!banners.is_interactive());
            assert_eq!(
                banners.take_activation().as_deref(),
                (!swipe).then_some("mail.exe")
            );
            assert_eq!(banners.take_activation(), None);
        }
    }

    struct OneLine;

    impl Measure for OneLine {
        fn lines(&self, _text: &str, _size: f64, _width: f64) -> usize {
            1
        }
    }

    fn geometry() -> Geometry {
        Geometry {
            collapsed_width: 200.0,
            collapsed_height: 32.0,
            radius_collapsed: 16.0,
            expanded_radius: 34.0,
            dynamic_island: false,
        }
    }

    fn card(ask_id: u64) -> AgentCard {
        AgentCard {
            ask_id,
            header: "Claude Code \u{b7} demo".to_owned(),
            body: vec!["Bash: git status".to_owned()],
            buttons: vec![
                button(Action::Allow, "Allow", 14.0, Tone::Accent),
                button(Action::Deny, "Deny", 180.0, Tone::Danger),
            ],
            shape: Shape {
                width: 380.0,
                height: 90.0,
                radius: 16.0,
                content_top: 10.0,
            },
        }
    }

    fn button(action: Action, label: &str, x: f64, tone: Tone) -> AgentButton {
        AgentButton {
            action,
            label: label.to_owned(),
            rect: Rect {
                x,
                y: 50.0,
                w: 160.0,
                h: 26.0,
            },
            tone,
            selected: false,
        }
    }

    fn step(banners: &mut Banners, agent: Option<AgentCard>, now_ms: f64) -> Step {
        let measure = OneLine;
        banners.step(Frame {
            now_ms,
            now_unix_sec: 0,
            gate: Gate {
                can_present: false,
                closed: true,
            },
            alerts: Vec::new(),
            notices: Vec::new(),
            agent,
            geometry: geometry(),
            measure: &measure,
        })
    }

    fn step_notices(
        banners: &mut Banners,
        notices: Vec<AppNotice>,
        gate: Gate,
        now_ms: f64,
    ) -> Step {
        let measure = OneLine;
        banners.step(Frame {
            now_ms,
            now_unix_sec: 0,
            gate,
            alerts: Vec::new(),
            notices,
            agent: None,
            geometry: geometry(),
            measure: &measure,
        })
    }

    fn shown_title(banners: &Banners, now_ms: f64) -> String {
        let view = banners.visible(now_ms).expect("card on screen");
        let Content::App(app) = &view.card.content else {
            panic!("expected app notification");
        };
        app.title.clone()
    }

    #[test]
    fn notices_queue_while_busy_and_show_oldest_first() {
        let mut banners = Banners::default();
        let closed = Gate {
            can_present: false,
            closed: true,
        };
        let open = Gate {
            can_present: true,
            closed: true,
        };
        assert_eq!(
            step_notices(
                &mut banners,
                vec![notice("Mail", "First", ""), notice("Chat", "Second", "")],
                closed,
                0.0
            ),
            Step::Idle
        );
        assert!(banners.has_pending_notices());
        assert!(!banners.is_active());

        let step = step_notices(&mut banners, Vec::new(), open, 500.0);
        assert!(matches!(step, Step::Morph(_)));
        assert_eq!(shown_title(&banners, 500.0), "First");

        step_notices(
            &mut banners,
            vec![notice("Mail", "Third", "")],
            open,
            1_000.0,
        );
        assert_eq!(shown_title(&banners, 1_000.0), "First");
        assert!(banners.has_pending_notices());

        banners.dismiss(1_500.0);
        let leaving = Gate {
            can_present: false,
            closed: false,
        };
        step_notices(&mut banners, Vec::new(), leaving, 1_600.0);
        let step = step_notices(&mut banners, Vec::new(), open, 1_800.0);
        assert!(matches!(step, Step::Morph(_)));
        assert_eq!(shown_title(&banners, 1_800.0), "Second");
    }

    #[test]
    fn queued_notices_expire_after_the_wait_limit_and_keep_the_newest() {
        let mut banners = Banners::default();
        let closed = Gate {
            can_present: false,
            closed: true,
        };
        let open = Gate {
            can_present: true,
            closed: true,
        };
        step_notices(&mut banners, vec![notice("Mail", "Old", "")], closed, 0.0);
        assert_eq!(
            step_notices(&mut banners, Vec::new(), open, NOTICE_MAX_WAIT_MS + 1.0),
            Step::Idle
        );
        assert!(!banners.is_active());
        assert!(!banners.has_pending_notices());

        let burst = (0..=NOTICE_QUEUE_CAP)
            .map(|i| notice("Mail", &format!("Msg {i}"), ""))
            .collect();
        step_notices(&mut banners, burst, closed, 40_000.0);
        let step = step_notices(&mut banners, Vec::new(), open, 40_100.0);
        assert!(matches!(step, Step::Morph(_)));
        assert_eq!(shown_title(&banners, 40_100.0), "Msg 1");
    }

    #[test]
    fn card_stays_until_its_request_leaves() {
        let mut banners = Banners::default();
        assert!(matches!(
            step(&mut banners, Some(card(7)), 0.0),
            Step::Morph(_)
        ));
        assert_eq!(step(&mut banners, Some(card(7)), 60_000.0), Step::Idle);
        assert!(
            banners
                .visible(60_000.0)
                .is_some_and(|v| v.progress.is_none())
        );
        assert!(matches!(step(&mut banners, None, 60_100.0), Step::Morph(_)));
        assert!(
            banners.is_active(),
            "the card is still drawn while it leaves"
        );
        assert_eq!(step(&mut banners, None, 60_300.0), Step::Idle);
        assert!(!banners.is_active());
    }

    #[test]
    fn changed_card_updates_in_place_and_reshape_morphs() {
        let mut banners = Banners::default();
        step(&mut banners, Some(card(3)), 0.0);
        let mut next = card(3);
        next.buttons.truncate(1);
        assert_eq!(step(&mut banners, Some(next.clone()), 10.0), Step::Idle);
        let shown = banners.visible(10.0).expect("card on screen");
        assert!(matches!(&shown.card.content, Content::Agent(c) if c.buttons.len() == 1));
        next.shape.height = 120.0;
        assert!(matches!(
            step(&mut banners, Some(next), 20.0),
            Step::Morph(_)
        ));
    }

    #[test]
    fn buttons_are_hit_and_a_click_on_the_card_does_not_dismiss_it() {
        let mut banners = Banners::default();
        step(&mut banners, Some(card(5)), 0.0);
        assert_eq!(banners.agent_hit((20.0, 60.0)), Some((5, Action::Allow)));
        assert_eq!(banners.agent_hit((200.0, 60.0)), Some((5, Action::Deny)));
        assert_eq!(banners.agent_hit((20.0, 10.0)), None);
        assert!(banners.pointer_down((20.0, 10.0), 0.0));
        assert_eq!(banners.pointer_up((20.0, 10.0), 50.0), Step::Idle);
        assert_eq!(banners.dismiss(60.0), Step::Idle);
        assert!(
            banners.is_interactive(),
            "a click or right click is not a dismiss"
        );
    }

    #[test]
    fn an_agent_button_answers_only_when_press_and_release_hit_the_same_button_without_a_drag() {
        let mut banners = Banners::default();
        step(&mut banners, Some(card(5)), 0.0);
        assert!(banners.pointer_down((20.0, 60.0), 0.0));
        assert_eq!(
            banners.agent_click((20.0, 60.0), (20.0, 60.0)),
            Some((5, Action::Allow))
        );
        banners.pointer_up((20.0, 60.0), 10.0);

        assert!(banners.pointer_down((20.0, 60.0), 20.0));
        banners.pointer_move((200.0, 60.0), 30.0);
        assert_eq!(
            banners.agent_click((200.0, 60.0), (200.0, 60.0)),
            None,
            "releasing over another button does not answer it"
        );
        banners.pointer_up((200.0, 60.0), 40.0);

        assert!(banners.pointer_down((200.0, 60.0), 50.0));
        banners.pointer_move((300.0, 60.0), 60.0);
        assert_eq!(
            banners.agent_click((300.0, 60.0), (300.0, 60.0)),
            None,
            "a drag never answers a button"
        );
    }

    #[test]
    fn waiting_quota_alerts_keep_only_the_newest_per_provider_and_window() {
        let alert = |provider: &str, used_percent: f64, threshold_percent: i32| AiQuotaAlert {
            provider: provider.to_owned(),
            window: vnotch_core::ai_usage::AiQuotaWindow {
                label_key: "aiUsage.fiveHour".to_owned(),
                used_percent,
                duration_minutes: Some(300),
                resets_at_unix_sec: None,
                bucket: None,
            },
            threshold_percent,
        };
        let mut banners = Banners::default();
        let measure = OneLine;
        banners.step(Frame {
            now_ms: 0.0,
            now_unix_sec: 0,
            gate: Gate {
                can_present: true,
                closed: true,
            },
            alerts: vec![
                alert("Codex", 49.0, 50),
                alert("Claude", 49.0, 50),
                alert("Codex", 81.0, 20),
            ],
            notices: Vec::new(),
            agent: None,
            geometry: geometry(),
            measure: &measure,
        });
        let view = banners.visible(0.0).expect("quota card on screen");
        let Content::Quota(card) = &view.card.content else {
            panic!("expected quota card");
        };
        assert_eq!(card.rows.len(), 2);
        let codex = card
            .rows
            .iter()
            .find(|r| r.provider == "Codex")
            .expect("codex row");
        assert!(
            (codex.remaining - 19.0).abs() < 1e-6,
            "keeps the newest alert"
        );
    }
}
