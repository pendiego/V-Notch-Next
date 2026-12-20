//! The AI usage stat in the media page's clock slot (C# `Controls/AiUsageStatWidget.cs`): one block per shown provider
//! with its bar and summary, or, for a lone provider with its weekly window, two quota rows.

use vnotch_core::ai_usage::{
    AiAccountUsage, AiQuotaWindow, AiQuotaWindowVisual, AiUsageState, AiUsageWindowEntry,
    ClaudeBridgeSetupStatus, WindowVisualInput, compute_window_visual, resolve_account_windows,
};

use crate::ai_feed::{AiAppearance, AiModel};
use crate::draw::Color;
use crate::easing::Ease;
use crate::local_time::dotnet_ticks;
use crate::{i18n, icon_data};

pub(crate) mod view;

const COLUMN: f32 = 120.0;
const SLOT_HEIGHT: f32 = 92.0;
/// Bar change in ms and its curve: `AiUsageMotion.BindBar` (300 ms, `SnappySpline` 0.16 1 0.30 1).
const BAR_MS: f64 = 300.0;
const BAR_EASE: Ease = Ease::Bezier([0.16, 1.0, 0.30, 1.0]);
/// Peak opacity of the white flash over a bar that moved, reached at 32% of its time.
const FLASH_PEAK: f64 = 0.24;
/// Reveal when the widget comes on screen: blocks slide `REVEAL_SLIDE` DIPs and fade in, each `REVEAL_STEP_MS` after
/// the last (`AiUsageMotion.Reveal`).
const REVEAL_SLIDE: f64 = 10.0;
const REVEAL_MS: f64 = 220.0;
const FADE_MS: f64 = 180.0;
const REVEAL_STEP_MS: f64 = 35.0;
/// How long after a reveal or flash starts the widget keeps drawing frames.
const SETTLE_MS: f64 = 340.0;
/// Smallest bar change, in percent, that animates.
const BAR_EPSILON: f64 = 0.05;
/// Most quota windows read from one account; more are ignored.
const MAX_WINDOWS: usize = 32;
const NO_WINDOW: AiUsageWindowEntry = AiUsageWindowEntry {
    is_codex_bucket: false,
    matches_first_bucket: false,
    has_duration: false,
    duration_minutes: 0,
};

const LABEL: Color = Color(255, 255, 255, 0xB3);

/// One provider's bar: its fill slot, the percent it shows, whether it has a window, and its colour.
struct Bar {
    slot: usize,
    percent: f64,
    available: bool,
    rgb: [u8; 3],
}

/// What a reading of a window needs: the time, the appearance and the Claude bridge state. Shared by the native
/// drawing and the Slint view (`view.rs`).
#[derive(Clone, Copy)]
struct Read<'a> {
    now: i64,
    appearance: &'a AiAppearance,
    setup: ClaudeBridgeSetupStatus,
}

/// What a row shows for its window: the percent, or the placeholder standing for the missing percent.
#[derive(Clone, Copy)]
struct Reading {
    percent: Option<f64>,
    placeholder: &'static str,
}

/// One provider shown in the widget: its usage, colour, logo and the windows its rows read.
struct Account<'a> {
    usage: &'a AiAccountUsage,
    /// `0` for Codex, `1` for Claude: the provider's slot in the widget's bars and numbers.
    index: usize,
    rgb: [u8; 3],
    logo: &'static str,
    primary: Option<&'a AiQuotaWindow>,
    weekly: Option<&'a AiQuotaWindow>,
}

