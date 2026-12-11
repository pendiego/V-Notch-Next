//! The AI usage page: one pane per provider with its quota windows, setup state and actions.
//!
//! The header and empty-state geometry is measured from the C# build (`docs/reference/cs-page-ai.png`);
//! quota rows follow `Controls/AiUsageNotchView.cs`. One layout pass feeds drawing, hit tests and the page
//! height, so they cannot disagree. Coordinates are DIPs from the notch's top-left corner.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::Result;
use vnotch_core::ai_usage::AiProviderCardSummary;
use vnotch_core::ai_usage::{
    AiAccountUsage, AiQuotaWindow, AiQuotaWindowVisual, AiUsageState,
    CLAUDE_SETUP_HAS_CUSTOM_ENDPOINT, CLAUDE_SETUP_HAS_SETTINGS_FILE, CLAUDE_SETUP_HAS_STATUS_LINE,
    CLAUDE_SETUP_MATCHES_BRIDGE, CardSummaryInput, ClaudeBridgeSetupStatus, ClaudeSetupStateInput,
    WindowVisualInput, compute_card_summary, compute_window_visual, resolve_claude_setup_state,
};
#[cfg(windows)]
use windows::core::Result;

#[cfg(windows)]
use super::shell::{NotchSpace, text};
use crate::ai_feed::{AiAppearance, AiModel, window_label};
use crate::draw::{Anchor, Color, weekday_abbreviation};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::i18n::fill;
use crate::local_time::{dotnet_ticks, local_parts, short_time};
use crate::theme;
use crate::{i18n, icon_data};

const STATUS: Color = Color(255, 255, 255, 0xB3);
const LABEL: Color = Color(255, 255, 255, 0xB3);
const MUTED: Color = theme::INK_DIM;
const SUBTLE: Color = theme::INK_FAINT;
const ICON: Color = theme::INK_DIM;
const BUTTON: Color = theme::TAB_ACTIVE;
const DIVIDER: Color = Color(255, 255, 255, 0x1F);
const TRACK: Color = Color(255, 255, 255, 0x1C);
/// Space between a pane's text and its card's edge.
const CARD_INSET: f32 = 10.0;

const PANE_LEFT_ONE: f32 = 23.6;
const PANE_WIDTH_ONE: f32 = 432.8;
const PANE_LEFTS_TWO: [f32; 2] = [23.6, 256.0];
const PANE_WIDTH_TWO: f32 = 204.4;
const DIVIDER_X: f32 = 239.3;
/// Three providers: panes this wide at these lefts, with a divider in each gap between their cards.
const PANE_LEFTS_THREE: [f32; 3] = [23.6, 177.2, 330.8];
const PANE_WIDTH_THREE: f32 = 125.6;
const DIVIDERS_THREE: [f32; 2] = [163.2, 316.8];
const DIVIDER_TOP: f32 = 38.0;

const HEADER_CENTER_Y: f32 = 50.0;
const HEADER_BUTTON_TOP: f32 = 36.0;
const HEADER_BUTTON: f32 = 28.0;
const BODY_TOP: f32 = 76.0;
const STATUS_SIZE: f32 = 13.0;
const STATUS_LINE: f32 = 17.0;
const BUTTON_WIDTH: f32 = 90.0;
const BUTTON_HEIGHT: f32 = 30.0;
const BUTTON_GAP: f32 = 14.0;
const FIRST_LINE: f32 = 30.0;
const LATER_LINE: f32 = 20.0;
const RESET_LINE: f32 = 13.0;
const ROW_GAP: f32 = 12.0;
const FOOTER_GAP: f32 = 8.0;
const FOOTER_LINE: f32 = 14.0;
const PAGE_BOTTOM_PAD: f32 = 18.0;
/// Height of the AI page when nothing needs more room (the notch's resting AI page size).
pub const MIN_PAGE_HEIGHT: f64 = 154.0;
const WEEKLY_MINUTES: i32 = 10_080;
/// Least gap between a row's label and its percentage, and the smallest the percentage shrinks to, in DIPs.
const MIN_LABEL_GAP: f32 = 6.0;
const MIN_PERCENT_SIZE: f32 = 9.0;
const CHARS_PER_EM: f32 = 0.55;

