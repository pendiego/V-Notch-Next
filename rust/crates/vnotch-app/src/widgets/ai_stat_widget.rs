//! The AI usage stat in the media page's clock slot (C# `Controls/AiUsageStatWidget.cs`): one block per shown provider
//! with its bar and summary, or, for a lone provider with its weekly window, two quota rows.
//!
//! The data is the composed [`AiModel`] the AI page also draws. This widget only lays it out in the 130 DIP column
//! (C# `ColumnWidth`) and eases its bars and numbers as the C# `AiUsageMotion` does.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use vnotch_core::ai_usage::{
    AiAccountUsage, AiQuotaWindow, AiQuotaWindowVisual, AiUsageState, AiUsageWindowEntry,
    ClaudeBridgeSetupStatus, WindowVisualInput, compute_window_visual, resolve_account_windows,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

#[cfg(windows)]
use super::shell::text;
#[cfg(windows)]
use super::system_monitor_widget::Presence;
use crate::ai_feed::{AiAppearance, AiModel};
use crate::draw::Color;
#[cfg(windows)]
use crate::draw::Anchor;
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::easing::{Ease, Motion};
#[cfg(windows)]
use crate::easing::{APPLE_OUT, Anim, now_ms};
use crate::flow::FlowText;
#[cfg(windows)]
use crate::flow::Place;
use crate::local_time::dotnet_ticks;
use crate::{i18n, icon_data};

pub(crate) mod view;

/// Column width in DIPs (C# `ColumnWidth`).
const COLUMN: f32 = 130.0;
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
const TRACK: Color = Color(255, 255, 255, 0x1C);

/// What the widget draws: the composed model, the time, and the settings the layout reads.
pub struct AiView<'a> {
    /// The composed model the AI page draws.
    pub model: &'a Arc<AiModel>,
    /// The current time in .NET UTC ticks.
    pub now: i64,
    /// Compact layout (`ai_usage_compact`).
    pub compact: bool,
    /// Reduced motion: bars jump instead of easing.
    pub reduce: bool,
}

/// The AI usage stat widget: the model it last drew, and the motions of its bars, flashes and numbers.
pub struct AiStatWidget {
    last: RefCell<Option<Arc<AiModel>>>,
    /// Whether the widget is on screen.
    shown: Cell<bool>,
    /// When the reveal started, in ms, if one has.
    reveal_ms: Cell<Option<f64>>,
    /// Bar fills in percent, indexed by [`Account::slot`].
    bars: [Cell<Motion>; 4],
    /// When each bar last moved, in ms, indexed by [`Account::slot`].
    flash_ms: [Cell<f64>; 4],
    /// Big percent numbers, indexed by [`Account::slot`].
    numbers: [FlowText; 4],
    /// Weekly summary texts, indexed by provider.
    weekly: [FlowText; 2],
}

impl Default for AiStatWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl AiStatWidget {
    /// A widget that has drawn nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            last: RefCell::new(None),
            shown: Cell::new(false),
            reveal_ms: Cell::new(None),
            bars: std::array::from_fn(|_| Cell::new(Motion::at(100.0))),
            flash_ms: std::array::from_fn(|_| Cell::new(f64::NEG_INFINITY)),
            numbers: std::array::from_fn(|_| FlowText::default()),
            weekly: std::array::from_fn(|_| FlowText::default()),
        }
    }
}

#[cfg(windows)]
impl AiStatWidget {
    /// Whether `model` is not the one last drawn, so the owner must request a frame.
    #[must_use]
    pub fn changed(&self, model: &Arc<AiModel>) -> bool {
        self.last
            .borrow()
            .as_ref()
            .is_none_or(|last| !Arc::ptr_eq(last, model))
    }

    /// Tells the widget whether it is on screen. Coming on screen reveals its blocks and sweeps its bars in from full
    /// (C# `PresentWithEntrance`), unless motion is reduced. Returns whether a reveal started.
    pub fn set_shown(&self, presence: Presence, now: f64) -> bool {
        let Presence {
            shown,
            reduce_motion: reduce,
        } = presence;
        let started = shown && !self.shown.get() && !reduce;
        self.shown.set(shown);
        if started {
            self.reveal_ms.set(Some(now));
            for bar in &self.bars {
                bar.set(Motion::at(100.0));
            }
        }
        started
    }

