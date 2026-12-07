//! The AI usage stat on Slint (`ui/notch/pages/ai_stat.slint`): the layout, readings and motions of
//! [`super::AiStatWidget`] (C# `AiUsageStatWidget` and `AiUsageMotion`) pushed as the primitives of a `StatData`. The
//! readings, metrics and texts are the ones the Direct2D widget uses; this module adds the same easing of bars,
//! flashes, reveal and rolling numbers as state it advances from a clock, and a Media page that mounts
//! `AiStatView` calls [`AiStat::frame`] on its tick while [`AiStat::needs_frame`] says so.

#![allow(
    dead_code,
    reason = "the Media page port mounts AiStatView and owns this widget column"
)]

use std::sync::Arc;

use slint::{Color, ModelRc, VecModel};

use super::{
    Account, BAR_EASE, BAR_EPSILON, BAR_MS, Bar, COLUMN, FADE_MS, FLASH_PEAK, LABEL, Metrics,
    REVEAL_MS, REVEAL_SLIDE, REVEAL_STEP_MS, Read, Reading, SETTLE_MS, accounts, body_height,
    expands, percent_number, plan_name, summary_text, window_duration,
};
use crate::ai_feed::AiModel;
use crate::anim::cubic_bezier;
use crate::easing::{APPLE_OUT, Anim, Motion};
use crate::i18n;
use crate::notch_ui::pages::svg::{glyph_view, split_fill_rule};
use crate::slint_ui::generated::{FlowCell, StatAllowance, StatBar, StatData, StatLogo, StatText};
use crate::widgets::system_monitor_widget::Presence;
use vnotch_core::ai_usage::AiUsageState;

/// Duration of one number roll in ms (`flow.rs`, `AnimationPrimitives._dur500`).
const ROLL_MS: f64 = 500.0;
/// `AnimationPrimitives._easeUiOut`.
const ROLL_EASE: [f64; 4] = [0.23, 1.0, 0.32, 1.0];
/// .NET ticks (100 ns) per second.
const TICKS_PER_SECOND: i64 = 10_000_000;

/// What the stat shows: the composed model, the time, and the settings its layout reads.
pub(crate) struct StatInput<'a> {
    /// The composed model the AI page also shows.
    pub(crate) model: &'a Arc<AiModel>,
    /// The current time in .NET UTC ticks.
    pub(crate) now: i64,
    /// Compact layout (`ai_usage_compact`).
    pub(crate) compact: bool,
    /// Reduced motion: bars jump instead of easing.
    pub(crate) reduce: bool,
}

/// The text of one rolling label (`flow.rs`'s `FlowText`): its current and previous text and when it last changed.
#[derive(Default)]
pub(crate) struct Roll {
    current: String,
    previous: String,
    started: Option<f64>,
}

impl Roll {
    /// Eased progress of the running roll at `now_ms`.
    fn progress(&self, now_ms: f64) -> Option<f64> {
        let elapsed = now_ms - self.started?;
        (elapsed < ROLL_MS).then(|| cubic_bezier(ROLL_EASE, elapsed / ROLL_MS))
    }

    /// Whether a roll is running at `now_ms`.
    pub(crate) fn busy(&self, now_ms: f64) -> bool {
        self.progress(now_ms).is_some()
    }

    /// Shows `text`: the cells of the roll from the previous text and its progress, or no cells (draw `text` as it
    /// is) when nothing rolls. The very first text is shown as it is; only a later change rolls.
    pub(crate) fn update(&mut self, text: &str, now_ms: f64) -> (ModelRc<FlowCell>, f32) {
        if self.current != text {
            if !self.current.is_empty() {
                self.previous = std::mem::take(&mut self.current);
                self.started = Some(now_ms);
            }
            text.clone_into(&mut self.current);
        }
        match self.progress(now_ms) {
            Some(p) if !self.previous.is_empty() => {
                let cells = flow_cells(&self.previous, text);
                (ModelRc::new(VecModel::from(cells)), narrow(p))
            }
            _ => {
                self.previous.clear();
                self.started = None;
                (ModelRc::default(), 1.0)
            }
        }
    }
}