/// What a click on the AI page asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiAction {
    /// Force a Codex refresh.
    Refresh,
    /// Open the settings window on the AI usage section.
    OpenSettings,
}

/// A rectangle in DIPs from the notch's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rect {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl Rect {
    fn contains(self, x: f32, y: f32) -> bool {
        (self.left..self.left + self.width).contains(&x)
            && (self.top..self.top + self.height).contains(&y)
    }
}

/// One quota row, positioned inside its pane.
#[derive(Clone, PartialEq)]
pub(crate) struct RowLayout {
    pub(crate) top: f32,
    pub(crate) line: f32,
    pub(crate) percent_size: f32,
    pub(crate) reset_top: f32,
    pub(crate) bar_top: f32,
    pub(crate) bar_height: f32,
    pub(crate) opacity: f32,
    pub(crate) fill: f32,
    pub(crate) label: String,
    pub(crate) reset: Option<String>,
    pub(crate) percent: String,
    /// The shown number as `"{n}%"` (a dash once expired), the focal figure of a card.
    pub(crate) number: String,
    /// Bar colour class, see [`quota_state`].
    pub(crate) state: QuotaState,
}

/// The colour class of a quota bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuotaState {
    Ok,
    Warn,
    Danger,
    /// Status colours are off: the bar uses the accent.
    Accent,
}

/// Bar colour class from the share still left: above 30% ok, down to 10% warn, below danger.
pub(crate) fn quota_state(remaining: f64, status_colors: bool) -> QuotaState {
    if !status_colors {
        QuotaState::Accent
    } else if remaining > 30.0 {
        QuotaState::Ok
    } else if remaining > 10.0 {
        QuotaState::Warn
    } else {
        QuotaState::Danger
    }
}

/// One provider column with everything it shows.
#[derive(Clone, PartialEq)]
pub(crate) struct PaneLayout {
    pub(crate) name: String,
    pub(crate) plan: Option<String>,
    pub(crate) logo: &'static str,
    pub(crate) rgb: [u8; 3],
    pub(crate) show_logo: bool,
    /// Narrow pane (three providers): smaller type and no plan name.
    pub(crate) compact: bool,
    pub(crate) left: f32,
    pub(crate) width: f32,
    pub(crate) opens_settings: bool,
    pub(crate) rows: Vec<RowLayout>,
    pub(crate) status: Option<String>,
    pub(crate) button: Option<Rect>,
    pub(crate) footer: Option<(String, f32)>,
    pub(crate) bottom: f32,
}

/// X of the dividers between the cards of `panes` panes.
pub(crate) const fn divider_xs(panes: usize) -> &'static [f32] {
    match panes {
        2 => &[DIVIDER_X],
        3 => &DIVIDERS_THREE,
        _ => &[],
    }
}

/// The provider slot a pane is built into.
struct Slot<'a> {
    usage: &'a AiAccountUsage,
    rgb: [u8; 3],
    logo: &'static str,
    left: f32,
    width: f32,
}

/// Inputs shared by every pane.
struct Ctx<'a> {
    appearance: &'a AiAppearance,
    setup: &'a ClaudeBridgeSetupStatus,
    now: i64,
    /// Three panes share the page, so type is smaller.
    compact: bool,
}

/// Position of a quota row: the first row is the large one.
#[derive(Clone, Copy)]
struct Spot {
    first: bool,
    top: f32,
}

/// Height of the AI page for `model` at `now` (.NET ticks), never below [`MIN_PAGE_HEIGHT`].
#[must_use]
pub fn page_height(model: &AiModel, now: i64) -> f64 {
    page_height_of(&layout(model, now))
}

/// Height of the AI page whose panes are `panes`, never below [`MIN_PAGE_HEIGHT`].
pub(crate) fn page_height_of(panes: &[PaneLayout]) -> f64 {
    let bottom = panes.iter().map(|pane| pane.bottom).fold(0.0_f32, f32::max);
    MIN_PAGE_HEIGHT.max(f64::from(bottom + PAGE_BOTTOM_PAD))
}