    /// Whether a bar, a flash, a reveal or a rolling number is still moving at `now` (ms), so the owner keeps
    /// drawing frames.
    #[must_use]
    pub fn busy(&self, now: f64) -> bool {
        self.bars.iter().any(|bar| !bar.get().done(now))
            || self.flash_ms.iter().any(|at| now - at.get() < BAR_MS)
            || self
                .reveal_ms
                .get()
                .is_some_and(|start| now - start < SETTLE_MS)
            || self.numbers.iter().chain(&self.weekly).any(FlowText::busy)
    }

    #[cfg(windows)]
    /// Draws the widget into `column` (window pixels), centred vertically.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub fn draw(&self, cx: &DrawCx<'_>, column: D2D_RECT_F, view: &AiView<'_>) -> Result<()> {
        *self.last.borrow_mut() = Some(Arc::clone(view.model));
        let model: &AiModel = view.model;
        let accounts = accounts(model);
        if accounts.is_empty() {
            return draw_empty(cx, column);
        }
        let m = Metrics {
            compact: view.compact,
            bar: model.appearance.bar_height,
        };
        let expanded = expands(&accounts, model);
        let body = body_height(accounts.len(), m, expanded);
        let frame = Frame::centered(cx, column, body + m.root_bottom());
        let ctx = Ctx {
            cx,
            frame,
            m,
            now: view.now,
            appearance: &model.appearance,
            setup: model.claude_setup,
            expanded,
            reduce: view.reduce,
        };
        self.draw_accounts(&ctx, &accounts)
    }

    /// Draws every shown provider's block, one under the other.
    fn draw_accounts(&self, ctx: &Ctx<'_, '_>, accounts: &[Account<'_>]) -> Result<()> {
        let now = now_ms();
        let mut top = 0.0;
        for (i, account) in accounts.iter().enumerate() {
            let (slide, opacity) = self.reveal(now, i);
            let faded = ctx.cx.faded(opacity);
            let block = Ctx { cx: &faded, ..*ctx };
            self.draw_account(&block, account, top + slide)?;
            let gap = if i == 0 && accounts.len() == 2 {
                ctx.m.inter_gap()
            } else {
                0.0
            };
            top += ctx.m.block_height(ctx.expanded) + gap;
        }
        Ok(())
    }

    /// The slide in DIPs and the opacity of block `order` while the widget reveals (C# `AiUsageMotion.Reveal`).
    fn reveal(&self, now: f64, order: usize) -> (f32, f32) {
        let Some(start) = self.reveal_ms.get() else {
            return (0.0, 1.0);
        };
        let delay = REVEAL_STEP_MS * f64::from(u32::try_from(order).unwrap_or(0));
        let elapsed = (now - start - delay).max(0.0);
        let slide = Anim::new(REVEAL_SLIDE, 0.0, REVEAL_MS, APPLE_OUT).value(elapsed);
        let fade = Anim::new(0.0, 1.0, FADE_MS, APPLE_OUT).value(elapsed);
        (narrow(slide), narrow(fade))
    }

    /// One provider's block: its head, then its bar and summary, or its two quota rows when expanded.
    fn draw_account(&self, ctx: &Ctx<'_, '_>, account: &Account<'_>, top: f32) -> Result<()> {
        self.draw_head(ctx, account, top)?;
        if ctx.expanded {
            let primary = top + ctx.m.head() + ctx.m.row_gap(false);
            self.draw_row(ctx, account, (false, primary))?;
            let weekly = primary + ctx.m.head() + ctx.m.bar_block() + ctx.m.row_gap(true);
            return self.draw_row(ctx, account, (true, weekly));
        }
        let track = top + ctx.m.head() + ctx.m.track_gap();
        self.draw_track(ctx, &account.bar(&ctx.read(), false), track)?;
        let summary = top + ctx.m.head() + ctx.m.bar_block() + ctx.m.summary_gap();
        self.draw_summary(ctx, account, summary)
    }

    /// The head: the logo and provider name on the left; the plan when expanded, else the primary allowance, on the
    /// right.
    fn draw_head(&self, ctx: &Ctx<'_, '_>, account: &Account<'_>, top: f32) -> Result<()> {
        let m = ctx.m;
        let center = top + m.head() / 2.0;
        let mut left = 0.0;
        if ctx.appearance.show_logos {
            let side = m.logo();
            let logo = ctx.frame.rect(0.0, center - side / 2.0, (side, side));
            ctx.cx.icon(account.logo, logo, Color::WHITE)?;
            left = side + 5.0;
        }
        let name = text(&account.usage.provider, m.title(), Color::WHITE, ctx.cx);
        ctx.cx
            .text_anchored(&name, ctx.frame.px(left, center), Anchor::Left)?;
        if ctx.expanded {
            let plan = plan_name(account.usage, ctx.appearance.show_plan);
            let plan = text(&plan, m.label(), LABEL, ctx.cx);
            return ctx
                .cx
                .text_anchored(&plan, ctx.frame.px(COLUMN, center), Anchor::Right);
        }
        let reading = account.reading(&ctx.read(), false);
        self.draw_allowance(
            ctx,
            Allowance {
                slot: account.slot(false),
                reading,
                right: COLUMN,
                y: center,
            },
        )
    }

    /// One quota row when expanded: the window name, its allowance, and its bar.
    fn draw_row(
        &self,
        ctx: &Ctx<'_, '_>,
        account: &Account<'_>,
        (weekly, top): (bool, f32),
    ) -> Result<()> {
        let center = top + ctx.m.head() / 2.0;
        let label = if weekly {
            i18n::tr("aiUsage.compactSevenDay")
        } else {
            window_duration(account.primary)
        };
        let name = text(&label, ctx.m.label(), LABEL, ctx.cx);
        ctx.cx
            .text_anchored(&name, ctx.frame.px(0.0, center), Anchor::Left)?;
        let reading = account.reading(&ctx.read(), weekly);
        self.draw_allowance(
            ctx,
            Allowance {
                slot: account.slot(weekly),
                reading,
                right: COLUMN,
                y: center,
            },
        )?;
        let track = top + ctx.m.head() + ctx.m.track_gap();
        self.draw_track(ctx, &account.bar(&ctx.read(), weekly), track)
    }

    /// The summary line: the plan and window duration (or the status) on the left, the weekly percent on the right.
    fn draw_summary(&self, ctx: &Ctx<'_, '_>, account: &Account<'_>, top: f32) -> Result<()> {
        let center = top + Metrics::summary_line() / 2.0;
        let size = ctx.m.summary_size();
        let line = summary_text(account, &ctx.read());
        let left = text(&line, size, LABEL, ctx.cx);
        ctx.cx
            .text_anchored(&left, ctx.frame.px(0.0, center), Anchor::Left)?;
        if !ctx.appearance.show_weekly || account.usage.state != AiUsageState::Ready {
            return Ok(());
        }
        let weekly = account.reading(&ctx.read(), true);
        let value = weekly.percent.map_or_else(
            || weekly.placeholder.to_owned(),
            |percent| format!("{}%", percent_number(percent)),
        );
        let week = format!("{} {value}", i18n::tr("aiUsage.compactSevenDay"));
        let week = text(&week, size, LABEL, ctx.cx);
        self.weekly[account.index].show(
            ctx.cx,
            &week,
            Place {
                at: ctx.frame.px(COLUMN, center),
                anchor: Anchor::Right,
            },
        )
    }

    /// The allowance on the right of a line: `NN% left` with the number large (C# `CreateAllowance` and
    /// `EmphasizePercent`), or the placeholder large when there is no percent.
    fn draw_allowance(&self, ctx: &Ctx<'_, '_>, allowance: Allowance) -> Result<()> {
        let Some(value) = allowance.reading.percent else {
            let block = text(
                allowance.reading.placeholder,
                ctx.m.allowance_number(),
                Color::WHITE,
                ctx.cx,
            );
            let at = ctx.frame.px(allowance.right, allowance.y);
            return ctx.cx.text_anchored(&block, at, Anchor::Right);
        };
        self.draw_percent(ctx, allowance, value)
    }

    /// `NN% left` with the number large, laid out right to left (C# `EmphasizePercent`).
    fn draw_percent(&self, ctx: &Ctx<'_, '_>, allowance: Allowance, value: f64) -> Result<()> {
        let number = percent_number(value);
        let key = if ctx.appearance.show_used {
            "aiUsage.used"
        } else {
            "aiUsage.left"
        };
        let label = i18n::fill(&i18n::tr(key), &[number.as_str()]);
        let token = format!("{number}%");
        let (before, large, after) = match label.find(token.as_str()) {
            Some(at) => (&label[..at], token.as_str(), &label[at + token.len()..]),
            None => (label.as_str(), "", ""),
        };
        let small = ctx.m.allowance_label();
        let lead = text(before, small, Color::WHITE, ctx.cx);
        let main = text(large, ctx.m.allowance_number(), Color::WHITE, ctx.cx);
        let tail = text(after, small, Color::WHITE, ctx.cx);
        let lead_width = ctx.cx.text_width(&lead)?;
        let main_width = ctx.cx.text_width(&main)?;
        let tail_width = ctx.cx.text_width(&tail)?;
        let (right, y) = ctx.frame.px(allowance.right, allowance.y);
        let start = right - (lead_width + main_width + tail_width);
        ctx.cx.text_anchored(&lead, (start, y), Anchor::Left)?;
        let main_at = Place {
            at: (start + lead_width, y),
            anchor: Anchor::Left,
        };
        self.numbers[allowance.slot].show(ctx.cx, &main, main_at)?;
        let tail_at = (start + lead_width + main_width, y);
        ctx.cx.text_anchored(&tail, tail_at, Anchor::Left)
    }

    /// The fill of `bar` shown now, in percent. A bar that moved eases to its target over [`BAR_MS`] and flashes; one
    /// without a window, or with motion reduced, jumps (C# `AiUsageMotion.BindBar`).
    fn fill(&self, ctx: &Ctx<'_, '_>, bar: &Bar) -> f64 {
        let now = now_ms();
        let cell = &self.bars[bar.slot];
        let mut motion = cell.get();
        let target = if bar.available { bar.percent } else { 0.0 };
        if (motion.target() - target).abs() >= BAR_EPSILON {
            if ctx.reduce || !bar.available {
                motion.set(target);
            } else {
                motion.retarget(now, target, (BAR_MS, BAR_EASE));
                self.flash_ms[bar.slot].set(now);
            }
            cell.set(motion);
        }
        motion.value(now).clamp(0.0, 100.0)
    }

    /// The white flash over a bar that moved: up to [`FLASH_PEAK`] opacity at 32% of [`BAR_MS`], then none (C#
    /// `AttachBarFlash`).
    fn flash(&self, slot: usize) -> f64 {
        let elapsed = now_ms() - self.flash_ms[slot].get();
        if !(0.0..BAR_MS).contains(&elapsed) {
            return 0.0;
        }
        let peak = BAR_MS * 0.32;
        if elapsed < peak {
            FLASH_PEAK * elapsed / peak
        } else {
            FLASH_PEAK * (BAR_MS - elapsed) / (BAR_MS - peak)
        }
    }

    /// A bar: its track, the fill in the provider's colour, and the flash over it.
    fn draw_track(&self, ctx: &Ctx<'_, '_>, bar: &Bar, top: f32) -> Result<()> {
        let height = ctx.m.bar;
        let radius = ctx.frame.dip(height / 2.0);
        ctx.cx
            .rounded_rect(ctx.frame.rect(0.0, top, (COLUMN, height)), radius, TRACK)?;
        let shown = self.fill(ctx, bar);
        let width = narrow(f64::from(COLUMN) * shown / 100.0);
        if width > 0.0 {
            let [r, g, b] = bar.rgb;
            let rect = ctx.frame.rect(0.0, top, (width, height));
            ctx.cx.rounded_rect(rect, radius, Color(r, g, b, 255))?;
            let flash = self.flash(bar.slot);
            if flash > 0.0 {
                ctx.cx
                    .faded(narrow(flash))
                    .rounded_rect(rect, radius, Color::WHITE)?;
            }
        }
        Ok(())
    }
}