/// The characters of `to`, each paired with the one at the same place value of `from` (aligned on the right): a digit
/// that changed rolls, an equal one stays, anything else crossfades. Old characters with no partner are dropped.
fn flow_cells(from: &str, to: &str) -> Vec<FlowCell> {
    let old: Vec<char> = from.chars().collect();
    let new: Vec<char> = to.chars().collect();
    let shift = old.len().cast_signed() - new.len().cast_signed();
    new.iter()
        .enumerate()
        .map(|(i, &ch)| {
            let partner = usize::try_from(i.cast_signed() + shift)
                .ok()
                .and_then(|j| old.get(j))
                .copied();
            let digits = partner.and_then(|o| o.to_digit(10)).zip(ch.to_digit(10));
            let (kind, from_text) = match (partner, digits) {
                (Some(o), _) if o == ch => (0, o.to_string()),
                (Some(_), Some(_)) => (1, String::new()),
                (Some(o), None) => (2, o.to_string()),
                (None, _) => (2, String::new()),
            };
            let (from_n, to_n) = match (kind, digits) {
                (1, Some((a, b))) => (a, b),
                _ => (0, 0),
            };
            FlowCell {
                ch: ch.to_string().into(),
                from: from_text.into(),
                kind,
                from_n: i32::try_from(from_n).unwrap_or(0),
                to_n: i32::try_from(to_n).unwrap_or(0),
            }
        })
        .collect()
}

/// The AI stat's motion state: the model it last showed, the bars, flashes, reveal and rolling numbers.
pub(crate) struct AiStat {
    last: Option<Arc<AiModel>>,
    second: i64,
    shown: bool,
    reveal_ms: Option<f64>,
    bars: [Motion; 4],
    flash_ms: [f64; 4],
    numbers: [Roll; 4],
    weekly: [Roll; 2],
}

impl Default for AiStat {
    fn default() -> Self {
        Self {
            last: None,
            second: 0,
            shown: false,
            reveal_ms: None,
            bars: std::array::from_fn(|_| Motion::at(100.0)),
            flash_ms: [f64::NEG_INFINITY; 4],
            numbers: std::array::from_fn(|_| Roll::default()),
            weekly: std::array::from_fn(|_| Roll::default()),
        }
    }
}

impl AiStat {
    /// Whether the stat must be shown again: `model` is not the one last shown, the second changed (texts follow the
    /// clock), or something still moves at `now_ms`.
    pub(crate) fn needs_frame(&self, model: &Arc<AiModel>, now: i64, now_ms: f64) -> bool {
        self.last
            .as_ref()
            .is_none_or(|last| !Arc::ptr_eq(last, model))
            || self.second != now / TICKS_PER_SECOND
            || self.busy(now_ms)
    }

    /// Tells the stat whether it is on screen. Coming on screen reveals its blocks and sweeps its bars in from full
    /// (C# `PresentWithEntrance`), unless motion is reduced. Returns whether a reveal started.
    pub(crate) fn set_shown(&mut self, presence: Presence, now_ms: f64) -> bool {
        let started = presence.shown && !self.shown && !presence.reduce_motion;
        self.shown = presence.shown;
        if started {
            self.reveal_ms = Some(now_ms);
            for bar in &mut self.bars {
                *bar = Motion::at(100.0);
            }
        }
        started
    }

    /// Whether a bar, a flash, a reveal or a rolling number still moves at `now_ms`, so the owner keeps ticking.
    pub(crate) fn busy(&self, now_ms: f64) -> bool {
        self.bars.iter().any(|bar| !bar.done(now_ms))
            || self.flash_ms.iter().any(|at| now_ms - at < BAR_MS)
            || self
                .reveal_ms
                .is_some_and(|start| now_ms - start < SETTLE_MS)
            || self
                .numbers
                .iter()
                .chain(&self.weekly)
                .any(|roll| roll.busy(now_ms))
    }