impl Account<'_> {
    fn window(&self, weekly: bool) -> Option<&AiQuotaWindow> {
        if weekly { self.weekly } else { self.primary }
    }

    /// The bar and number slot of a row: provider times two, plus one for the weekly row.
    fn slot(&self, weekly: bool) -> usize {
        self.index * 2 + usize::from(weekly)
    }

    fn reading(&self, read: &Read<'_>, weekly: bool) -> Reading {
        read_window(
            self.usage,
            self.window(weekly),
            read.now,
            read.appearance.show_used,
        )
    }

    /// The bar of a row: its slot, the percent it shows (none is an empty bar), and the provider's colour.
    fn bar(&self, read: &Read<'_>, weekly: bool) -> Bar {
        let reading = self.reading(read, weekly);
        Bar {
            slot: self.slot(weekly),
            percent: reading.percent.unwrap_or(0.0),
            available: reading.percent.is_some(),
            rgb: self.rgb,
        }
    }
}

/// The row metrics of the regular or compact layout, in DIPs (C# margins, font sizes and line heights).
#[derive(Clone, Copy)]
struct Metrics {
    compact: bool,
    /// Bar height, from `ai_usage_bar_height`.
    bar: f32,
    scale: f32,
}

impl Metrics {
    fn new(compact: bool, bar: f32, requested: f32, count: usize, expanded: bool) -> Self {
        let fixed = Self {
            compact,
            bar,
            scale: 0.0,
        };
        let full = Self {
            compact,
            bar,
            scale: 1.0,
        };
        let fixed_height = body_height(count, fixed, expanded) + fixed.root_bottom();
        let scaled_height = body_height(count, full, expanded) + full.root_bottom() - fixed_height;
        let fit = if scaled_height > 0.0 {
            (SLOT_HEIGHT - fixed_height) / scaled_height
        } else {
            requested
        };
        let scale = requested.min(fit.max(1.0));
        Self {
            compact,
            bar,
            scale,
        }
    }

    fn pick(self, regular: f32, compact: f32) -> f32 {
        if self.compact { compact } else { regular }
    }

    fn logo(self) -> f32 {
        self.pick(12.0, 10.0)
    }

    fn title(self) -> f32 {
        self.pick(11.0, 10.0) * self.scale
    }

    /// Height of a head row, which holds the provider name and the big percent.
    fn head(self) -> f32 {
        self.pick(20.0, 15.0) * self.scale
    }

    fn track_gap(self) -> f32 {
        self.pick(4.0, 2.0)
    }

    /// From a head row's top to the bar's bottom.
    fn bar_block(self) -> f32 {
        self.track_gap() + self.bar
    }

    fn summary_gap(self) -> f32 {
        self.pick(3.0, 1.0)
    }

    fn summary_line(self) -> f32 {
        12.0 * self.scale
    }

    fn summary_size(self) -> f32 {
        self.pick(9.5, 8.5) * self.scale
    }

    /// Gap above a quota row (C# `PrimaryQuota` and `WeeklyQuota` margins).
    fn row_gap(self, weekly: bool) -> f32 {
        let (regular, compact) = if weekly { (8.0, 6.0) } else { (6.0, 4.0) };
        self.pick(regular, compact)
    }

    /// Gap between the two provider blocks.
    fn inter_gap(self) -> f32 {
        self.pick(8.0, 4.0)
    }

    /// Breathing room under the widget (C# `_root.Margin`).
    fn root_bottom(self) -> f32 {
        self.pick(10.0, 8.0)
    }

    /// Font size of a window name, a plan, or a provider's summary label.
    fn label(self) -> f32 {
        self.pick(10.0, 9.0) * self.scale
    }

    fn allowance_label(self) -> f32 {
        self.pick(9.0, 8.0) * self.scale
    }

    fn allowance_number(self) -> f32 {
        self.pick(16.0, 12.0) * self.scale
    }

    /// Height of one provider block: the summary layout, or the head with two quota rows when expanded.
    fn block_height(self, expanded: bool) -> f32 {
        if expanded {
            self.head()
                + self.row_gap(false)
                + self.head()
                + self.bar_block()
                + self.row_gap(true)
                + self.head()
                + self.bar_block()
        } else {
            self.head() + self.bar_block() + self.summary_gap() + self.summary_line()
        }
    }
}