/// The action under `(x, y)` in DIPs from the notch's top-left, if any.
#[must_use]
pub fn press(model: &AiModel, now: i64, x: f32, y: f32) -> Option<AiAction> {
    layout(model, now).iter().find_map(|pane| {
        let header = Rect {
            left: pane.left + pane.width - HEADER_BUTTON,
            top: HEADER_BUTTON_TOP,
            width: HEADER_BUTTON,
            height: HEADER_BUTTON,
        };
        let hit = header.contains(x, y) || pane.button.is_some_and(|b| b.contains(x, y));
        hit.then_some({
            if pane.opens_settings {
                AiAction::OpenSettings
            } else {
                AiAction::Refresh
            }
        })
    })
}

#[cfg(windows)]
/// Draws the page.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub(super) fn draw(cx: &DrawCx<'_>, space: &NotchSpace, model: &AiModel, now: i64) -> Result<()> {
    let panes = layout(model, now);
    if panes.is_empty() {
        let message_text = i18n::tr("aiUsage.chooseProviders");
        let message = text(&message_text, STATUS_SIZE, STATUS, cx);
        return cx.text_anchored(
            &message,
            (space.x(PANE_LEFT_ONE), space.y(BODY_TOP)),
            Anchor::Left,
        );
    }
    panes
        .iter()
        .try_for_each(|pane| draw_card(cx, space, pane))?;
    let dividers = divider_xs(panes.len());
    let bottom = panes.iter().map(|p| p.bottom).fold(0.0_f32, f32::max);
    for &x in dividers {
        let divider = space.rect((x, DIVIDER_TOP), (1.0, (bottom - DIVIDER_TOP).max(0.0)));
        cx.rounded_rect(divider, 0.5 * cx.scale, DIVIDER)?;
    }
    panes.iter().try_for_each(|pane| draw_pane(cx, space, pane))
}

#[cfg(windows)]
/// The card behind one pane (`theme::CARD`), inset `CARD_INSET` past its text on every side.
fn draw_card(cx: &DrawCx<'_>, space: &NotchSpace, pane: &PaneLayout) -> Result<()> {
    let rect = space.rect(
        (pane.left - CARD_INSET, BODY_TOP - CARD_INSET),
        (
            pane.width + 2.0 * CARD_INSET,
            pane.bottom - BODY_TOP + 2.0 * CARD_INSET,
        ),
    );
    cx.rounded_rect(rect, theme::RADIUS_CARD * cx.scale, theme::CARD)
}

/// The panes of the page for `model` at `now` (.NET ticks), one per shown provider.
pub(crate) fn layout(model: &AiModel, now: i64) -> Vec<PaneLayout> {
    let shown = shown_providers(model);
    let frames: &[(f32, f32)] = match shown.len() {
        1 => &[(PANE_LEFT_ONE, PANE_WIDTH_ONE)],
        2 => &[
            (PANE_LEFTS_TWO[0], PANE_WIDTH_TWO),
            (PANE_LEFTS_TWO[1], PANE_WIDTH_TWO),
        ],
        3 => &[
            (PANE_LEFTS_THREE[0], PANE_WIDTH_THREE),
            (PANE_LEFTS_THREE[1], PANE_WIDTH_THREE),
            (PANE_LEFTS_THREE[2], PANE_WIDTH_THREE),
        ],
        _ => &[],
    };
    let ctx = Ctx {
        appearance: &model.appearance,
        setup: &model.claude_setup,
        now,
        compact: shown.len() >= 3,
    };
    shown
        .iter()
        .zip(frames)
        .map(|(&(usage, rgb, logo), &(left, width))| {
            let slot = Slot {
                usage,
                rgb,
                logo,
                left,
                width,
            };
            build_pane(&slot, &ctx)
        })
        .collect()
}