    /// The primitives of the stat at `now_ms`, advancing every motion.
    pub(crate) fn frame(&mut self, input: &StatInput<'_>, now_ms: f64) -> StatData {
        self.last = Some(Arc::clone(input.model));
        self.second = input.now / TICKS_PER_SECOND;
        let model: &AiModel = input.model;
        let accounts = accounts(model);
        if accounts.is_empty() {
            return StatData {
                content_height: 30.0,
                empty: i18n::tr("aiUsage.chooseProviders").as_str().into(),
                ..StatData::default()
            };
        }
        self.lay_out(input, &accounts, now_ms)
    }

    /// The primitives of the shown `accounts`, one block under the other.
    fn lay_out(
        &mut self,
        input: &StatInput<'_>,
        accounts: &[Account<'_>],
        now_ms: f64,
    ) -> StatData {
        let model: &AiModel = input.model;
        let m = Metrics {
            compact: input.compact,
            bar: model.appearance.bar_height,
        };
        let expanded = expands(accounts, model);
        let mut build = Build {
            stat: self,
            read: Read {
                now: input.now,
                appearance: &model.appearance,
                setup: model.claude_setup,
            },
            m,
            expanded,
            reduce: input.reduce,
            now_ms,
            out: Primitives::default(),
        };
        let mut top = 0.0;
        for (i, account) in accounts.iter().enumerate() {
            let (slide, opacity) = build.stat.reveal(now_ms, i);
            build.block(account, top + slide, opacity);
            let gap = if i == 0 && accounts.len() == 2 {
                m.inter_gap()
            } else {
                0.0
            };
            top += m.block_height(expanded) + gap;
        }
        let height = body_height(accounts.len(), m, expanded) + m.root_bottom();
        build.out.into_data(height)
    }

    /// The slide in DIPs and the opacity of block `order` while the stat reveals (C# `AiUsageMotion.Reveal`).
    fn reveal(&self, now_ms: f64, order: usize) -> (f32, f32) {
        let Some(start) = self.reveal_ms else {
            return (0.0, 1.0);
        };
        let delay = REVEAL_STEP_MS * f64::from(u32::try_from(order).unwrap_or(0));
        let elapsed = (now_ms - start - delay).max(0.0);
        let slide = Anim::new(REVEAL_SLIDE, 0.0, REVEAL_MS, APPLE_OUT).value(elapsed);
        let fade = Anim::new(0.0, 1.0, FADE_MS, APPLE_OUT).value(elapsed);
        (narrow(slide), narrow(fade))
    }

    /// The fill of the bar in `slot` shown now, in percent. A bar that moved eases to its target over [`BAR_MS`] and
    /// flashes; one without a window, or with motion reduced, jumps (C# `AiUsageMotion.BindBar`).
    fn fill(&mut self, bar: &Bar, reduce: bool, now_ms: f64) -> f64 {
        let (slot, available) = (bar.slot, bar.available);
        let motion = &mut self.bars[slot];
        let target = if available { bar.percent } else { 0.0 };
        if (motion.target() - target).abs() >= BAR_EPSILON {
            if reduce || !available {
                motion.set(target);
            } else {
                motion.retarget(now_ms, target, (BAR_MS, BAR_EASE));
                self.flash_ms[slot] = now_ms;
            }
        }
        motion.value(now_ms).clamp(0.0, 100.0)
    }

    /// The white flash over a bar that moved: up to [`FLASH_PEAK`] opacity at 32% of [`BAR_MS`], then none (C#
    /// `AttachBarFlash`).
    fn flash(&self, slot: usize, now_ms: f64) -> f64 {
        let elapsed = now_ms - self.flash_ms[slot];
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
}

/// The primitives collected while laying the blocks out.
#[derive(Default)]
struct Primitives {
    texts: Vec<StatText>,
    allowances: Vec<StatAllowance>,
    bars: Vec<StatBar>,
    logos: Vec<StatLogo>,
}

impl Primitives {
    fn into_data(self, content_height: f32) -> StatData {
        StatData {
            content_height,
            empty: slint::SharedString::new(),
            texts: ModelRc::new(VecModel::from(self.texts)),
            allowances: ModelRc::new(VecModel::from(self.allowances)),
            bars: ModelRc::new(VecModel::from(self.bars)),
            logos: ModelRc::new(VecModel::from(self.logos)),
        }
    }
}

/// One frame being laid out.
struct Build<'a> {
    stat: &'a mut AiStat,
    read: Read<'a>,
    m: Metrics,
    expanded: bool,
    reduce: bool,
    now_ms: f64,
    out: Primitives,
}

/// A label's place and ink: `x` is its left edge (its right edge when `right`), `y` its vertical centre.
struct Label {
    x: f32,
    y: f32,
    size: f32,
    color: Color,
    right: bool,
}

fn white() -> Color {
    Color::from_rgb_u8(255, 255, 255)
}

fn label_ink() -> Color {
    Color::from_argb_u8(LABEL.3, LABEL.0, LABEL.1, LABEL.2)
}

impl Build<'_> {
    fn plain(&mut self, label: &Label, text: &str, opacity: f32) {
        self.out.texts.push(StatText {
            x: label.x,
            y: label.y,
            size: label.size,
            text: text.into(),
            color: label.color,
            right: label.right,
            opacity,
            cells: ModelRc::default(),
            progress: 1.0,
        });
    }