/// Narrows a computed geometry value to `f32`; widths here are bounded by the column.
#[allow(
    clippy::cast_possible_truncation,
    reason = "geometry in DIPs is bounded by the column and fits in f32"
)]

/// Whether the widget lays a lone Ready provider out as two quota rows (C# `expanded`).
fn expands(accounts: &[Account<'_>], model: &AiModel) -> bool {
    match accounts {
        [account] => {
            model.appearance.show_weekly
                && account.usage.state == AiUsageState::Ready
                && (account.primary.is_some() || account.weekly.is_some())
        }
        _ => false,
    }
}

/// Height of the shown providers' blocks and the gap between them.
fn body_height(count: usize, m: Metrics, expanded: bool) -> f32 {
    if count == 2 {
        2.0 * m.block_height(false) + m.inter_gap()
    } else {
        m.block_height(expanded)
    }
}

/// The providers the widget shows, in the user's order, each with the windows its rows read (C# `Present` and
/// `ShouldShowAccount`).
fn accounts(model: &AiModel) -> Vec<Account<'_>> {
    let appearance = &model.appearance;
    let mut order = [
        (
            &model.codex,
            0_usize,
            appearance.codex_rgb,
            icon_data::BRAND_CODEX,
        ),
        (
            &model.claude,
            1_usize,
            appearance.claude_rgb,
            icon_data::BRAND_CLAUDE,
        ),
    ];
    if appearance.claude_first {
        order.swap(0, 1);
    }
    order
        .into_iter()
        .filter(|(usage, ..)| shown(usage, appearance, model.claude_setup))
        .map(|(usage, index, rgb, logo)| {
            let (primary, weekly) = account_windows(usage);
            Account {
                usage,
                index,
                rgb,
                logo,
                primary,
                weekly,
            }
        })
        .collect()
}

/// One provider's usage ring on the folded pill.
pub struct PillRing {
    /// The provider's logo path data.
    pub logo: &'static str,
    /// The ring's color.
    pub rgb: [u8; 3],
    /// The percent the ring fills to (used or remaining, as the AI page shows it); `None` while there is no reading.
    pub percent: Option<f64>,
}

/// The rings the folded pill draws: one per shown provider in the user's order, each reading its `weekly` or short
/// window.
#[must_use]
pub fn pill_rings(model: &AiModel, now: i64, weekly: bool) -> Vec<PillRing> {
    let show_used = model.appearance.show_used;
    let mut rings: Vec<PillRing> = accounts(model)
        .iter()
        .map(|account| PillRing {
            logo: account.logo,
            rgb: account.rgb,
            percent: read_window(account.usage, account.window(weekly), now, show_used).percent,
        })
        .collect();
    // Antigravity and OpenCode Go are not among the AI page's two ordered providers: their rings show whenever
    // they are tracked.
    let extras = [
        (
            &model.antigravity,
            model.appearance.antigravity_rgb,
            icon_data::BRAND_ANTIGRAVITY,
        ),
        (
            &model.opencode_go,
            model.appearance.opencode_go_rgb,
            icon_data::BRAND_OPENCODE,
        ),
        (
            &model.copilot,
            model.appearance.copilot_rgb,
            icon_data::BRAND_COPILOT,
        ),
    ];
    for (usage, rgb, logo) in extras {
        if matches!(
            usage.state,
            AiUsageState::Disabled | AiUsageState::PrivacyBlocked
        ) {
            continue;
        }
        let (short, long) = account_windows(usage);
        rings.push(PillRing {
            logo,
            rgb,
            percent: read_window(usage, if weekly { long } else { short }, now, show_used).percent,
        });
    }
    rings
}