/// The providers the settings show, in the user's order: `(usage, bar color, logo)`.
fn shown_providers(model: &AiModel) -> Vec<(&AiAccountUsage, [u8; 3], &'static str)> {
    let appearance = &model.appearance;
    let mut order = [
        (
            &model.codex,
            appearance.codex_rgb,
            icon_data::BRAND_CODEX,
            appearance.show_codex,
        ),
        (
            &model.claude,
            appearance.claude_rgb,
            icon_data::BRAND_CLAUDE,
            appearance.show_claude,
        ),
    ];
    if appearance.claude_first {
        order.swap(0, 1);
    }
    order
        .into_iter()
        .filter(|entry| entry.3)
        .map(|(usage, rgb, logo, _)| (usage, rgb, logo))
        // Antigravity is not one of the two providers the settings order: it follows them whenever it is tracked.
        .chain(antigravity_provider(model))
        .collect()
}

/// Antigravity's pane, when its usage is tracked (not disabled and not blocked by the privacy gates).
fn antigravity_provider(model: &AiModel) -> Option<(&AiAccountUsage, [u8; 3], &'static str)> {
    let usage = &model.antigravity;
    (!matches!(
        usage.state,
        AiUsageState::Disabled | AiUsageState::PrivacyBlocked
    ))
    .then_some((
        usage,
        model.appearance.antigravity_rgb,
        icon_data::BRAND_ANTIGRAVITY,
    ))
}

fn build_pane(slot: &Slot<'_>, ctx: &Ctx<'_>) -> PaneLayout {
    let usage = slot.usage;
    let windows = shown_windows(usage, ctx.appearance.show_weekly);
    let summary = card_summary(usage, windows.len(), ctx.now);
    let (status, opens_settings) =
        status_and_action(usage, *ctx.setup, windows.len(), summary.action_kind);
    let mut pane = PaneLayout {
        name: usage.provider.clone(),
        plan: plan_line(usage, ctx.appearance.show_plan && !ctx.compact),
        logo: slot.logo,
        rgb: slot.rgb,
        show_logo: ctx.appearance.show_logos,
        compact: ctx.compact,
        left: slot.left,
        width: slot.width,
        opens_settings,
        rows: Vec::new(),
        status: None,
        button: None,
        footer: None,
        bottom: BODY_TOP,
    };
    if summary.show_quota_rows != 0 && !windows.is_empty() {
        let source = QuotaSource {
            windows: &windows,
            summary,
            updated: usage.updated_at_unix_sec,
        };
        quota_body(&mut pane, &source, ctx);
    } else {
        empty_body(&mut pane, status, slot.left, slot.width);
    }
    pane
}

/// The plan name, capitalized, when the appearance shows plans and the provider reports one.
fn plan_line(usage: &AiAccountUsage, show_plan: bool) -> Option<String> {
    show_plan
        .then(|| {
            usage
                .plan
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(capitalized)
        })
        .flatten()
}

/// The card layout decision for `usage` with `window_count` windows shown, at `now` (.NET ticks).
fn card_summary(usage: &AiAccountUsage, window_count: usize, now: i64) -> AiProviderCardSummary {
    let updated = usage.updated_at_unix_sec;
    compute_card_summary(CardSummaryInput {
        state: usage.state as i32,
        window_count: i32::try_from(window_count).unwrap_or(i32::MAX),
        has_updated_at: updated.is_some(),
        updated_at_utc_ticks: updated.map_or(0, dotnet_ticks),
        now_utc_ticks: now,
    })
}

/// The quota windows a pane shows: the weekly window only when the appearance asks for it.
fn shown_windows(usage: &AiAccountUsage, show_weekly: bool) -> Vec<&AiQuotaWindow> {
    usage
        .windows
        .iter()
        .filter(|w| show_weekly || w.duration_minutes != Some(WEEKLY_MINUTES))
        .collect()
}

/// What a pane's quota rows and footer are drawn from.
struct QuotaSource<'a> {
    windows: &'a [&'a AiQuotaWindow],
    summary: AiProviderCardSummary,
    updated: Option<i64>,
}