/// One provider's bar: its fill slot, the percent it shows, whether it has a window, and its colour.
struct Bar {
    slot: usize,
    percent: f64,
    available: bool,
    rgb: [u8; 3],
}

/// What every block is laid out and drawn with.
#[cfg(windows)]
struct Ctx<'a, 'd> {
    #[cfg(windows)]
    cx: &'a DrawCx<'d>,
    frame: Frame,
    m: Metrics,
    now: i64,
    appearance: &'a AiAppearance,
    setup: ClaudeBridgeSetupStatus,
    expanded: bool,
    reduce: bool,
}

#[cfg(windows)]
impl<'a> Ctx<'a, '_> {
    /// The inputs a reading needs, without the drawing context.
    fn read(&self) -> Read<'a> {
        Read {
            now: self.now,
            appearance: self.appearance,
            setup: self.setup,
        }
    }
}

/// What a reading of a window needs: the time, the appearance and the Claude bridge state. Shared by the Direct2D
/// drawing and the Slint view (`view.rs`).
#[derive(Clone, Copy)]
struct Read<'a> {
    now: i64,
    appearance: &'a AiAppearance,
    setup: ClaudeBridgeSetupStatus,
}

/// A right-aligned allowance: its slot, what it reads, and where its right edge and centre sit, in DIPs.
#[derive(Clone, Copy)]
struct Allowance {
    slot: usize,
    reading: Reading,
    right: f32,
    y: f32,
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
}