    /// The provider's logo, when shown; returns where its name starts.
    fn logo(&mut self, account: &Account<'_>, center: f32, opacity: f32) -> f32 {
        if !self.read.appearance.show_logos {
            return 0.0;
        }
        let side = self.m.logo();
        let (commands, evenodd) = split_fill_rule(account.logo);
        let (vx, vy, vs) = glyph_view(commands);
        self.out.logos.push(StatLogo {
            y: center - side / 2.0,
            size: side,
            opacity,
            logo: commands.into(),
            evenodd,
            vx,
            vy,
            vs,
        });
        side + 5.0
    }

    /// One provider's block: its head, then its bar and summary, or its two quota rows when expanded.
    fn block(&mut self, account: &Account<'_>, top: f32, opacity: f32) {
        let m = self.m;
        let center = top + m.head() / 2.0;
        let name = Label {
            x: self.logo(account, center, opacity),
            y: center,
            size: m.title(),
            color: white(),
            right: false,
        };
        self.plain(&name, &account.usage.provider, opacity);
        if self.expanded {
            self.rows(account, (top, center), opacity);
            return;
        }
        let reading = account.reading(&self.read, false);
        self.allowance(account.slot(false), reading, (center, opacity));
        self.track(
            &account.bar(&self.read, false),
            top + m.head() + m.track_gap(),
            opacity,
        );
        self.summary(
            account,
            top + m.head() + m.bar_block() + m.summary_gap(),
            opacity,
        );
    }

    /// The expanded block: the plan on the head's right, then the primary and the weekly row.
    fn rows(&mut self, account: &Account<'_>, (top, center): (f32, f32), opacity: f32) {
        let m = self.m;
        let plan = plan_name(account.usage, self.read.appearance.show_plan);
        let label = Label {
            x: COLUMN,
            y: center,
            size: m.label(),
            color: label_ink(),
            right: true,
        };
        self.plain(&label, &plan, opacity);
        let primary = top + m.head() + m.row_gap(false);
        self.row(account, (false, primary), opacity);
        let weekly = primary + m.head() + m.bar_block() + m.row_gap(true);
        self.row(account, (true, weekly), opacity);
    }