/// Quota rows, and the footer when a single window is shown.
fn quota_body(pane: &mut PaneLayout, source: &QuotaSource<'_>, ctx: &Ctx<'_>) {
    let summary = source.summary;
    let visible = usize::try_from(summary.visible_window_count).unwrap_or(0);
    let mut top = BODY_TOP;
    for (index, window) in source.windows.iter().take(visible).enumerate() {
        let place = Spot {
            first: index == 0,
            top,
        };
        let row = build_row(window, place, source.updated, ctx);
        top = row.bar_top + row.bar_height + ROW_GAP;
        pane.bottom = row.bar_top + row.bar_height;
        pane.rows.push(row);
    }
    if let (1, Some(at)) = (summary.visible_window_count, source.updated) {
        let footer = if summary.is_stale != 0 {
            i18n::tr("aiUsage.stale")
        } else {
            fill(
                &i18n::tr("aiUsage.updated"),
                &[&short_time(at, &i18n::culture())],
            )
        };
        let footer_top = pane.bottom + FOOTER_GAP;
        pane.footer = Some((footer, footer_top));
        pane.bottom = footer_top + FOOTER_LINE;
    }
}

/// The status text and the action button of a pane without quota rows.
fn empty_body(pane: &mut PaneLayout, status: String, left: f32, width: f32) {
    let lines = wrapped_lines(&status, width);
    let button_top = BODY_TOP + lines * STATUS_LINE + BUTTON_GAP;
    pane.button = Some(Rect {
        left,
        top: button_top,
        width: BUTTON_WIDTH,
        height: BUTTON_HEIGHT,
    });
    pane.status = Some(status);
    pane.bottom = button_top + BUTTON_HEIGHT;
}

/// Size of a row's percentage: the first row is large, and every row shrinks when three panes share the page.
const fn percent_size((first, compact): (bool, bool)) -> f32 {
    match (first, compact) {
        (true, false) => 26.0,
        (true, true) => 18.0,
        (false, false) => 16.0,
        (false, true) => 14.0,
    }
}

fn build_row(window: &AiQuotaWindow, spot: Spot, updated: Option<i64>, ctx: &Ctx<'_>) -> RowLayout {
    let visual = compute_window_visual(WindowVisualInput {
        used_percent: window.used_percent,
        duration_minutes: window.duration_minutes.unwrap_or(0),
        has_resets_at: window.resets_at_unix_sec.is_some(),
        resets_at_utc_ticks: window.resets_at_unix_sec.map_or(0, dotnet_ticks),
        has_updated_at: updated.is_some(),
        updated_at_utc_ticks: updated.map_or(0, dotnet_ticks),
        now_utc_ticks: ctx.now,
    });
    let expired = visual.is_expired != 0;
    let shown = if ctx.appearance.show_used {
        visual.clamped_used_percent
    } else {
        visual.clamped_remaining_percent
    };
    let (line, reset_top, bar_top) = row_geometry(spot);
    RowLayout {
        top: spot.top,
        line,
        percent_size: percent_size((spot.first, ctx.compact)),
        reset_top,
        bar_top,
        bar_height: ctx.appearance.bar_height,
        opacity: visual.row_opacity as f32,
        fill: if expired { 0.0 } else { shown as f32 },
        label: window_label(window),
        reset: ctx
            .appearance
            .show_resets
            .then(|| reset_text(window, &visual)),
        percent: percent_label((!expired).then_some(shown), ctx.appearance.show_used),
        number: number_label((!expired).then_some(shown)),
        state: quota_state(visual.clamped_remaining_percent, ctx.appearance.status_colors),
    }
}

/// Line height, reset-line top and bar top of a quota row placed at `spot`.
fn row_geometry(spot: Spot) -> (f32, f32, f32) {
    let line = if spot.first { FIRST_LINE } else { LATER_LINE };
    let reset_top = spot.top + line + 1.0;
    let bar_top = reset_top + RESET_LINE + 6.0;
    (line, reset_top, bar_top)
}

/// Percent text of a quota row, or a dash once its window has expired (`None`).
fn percent_label(shown: Option<f64>, show_used: bool) -> String {
    match shown {
        Some(value) => percent_text(value, show_used),
        None => "—".to_owned(),
    }
}