impl Metrics {
    fn pick(self, regular: f32, compact: f32) -> f32 {
        if self.compact { compact } else { regular }
    }

    fn logo(self) -> f32 {
        self.pick(12.0, 10.0)
    }

    fn title(self) -> f32 {
        self.pick(11.0, 10.0)
    }

    /// Height of a head row, which holds the provider name and the big percent.
    fn head(self) -> f32 {
        self.pick(20.0, 15.0)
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

    const fn summary_line() -> f32 {
        12.0
    }

    fn summary_size(self) -> f32 {
        self.pick(9.5, 8.5)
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
        self.pick(10.0, 9.0)
    }

    fn allowance_label(self) -> f32 {
        self.pick(9.0, 8.0)
    }

    fn allowance_number(self) -> f32 {
        self.pick(16.0, 12.0)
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
            self.head() + self.bar_block() + self.summary_gap() + Self::summary_line()
        }
    }
}

/// Frame of the widget's content in window pixels, with its DIP scale.
#[derive(Clone, Copy)]
struct Frame {
    x: f32,
    y: f32,
    scale: f32,
}

impl Frame {
    #[cfg(windows)]
    /// The frame whose `height` DIPs of content are centred vertically in `column`.
    fn centered(cx: &DrawCx<'_>, column: D2D_RECT_F, height: f32) -> Self {
        let y = column.top + (column.bottom - column.top - height * cx.scale) / 2.0;
        Self {
            x: column.left,
            y,
            scale: cx.scale,
        }
    }