    /// One quota row when expanded: the window name, its allowance, and its bar.
    fn row(&mut self, account: &Account<'_>, (weekly, top): (bool, f32), opacity: f32) {
        let m = self.m;
        let center = top + m.head() / 2.0;
        let name = if weekly {
            i18n::tr("aiUsage.compactSevenDay")
        } else {
            window_duration(account.primary)
        };
        let label = Label {
            x: 0.0,
            y: center,
            size: m.label(),
            color: label_ink(),
            right: false,
        };
        self.plain(&label, &name, opacity);
        let reading = account.reading(&self.read, weekly);
        self.allowance(account.slot(weekly), reading, (center, opacity));
        self.track(
            &account.bar(&self.read, weekly),
            top + m.head() + m.track_gap(),
            opacity,
        );
    }

    /// The summary line: the plan and window (or the status) on the left, the weekly percent on the right.
    fn summary(&mut self, account: &Account<'_>, top: f32, opacity: f32) {
        let center = top + Metrics::summary_line() / 2.0;
        let size = self.m.summary_size();
        let line = summary_text(account, &self.read);
        let left = Label {
            x: 0.0,
            y: center,
            size,
            color: label_ink(),
            right: false,
        };
        self.plain(&left, &line, opacity);
        if !self.read.appearance.show_weekly || account.usage.state != AiUsageState::Ready {
            return;
        }
        let weekly = account.reading(&self.read, true);
        let value = weekly.percent.map_or_else(
            || weekly.placeholder.to_owned(),
            |percent| format!("{}%", percent_number(percent)),
        );
        let week = format!("{} {value}", i18n::tr("aiUsage.compactSevenDay"));
        let (cells, progress) = self.stat.weekly[account.index].update(&week, self.now_ms);
        self.out.texts.push(StatText {
            x: COLUMN,
            y: center,
            size,
            text: week.as_str().into(),
            color: label_ink(),
            right: true,
            opacity,
            cells,
            progress,
        });
    }

    /// The allowance on the right of a line: `NN% left` with the number large (C# `CreateAllowance` and
    /// `EmphasizePercent`), or the placeholder large when there is no percent.
    fn allowance(&mut self, slot: usize, reading: Reading, (y, opacity): (f32, f32)) {
        let item = StatAllowance {
            right: COLUMN,
            y,
            big: self.m.allowance_number(),
            small: self.m.allowance_label(),
            lead: slint::SharedString::new(),
            tail: slint::SharedString::new(),
            text: reading.placeholder.into(),
            cells: ModelRc::default(),
            progress: 1.0,
            opacity,
        };
        let Some(value) = reading.percent else {
            self.out.allowances.push(item);
            return;
        };
        let number = percent_number(value);
        let key = if self.read.appearance.show_used {
            "aiUsage.used"
        } else {
            "aiUsage.left"
        };
        let label = i18n::fill(&i18n::tr(key), &[number.as_str()]);
        let (before, large, after) = split_allowance(&label, &number);
        let (cells, progress) = self.stat.numbers[slot].update(large, self.now_ms);
        self.out.allowances.push(StatAllowance {
            lead: before.into(),
            tail: after.into(),
            text: large.into(),
            cells,
            progress,
            ..item
        });
    }

    /// A bar: its track, the fill in the provider's colour, and the flash over it.
    fn track(&mut self, bar: &Bar, top: f32, opacity: f32) {
        let shown = self.stat.fill(bar, self.reduce, self.now_ms);
        let [r, g, b] = bar.rgb;
        self.out.bars.push(StatBar {
            y: top,
            height: self.m.bar,
            fill: narrow(shown),
            color: Color::from_rgb_u8(r, g, b),
            flash: narrow(self.stat.flash(bar.slot, self.now_ms)),
            opacity,
        });
    }
}

/// Splits the localized allowance `label` around the large `NN%` token of `number`: the text before it, the token
/// itself, and the text after it. A label without the token is all small text.
fn split_allowance<'a>(label: &'a str, number: &str) -> (&'a str, &'a str, &'a str) {
    let token = format!("{number}%");
    label.find(token.as_str()).map_or((label, "", ""), |at| {
        (
            &label[..at],
            &label[at..at + token.len()],
            &label[at + token.len()..],
        )
    })
}