/// Whether `usage` shows: its provider is enabled, and a Claude account that is not Ready needs a connected bridge
/// without a custom endpoint (C# `ShouldShowAccount`).
fn shown(
    usage: &AiAccountUsage,
    appearance: &AiAppearance,
    setup: ClaudeBridgeSetupStatus,
) -> bool {
    let claude = usage.provider == "Claude";
    let enabled = if claude {
        appearance.show_claude
    } else {
        appearance.show_codex
    };
    if !enabled {
        return false;
    }
    if !claude || usage.state == AiUsageState::Ready {
        return true;
    }
    setup.matches_bridge_command
        && !setup.has_custom_api_endpoint
        && matches!(
            usage.state,
            AiUsageState::Waiting
                | AiUsageState::NoQuota
                | AiUsageState::Loading
                | AiUsageState::Unavailable
                | AiUsageState::PrivacyBlocked
        )
}

/// The short window (5 h, else the first) and the weekly window a Ready account's rows read (C#
/// `ResolveAccountWindows`).
fn account_windows(usage: &AiAccountUsage) -> (Option<&AiQuotaWindow>, Option<&AiQuotaWindow>) {
    let list = usage.windows.as_slice();
    if usage.state != AiUsageState::Ready || list.is_empty() {
        return (None, None);
    }
    let first = list.first().and_then(|window| window.bucket.as_deref());
    let mut entries = [NO_WINDOW; MAX_WINDOWS];
    for (entry, window) in entries.iter_mut().zip(list) {
        *entry = AiUsageWindowEntry {
            is_codex_bucket: window.bucket.as_deref() == Some("codex"),
            matches_first_bucket: window.bucket.as_deref() == first,
            has_duration: window.duration_minutes.is_some(),
            duration_minutes: window.duration_minutes.unwrap_or(0),
        };
    }
    let count = list.len().min(MAX_WINDOWS);
    let (short, long) = resolve_account_windows(&entries[..count]);
    let pick = |index: i32| usize::try_from(index).ok().and_then(|i| list.get(i));
    (pick(short), pick(long))
}

/// The visual numbers of `window` at `now` (C# `Measure` through `ComputeAiWindowVisual`).
fn visual(usage: &AiAccountUsage, window: &AiQuotaWindow, now: i64) -> AiQuotaWindowVisual {
    compute_window_visual(WindowVisualInput {
        used_percent: window.used_percent,
        duration_minutes: window.duration_minutes.unwrap_or(0),
        has_resets_at: window.resets_at_unix_sec.is_some(),
        resets_at_utc_ticks: window.resets_at_unix_sec.map_or(0, dotnet_ticks),
        has_updated_at: usage.updated_at_unix_sec.is_some(),
        updated_at_utc_ticks: usage.updated_at_unix_sec.map_or(0, dotnet_ticks),
        now_utc_ticks: now,
    })
}

/// What a row reads from `window`: its percent, or the placeholder when there is no window or it has reset.
fn read_window(
    usage: &AiAccountUsage,
    window: Option<&AiQuotaWindow>,
    now: i64,
    show_used: bool,
) -> Reading {
    let Some(window) = window else {
        let placeholder = if usage.state == AiUsageState::Loading {
            "\u{2026}"
        } else {
            "\u{2014}"
        };
        return Reading {
            percent: None,
            placeholder,
        };
    };
    let v = visual(usage, window, now);
    if v.is_expired != 0 {
        return Reading {
            percent: None,
            placeholder: "\u{2014}",
        };
    }
    let percent = if show_used {
        v.clamped_used_percent
    } else {
        v.clamped_remaining_percent
    };
    Reading {
        percent: Some(percent),
        placeholder: "\u{2014}",
    }
}

/// The summary line of an account (C# `Summary`): the plan and window, or the wait or status it is in.
fn summary_text(account: &Account<'_>, read: &Read<'_>) -> String {
    let usage = account.usage;
    if usage.state != AiUsageState::Ready {
        return i18n::tr(&status_key(usage, read.setup));
    }
    let expired = account
        .primary
        .is_some_and(|window| visual(usage, window, read.now).is_expired != 0);
    if expired {
        return i18n::tr("aiUsage.waitingShort");
    }
    if account.primary.is_none() {
        return i18n::tr("aiUsage.chooseProviders");
    }
    let plan = plan_name(usage, read.appearance.show_plan);
    let prefix = if plan.is_empty() {
        String::new()
    } else {
        format!("{plan} \u{b7} ")
    };
    format!("{prefix}{}", window_duration(account.primary))
}