    /// Window pixels of the DIP point `(x, y)`.
    fn px(self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.scale, self.y + y * self.scale)
    }

    /// Window pixels of the DIP rectangle `(x, y, width, height)`, as `(left, top, width, height)`.
    fn rect(self, x: f32, y: f32, (width, height): (f32, f32)) -> (f32, f32, f32, f32) {
        let (left, top) = self.px(x, y);
        (left, top, width * self.scale, height * self.scale)
    }

    /// A DIP length in window pixels.
    fn dip(self, value: f32) -> f32 {
        value * self.scale
    }
}

/// Narrows a computed geometry value to `f32`; widths here are bounded by the column.
#[allow(
    clippy::cast_possible_truncation,
    reason = "geometry in DIPs is bounded by the column and fits in f32"
)]
fn narrow(value: f64) -> f32 {
    value as f32
}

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
    // Antigravity is not one of the AI page's two providers: its ring shows whenever it is tracked.
    let usage = &model.antigravity;
    if !matches!(
        usage.state,
        AiUsageState::Disabled | AiUsageState::PrivacyBlocked
    ) {
        let (short, long) = account_windows(usage);
        rings.push(PillRing {
            logo: icon_data::BRAND_ANTIGRAVITY,
            rgb: model.appearance.antigravity_rgb,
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

#[cfg(windows)]
/// The placeholder drawn when no provider is shown.
fn draw_empty(cx: &DrawCx<'_>, column: D2D_RECT_F) -> Result<()> {
    let message = i18n::tr("aiUsage.chooseProviders");
    let block = text(&message, 11.0, LABEL, cx);
    let frame = Frame::centered(cx, column, 30.0);
    cx.text_wrapped(&block, frame.px(0.0, 0.0), COLUMN * cx.scale)?;
    Ok(())
}

#[cfg(test)]
mod pill_tests {
    use super::*;

    #[test]
    fn rings_follow_the_enabled_providers() {
        let mut model = crate::debug_samples::ai_model();
        model.appearance.show_codex = true;
        assert!(!pill_rings(&model, 0, false).is_empty());
        model.appearance.show_codex = false;
        model.appearance.show_claude = false;
        model.antigravity = AiAccountUsage::with_state("Antigravity", AiUsageState::Disabled);
        assert!(pill_rings(&model, 0, false).is_empty());
        model.antigravity = AiAccountUsage::with_state("Antigravity", AiUsageState::Loading);
        assert_eq!(pill_rings(&model, 0, false).len(), 1);
    }
}