fn status_and_action(
    usage: &AiAccountUsage,
    setup: ClaudeBridgeSetupStatus,
    window_count: usize,
    card_action: u8,
) -> (String, bool) {
    let (key, action) = if usage.provider == "Claude" {
        let (action, mode) = resolve_claude_setup_state(ClaudeSetupStateInput {
            usage_state: usage.state as i32,
            flags: setup_flags(setup),
        });
        let key = match mode {
            1 => "aiUsage.claudeNotConnected",
            2 => "aiUsage.claudeCustomEndpoint",
            3 => "aiUsage.claudeExistingStatusLine",
            _ => state_key(usage.state),
        };
        (key, action)
    } else {
        (state_key(usage.state), card_action)
    };
    let text = if usage.state == AiUsageState::Ready && window_count == 0 {
        i18n::tr("aiUsage.chooseProviders")
    } else {
        i18n::tr(key)
    };
    (text, action != 0)
}

const fn state_key(state: AiUsageState) -> &'static str {
    match state {
        AiUsageState::Disabled => "aiUsage.state.Disabled",
        AiUsageState::PrivacyBlocked => "aiUsage.state.PrivacyBlocked",
        AiUsageState::Loading => "aiUsage.state.Loading",
        AiUsageState::Ready => "aiUsage.state.Ready",
        AiUsageState::NotInstalled => "aiUsage.state.NotInstalled",
        AiUsageState::SignedOut => "aiUsage.state.SignedOut",
        AiUsageState::Unsupported => "aiUsage.state.Unsupported",
        AiUsageState::Waiting => "aiUsage.state.Waiting",
        AiUsageState::NoQuota => "aiUsage.state.NoQuota",
        AiUsageState::Unavailable => "aiUsage.state.Unavailable",
    }
}

fn setup_flags(setup: ClaudeBridgeSetupStatus) -> u32 {
    let mut flags = 0;
    if setup.has_settings_file {
        flags |= CLAUDE_SETUP_HAS_SETTINGS_FILE;
    }
    if setup.has_status_line {
        flags |= CLAUDE_SETUP_HAS_STATUS_LINE;
    }
    if setup.matches_bridge_command {
        flags |= CLAUDE_SETUP_MATCHES_BRIDGE;
    }
    if setup.has_custom_api_endpoint {
        flags |= CLAUDE_SETUP_HAS_CUSTOM_ENDPOINT;
    }
    flags
}

fn reset_text(window: &AiQuotaWindow, visual: &AiQuotaWindowVisual) -> String {
    match visual.reset_mode {
        1 => i18n::tr("aiUsage.expired"),
        2 => fill(
            &i18n::tr("aiUsage.minutes"),
            &[&visual.reset_minutes.to_string()],
        ),
        3 => fill(
            &i18n::tr("aiUsage.hoursMinutes"),
            &[
                &visual.reset_hours.to_string(),
                &visual.reset_minutes.to_string(),
            ],
        ),
        4 => window
            .resets_at_unix_sec
            .map_or_else(|| "—".to_owned(), weekday_and_time),
        _ => "—".to_owned(),
    }
}

fn weekday_and_time(unix_sec: i64) -> String {
    let culture = i18n::culture();
    let weekday = local_parts(unix_sec).map_or(0, |t| i32::from(t.wDayOfWeek));
    format!(
        "{} {}",
        weekday_abbreviation(&culture, weekday),
        short_time(unix_sec, &culture)
    )
}

/// The focal `"{n}%"` of a card, or a dash once its window has expired (`None`).
fn number_label(shown: Option<f64>) -> String {
    shown.map_or_else(|| "—".to_owned(), |v| format!("{}%", number_text(v)))
}

fn number_text(value: f64) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < f64::EPSILON {
        format!("{}", rounded.round() as i64)
    } else {
        format!("{rounded:.1}")
    }
}