/// Narrows a computed value to `f32`; everything here is bounded by the column.
#[allow(
    clippy::cast_possible_truncation,
    reason = "geometry in DIPs and opacities are bounded and fit in f32"
)]
fn narrow(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests {
    use slint::Model;

    use super::*;

    fn kinds(cells: &[FlowCell]) -> Vec<i32> {
        cells.iter().map(|c| c.kind).collect()
    }

    #[test]
    fn digits_that_changed_roll_and_equal_ones_stay() {
        let cells = flow_cells("58%", "59%");
        assert_eq!(kinds(&cells), vec![0, 1, 0]);
        assert_eq!((cells[1].from_n, cells[1].to_n), (8, 9));
    }

    #[test]
    fn places_pair_from_the_right() {
        // 99% to 100%: the new leading 1 has no partner and fades in; the other digits roll.
        let cells = flow_cells("99%", "100%");
        assert_eq!(kinds(&cells), vec![2, 1, 1, 0]);
        assert_eq!(cells[0].from.as_str(), "");
        // 100% to 99%: the vanished 1 is dropped.
        assert_eq!(flow_cells("100%", "99%").len(), 3);
    }

    #[test]
    fn a_non_digit_change_crossfades() {
        let cells = flow_cells("5%", "5x");
        assert_eq!(kinds(&cells), vec![0, 2]);
        assert_eq!(cells[1].from.as_str(), "%");
    }

    #[test]
    fn a_roll_starts_on_change_and_settles() {
        let mut roll = Roll::default();
        let (cells, progress) = roll.update("58%", 0.0);
        assert_eq!(
            (cells.row_count(), progress.to_bits()),
            (0, 1.0_f32.to_bits())
        );
        assert!(!roll.busy(1.0));
        let (cells, _) = roll.update("59%", 100.0);
        assert_eq!(cells.row_count(), 3);
        let (_, progress) = roll.update("59%", 250.0);
        assert!(progress > 0.0 && progress < 1.0);
        assert!(roll.busy(300.0));
        let (cells, _) = roll.update("59%", 700.0);
        assert_eq!(cells.row_count(), 0);
        assert!(!roll.busy(700.0));
    }

    #[test]
    fn the_allowance_splits_around_its_number() {
        assert_eq!(split_allowance("58% left", "58"), ("", "58%", " left"));
        assert_eq!(split_allowance("Left: 58%", "58"), ("Left: ", "58%", ""));
        assert_eq!(split_allowance("none", "58"), ("none", "", ""));
    }

    #[test]
    fn the_flash_peaks_early_and_ends() {
        let mut stat = AiStat::default();
        stat.flash_ms[0] = 0.0;
        let peak = stat.flash(0, BAR_MS * 0.32);
        assert!((peak - FLASH_PEAK).abs() < 1e-9);
        assert!(stat.flash(0, BAR_MS).abs() < f64::EPSILON);
        assert!(stat.flash(1, 10.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_bar_that_moved_eases_and_a_reduced_one_jumps() {
        let mut stat = AiStat::default();
        let bar = |slot, percent, available| Bar {
            slot,
            percent,
            available,
            rgb: [0; 3],
        };
        assert!((stat.fill(&bar(0, 40.0, true), false, 0.0) - 100.0).abs() < 1e-9);
        let halfway = stat.fill(&bar(0, 40.0, true), false, BAR_MS / 2.0);
        assert!(halfway < 100.0 && halfway > 40.0);
        assert!((stat.fill(&bar(0, 40.0, true), false, BAR_MS * 2.0) - 40.0).abs() < 1e-9);
        assert!((stat.fill(&bar(1, 25.0, true), true, 0.0) - 25.0).abs() < 1e-9);
        assert!(stat.fill(&bar(1, 25.0, false), false, 0.0).abs() < 1e-9);
    }
}