/// The localization key of a provider's status when it has no quota rows (C# `Summary`).
fn status_key(usage: &AiAccountUsage, setup: ClaudeBridgeSetupStatus) -> String {
    let key = match usage.state {
        AiUsageState::Waiting if setup.has_custom_api_endpoint => "aiUsage.apiShort",
        AiUsageState::Waiting if !setup.matches_bridge_command => "aiUsage.connectShort",
        AiUsageState::Waiting => "aiUsage.activityShort",
        AiUsageState::SignedOut => "aiUsage.signIn",
        AiUsageState::NotInstalled => "aiUsage.statusMissing",
        AiUsageState::Unsupported => "aiUsage.noPlanShort",
        AiUsageState::NoQuota => "aiUsage.noQuotaShort",
        AiUsageState::Unavailable => "aiUsage.refresh",
        state => return format!("aiUsage.state.{state:?}"),
    };
    key.to_owned()
}

/// The window's name in compact form: `5h` for the short window (or none), `N min` otherwise (C# `WindowDuration`).
fn window_duration(window: Option<&AiQuotaWindow>) -> String {
    match window.and_then(|w| w.duration_minutes) {
        None | Some(300) => i18n::tr("aiUsage.compactFiveHour"),
        Some(minutes) => i18n::fill(
            &i18n::tr("aiUsage.minutes"),
            &[minutes.to_string().as_str()],
        ),
    }
}

/// The plan name when the appearance shows plans, capitalized (C# `AiUsageTypography.PlanName`).
fn plan_name(usage: &AiAccountUsage, show: bool) -> String {
    match usage.plan.as_deref().map(str::trim) {
        Some(plan) if show && !plan.is_empty() => {
            let mut chars = plan.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
        _ => String::new(),
    }
}

/// `percent.ToString("0.#")`: one decimal place at most.
fn percent_number(value: f64) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    format!("{rounded:.1}").trim_end_matches(".0").to_owned()
}

#[cfg(test)]
mod pill_tests {
    use super::*;

    #[test]
    fn the_gauge_follows_the_text_scale_inside_the_slot() {
        let single = Metrics::new(false, 5.0, 1.12, 1, false);
        assert!((single.scale - 1.12).abs() < 1e-6);
        for (count, expanded) in [(1, true), (2, false)] {
            assert!((Metrics::new(false, 5.0, 1.12, count, expanded).scale - 1.0).abs() < 1e-6);
            assert!((Metrics::new(false, 5.0, 1.0, count, expanded).scale - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn rings_follow_the_enabled_providers() {
        let mut model = crate::debug_samples::ai_model();
        model.appearance.show_codex = true;
        assert!(!pill_rings(&model, 0, false).is_empty());
        model.appearance.show_codex = false;
        model.appearance.show_claude = false;
        model.antigravity = AiAccountUsage::with_state("Antigravity", AiUsageState::Disabled);
        model.opencode_go = AiAccountUsage::with_state("OpenCode Go", AiUsageState::Disabled);
        model.copilot = AiAccountUsage::with_state("GitHub Copilot", AiUsageState::Disabled);
        assert!(pill_rings(&model, 0, false).is_empty());
        model.antigravity = AiAccountUsage::with_state("Antigravity", AiUsageState::Loading);
        assert_eq!(pill_rings(&model, 0, false).len(), 1);
        model.opencode_go = AiAccountUsage::with_state("OpenCode Go", AiUsageState::Loading);
        assert_eq!(pill_rings(&model, 0, false).len(), 2);
    }
}