fn percent_text(value: f64, show_used: bool) -> String {
    let number = number_text(value);
    let key = if show_used {
        "aiUsage.used"
    } else {
        "aiUsage.left"
    };
    fill(&i18n::tr(key), &[&number])
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Lines a status text wraps to at `width`, estimated from its length (at least one).
pub(crate) fn wrapped_lines(status: &str, width: f32) -> f32 {
    let per_line = (width / (STATUS_SIZE * CHARS_PER_EM)).max(1.0);
    (status.chars().count() as f32 / per_line).ceil().max(1.0)
}

#[cfg(windows)]
fn draw_pane(cx: &DrawCx<'_>, space: &NotchSpace, pane: &PaneLayout) -> Result<()> {
    draw_header(cx, space, pane)?;
    for row in &pane.rows {
        draw_row(cx, space, pane, row)?;
    }
    if let Some(button) = pane.button {
        draw_empty(cx, space, pane, button)?;
    }
    if let Some((footer, top)) = &pane.footer {
        let line = text(footer, 12.0, SUBTLE, cx);
        cx.text_anchored(
            &line,
            (space.x(pane.left), space.y(*top + FOOTER_LINE / 2.0)),
            Anchor::Left,
        )?;
    }
    Ok(())
}

#[cfg(windows)]
fn draw_header(cx: &DrawCx<'_>, space: &NotchSpace, pane: &PaneLayout) -> Result<()> {
    if pane.show_logo {
        let logo = space.centered((pane.left + 7.4, HEADER_CENTER_Y), (21.0, 21.0));
        cx.icon(pane.logo, logo, Color::WHITE)?;
    }
    let name = text(
        &pane.name,
        if pane.compact { 14.0 } else { 17.0 },
        Color::WHITE,
        cx,
    );
    let origin = (space.x(pane.left + 24.0), space.y(HEADER_CENTER_Y));
    cx.text_anchored(&name, origin, Anchor::Left)?;
    if let Some(plan) = &pane.plan {
        let name_width = cx.text_width(&name)?;
        let plan_label = format!("· {plan}");
        let plan_text = text(&plan_label, 11.0, MUTED, cx);
        let at = (origin.0 + name_width + 6.0 * cx.scale, origin.1);
        cx.text_anchored(&plan_text, at, Anchor::Left)?;
    }
    let center = (
        pane.left + pane.width - HEADER_BUTTON / 2.0,
        HEADER_BUTTON_TOP + HEADER_BUTTON / 2.0,
    );
    if pane.opens_settings {
        draw_tune(cx, space, center)
    } else {
        draw_refresh(cx, space, center)
    }
}

#[cfg(windows)]
/// The four-bar settings glyph (`AiUsageNotchView.TuneGeometry`), drawn in a 12 DIP box around `center`.
fn draw_tune(cx: &DrawCx<'_>, space: &NotchSpace, center: (f32, f32)) -> Result<()> {
    let (ox, oy) = (center.0 - 6.0, center.1 - 6.0);
    let bars = [
        (1.0, 2.5, 10.0, 1.5, 0.75),
        (1.0, 8.0, 10.0, 1.5, 0.75),
        (3.5, 1.0, 2.5, 4.5, 1.25),
        (7.0, 6.5, 2.5, 4.5, 1.25),
    ];
    for (x, y, w, h, radius) in bars {
        let rect = space.rect((ox + x, oy + y), (w, h));
        cx.rounded_rect(rect, radius * cx.scale, ICON)?;
    }
    Ok(())
}

#[cfg(windows)]
/// The refresh glyph (`AiUsageNotchView.RefreshGeometry`): a 294 degree ring with its arrowhead.
fn draw_refresh(cx: &DrawCx<'_>, space: &NotchSpace, center: (f32, f32)) -> Result<()> {
    let glyph = refresh_glyph();
    let dest = space.centered(center, (12.0, 12.0));
    cx.icon(&glyph, dest, ICON)
}

const ARROWHEAD: &str =
    "M20.4,2.7 Q21.5,1.6 21.5,3.2 L21.5,9 Q21.5,10 20.5,10 L14.7,10 Q13.1,10 14.2,8.9 Z";

/// The refresh glyph's path data on a 24 unit canvas.
pub(crate) fn refresh_glyph() -> String {
    const CENTER: f32 = 12.0;
    const R_OUTER: f32 = 9.6;
    const R_INNER: f32 = 6.4;
    let start = (-40.0_f32).to_radians();
    let end = 26.0_f32.to_radians();
    let at =
        |radius: f32, angle: f32| (CENTER + radius * angle.cos(), CENTER + radius * angle.sin());
    let (s_out, e_out) = (at(R_OUTER, start), at(R_OUTER, end));
    let (e_in, s_in) = (at(R_INNER, end), at(R_INNER, start));
    format!(
        "M{:.2},{:.2} A{R_OUTER},{R_OUTER} 0 1 0 {:.2},{:.2} L{:.2},{:.2} A{R_INNER},{R_INNER} 0 1 1 {:.2},{:.2} Z {ARROWHEAD}",
        s_out.0, s_out.1, e_out.0, e_out.1, e_in.0, e_in.1, s_in.0, s_in.1,
    )
}

#[cfg(windows)]
fn draw_row(cx: &DrawCx<'_>, space: &NotchSpace, pane: &PaneLayout, row: &RowLayout) -> Result<()> {
    let rgb = Color(pane.rgb[0], pane.rgb[1], pane.rgb[2], 255);
    let cx = &cx.faded(row.opacity);
    let mid = row.top + row.line / 2.0;
    let label = text(&row.label, 13.0, LABEL, cx);
    cx.text_anchored(&label, (space.x(pane.left), space.y(mid)), Anchor::Left)?;
    // The label keeps its room; a longer translation of the percentage shrinks to fit beside it instead of overlapping.
    let room = pane.width * cx.scale - cx.text_width(&label)? - MIN_LABEL_GAP * cx.scale;
    let mut size = row.percent_size;
    let mut percent = text(&row.percent, size, Color::WHITE, cx);
    while size > MIN_PERCENT_SIZE && cx.text_width(&percent)? > room {
        size -= 1.0;
        percent = text(&row.percent, size, Color::WHITE, cx);
    }
    cx.text_anchored(
        &percent,
        (space.x(pane.left + pane.width), space.y(mid)),
        Anchor::Right,
    )?;
    draw_reset(cx, space, pane, row)?;
    let bar_radius = row.bar_height / 2.0 * cx.scale;
    let track = space.rect((pane.left, row.bar_top), (pane.width, row.bar_height));
    cx.rounded_rect(track, bar_radius, TRACK)?;
    if row.fill > 0.0 {
        let fill_width = pane.width * row.fill / 100.0;
        let fill = space.rect((pane.left, row.bar_top), (fill_width, row.bar_height));
        cx.rounded_rect(fill, bar_radius, rgb)?;
    }
    Ok(())
}

#[cfg(windows)]
/// The reset line under a quota row's label, when the row shows one.
fn draw_reset(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    pane: &PaneLayout,
    row: &RowLayout,
) -> Result<()> {
    let Some(reset) = &row.reset else {
        return Ok(());
    };
    let reset_label = text(reset, 12.0, SUBTLE, cx);
    let at = (
        space.x(pane.left),
        space.y(row.reset_top + RESET_LINE / 2.0),
    );
    cx.text_anchored(&reset_label, at, Anchor::Left)
}

#[cfg(windows)]
fn draw_empty(cx: &DrawCx<'_>, space: &NotchSpace, pane: &PaneLayout, button: Rect) -> Result<()> {
    let Some(status) = pane.status.as_deref() else {
        return Ok(());
    };
    let block = text(status, STATUS_SIZE, STATUS, cx);
    let at = (space.x(pane.left), space.y(BODY_TOP));
    cx.text_wrapped(&block, at, pane.width * cx.scale)?;
    let rect = space.rect((button.left, button.top), (button.width, button.height));
    cx.rounded_rect(rect, button.height / 2.0 * cx.scale, BUTTON)?;
    let key = if pane.opens_settings {
        "aiUsage.openSettings"
    } else {
        "aiUsage.refresh"
    };
    let label_text = i18n::tr(key);
    let label = text(&label_text, 13.0, Color::WHITE, cx);
    let center = (
        space.x(button.left + button.width / 2.0),
        space.y(button.top + button.height / 2.0),
    );
    cx.text_anchored(&label, center, Anchor::Center)
}

#[cfg(test)]
mod tests {
    use super::{QuotaState, quota_state};

    #[test]
    fn quota_bar_state_follows_the_share_left() {
        assert_eq!(quota_state(31.0, true), QuotaState::Ok);
        assert_eq!(quota_state(30.0, true), QuotaState::Warn);
        assert_eq!(quota_state(11.0, true), QuotaState::Warn);
        assert_eq!(quota_state(10.0, true), QuotaState::Danger);
        assert_eq!(quota_state(5.0, false), QuotaState::Accent);
    }
}
