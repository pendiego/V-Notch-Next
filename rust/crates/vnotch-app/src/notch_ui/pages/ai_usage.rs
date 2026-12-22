//! The AI usage page on Slint (`NotchView::AiUsage`, key `aiusage`): one card per provider with its quota rows, or its
//! setup state and an action. The layout is the one the former page used ([`crate::widgets::ai_page::layout`]: the
//! C# measured geometry, the quota maths of `vnotch_core::ai_usage`); this module only converts it for
//! `ui/notch/pages/ai_usage.slint` and turns a press on a button into the page's action (a Codex refresh, or the
//! settings window on the AI usage section). The page grows with its rows, so its size follows the model.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::settings::model::NotchSettings;

use super::svg::{self, glyph_view, split_fill_rule};
use super::{FitHeight, NotchPage, PageCx};
use crate::ai_feed::{AiModel, AiUsageFeed};
use crate::notch_ui::bridge::Wake;
use crate::settings_ui::live;
use crate::slint_ui::generated::{AiPaneData, AiRowData, AiUsageBridge, FlowCell};
use crate::widgets::ai_page::{self, PaneLayout, RowLayout};
use crate::widgets::ai_stat_widget::view::Roll;
use crate::widgets::notch_chrome::{EMPTY_ACTION_PAGE, NARROW, WIDE};
use crate::{app_settings, i18n, icon_data, local_time};

/// How often the page re-reads the model: the reset texts and row fades change with the clock, and the feed publishes
/// a new model without telling the page.
const POLL: Duration = Duration::from_secs(1);
/// The frame the cards get at the start state of the entrance before it runs.
const ENTRANCE_ARM: Duration = Duration::from_millis(33);
/// The page redraws at this pace while a number rolls.
const ROLL_FRAME: Duration = Duration::from_millis(16);

/// The rolling numbers of one card: the focal figure and one percentage per quota row.
#[derive(Default)]
struct PaneRolls {
    focal: Roll,
    rows: Vec<Roll>,
}

/// The one AI usage monitor of the Slint notch, started on first use and handed to the settings window as its source.
/// Every notch part that reads AI usage (this page, the media page's stat, the pill rings, the quota banners) shares it.
pub(crate) fn shared_feed() -> &'static AiUsageFeed {
    static FEED: LazyLock<AiUsageFeed> = LazyLock::new(|| {
        let feed = AiUsageFeed::start(&live::current());
        crate::settings_ui::set_ai_source(feed.usage_source());
        feed
    });
    &FEED
}

/// The panes of the page as of one model and one second, with the page height they need.
struct Laid {
    model: Arc<AiModel>,
    second: i64,
    panes: Vec<PaneLayout>,
    height: f64,
}

/// The page: the layout of the last model, what was last pushed, and which pane's button does what.
pub(crate) struct AiUsage {
    laid: RefCell<Option<Laid>>,
    pushed: Option<Vec<PaneLayout>>,
    /// The models the page binds: cards, and every card's rows in one list, updated in place.
    panes_model: Rc<VecModel<AiPaneData>>,
    rows_model: Rc<VecModel<AiRowData>>,
    rolls: Vec<PaneRolls>,
    /// The last apply left a number rolling: the next one must write the settled values even once nothing is busy.
    was_rolling: bool,
    origin: Instant,
    /// Per pane, whether its buttons open the settings (true) or refresh (false); read by the Slint callback.
    actions: Rc<RefCell<Vec<bool>>>,
    settings: Option<Arc<NotchSettings>>,
    /// The fixed model the snapshot tool asked for (`VNOTCH_AI_SAMPLE`); never set in the running app.
    sample: Option<String>,
    fit: FitHeight,
    /// The entrance clock pushed to `AiUsageBridge::go`, and whether the cards have had their frame at `go == false`.
    go: bool,
    armed: bool,
}

impl Default for AiUsage {
    /// Reads the snapshot sample here, so the first page size already follows it.
    fn default() -> Self {
        let sample = std::env::var("VNOTCH_AI_SAMPLE").ok();
        if let Some(kind) = &sample {
            shared_feed().set_sample_model(sample_model(kind));
        }
        Self {
            laid: RefCell::default(),
            pushed: None,
            panes_model: Rc::default(),
            rows_model: Rc::default(),
            rolls: Vec::new(),
            was_rolling: false,
            origin: Instant::now(),
            actions: Rc::default(),
            settings: None,
            sample,
            fit: FitHeight::new(154.0),
            go: false,
            armed: false,
        }
    }
}

impl AiUsage {
    /// Lays the page out again when the model or the second changed; returns the page height.
    fn relayout(&self) -> f64 {
        if let Some(kind) = &self.sample {
            // The snapshot's feed worker may replace the sample; the page size must follow the sample.
            shared_feed().set_sample_model(sample_model(kind));
        }
        let model = shared_feed().model();
        let now = local_time::now_dotnet_ticks();
        let second = now / 10_000_000;
        let mut laid = self.laid.borrow_mut();
        if let Some(l) = laid.as_ref()
            && l.second == second
            && Arc::ptr_eq(&l.model, &model)
        {
            return l.height;
        }
        let panes = ai_page::layout(&model, now);
        let height = page_height(&panes);
        *laid = Some(Laid {
            model,
            second,
            panes,
            height,
        });
        height
    }
}

impl NotchPage for AiUsage {
    fn id(&self) -> &'static str {
        "ai-usage"
    }

    fn view(&self) -> NotchView {
        NotchView::AiUsage
    }

    fn size(&self, _island: bool) -> (f64, f64) {
        self.fit.want(self.relayout());
        let count = self.laid.borrow().as_ref().map_or(0, |l| l.panes.len());
        (f64::from(page_width(count)), self.fit.get())
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        // The quota banners take their alerts from the same monitor (not in a snapshot, which must not consume them).
        if !cx.ui.get_snapshot() {
            crate::notch_ui::overlay::set_quota_source(|| shared_feed().take_alerts());
        }
        let bridge = cx.ui.global::<AiUsageBridge<'_>>();
        bridge.set_panes(ModelRc::from(Rc::clone(&self.panes_model)));
        bridge.set_rows(ModelRc::from(Rc::clone(&self.rows_model)));
        let actions = Rc::clone(&self.actions);
        let frames = cx.frames.clone();
        bridge.on_activate(move |index| {
            let opens_settings = usize::try_from(index)
                .ok()
                .and_then(|i| actions.borrow().get(i).copied());
            match opens_settings {
                Some(true) => app_settings::open_settings(app_settings::SECTION_AI_USAGE),
                Some(false) => shared_feed().refresh(),
                None => return,
            }
            frames.request();
        });
    }

    fn sync(&mut self, cx: &PageCx<'_>, now: Instant) -> Wake {
        let settings = live::current();
        if self
            .settings
            .as_ref()
            .is_none_or(|last| !Arc::ptr_eq(last, &settings))
        {
            shared_feed().apply_settings(&settings, &live::baseline());
            self.settings = Some(settings);
        }
        if let Some(kind) = &self.sample {
            shared_feed().set_sample_model(sample_model(kind));
        }
        self.relayout();
        let now_ms = now.saturating_duration_since(self.origin).as_secs_f64() * 1000.0;
        let laid = self.laid.take();
        let mut rolling = false;
        if let Some(l) = laid.as_ref() {
            let changed = self.pushed.as_ref() != Some(&l.panes);
            if changed || self.was_rolling || self.busy(now_ms) {
                rolling = self.apply(cx, &l.panes, now_ms);
                self.was_rolling = rolling;
            }
            if changed {
                *self.actions.borrow_mut() = if l.panes.is_empty() {
                    vec![true]
                } else {
                    l.panes.iter().map(|p| p.opens_settings).collect()
                };
                self.pushed = Some(l.panes.clone());
            }
        }
        *self.laid.borrow_mut() = laid;
        let tick = if rolling { ROLL_FRAME } else { POLL };
        if self.go {
            return Wake::After(tick);
        }
        // The cards must draw once at `go == false`, then the entrance starts; a snapshot skips it.
        if self.armed || cx.ui.get_snapshot() {
            self.go = true;
            cx.ui.global::<AiUsageBridge<'_>>().set_go(true);
            return Wake::After(tick);
        }
        self.armed = true;
        Wake::After(ENTRANCE_ARM)
    }

    fn shown(&mut self, cx: &PageCx<'_>, shown: bool) {
        self.fit.release();
        self.go = false;
        self.armed = false;
        cx.ui.global::<AiUsageBridge<'_>>().set_go(false);
        if shown {
            // The first look at the page forces a Codex refresh, as the old shell did on opening it.
            shared_feed().refresh();
            self.pushed = None;
        }
        self.was_rolling = false;
    }
}

impl AiUsage {
    /// Whether any number is still rolling.
    fn busy(&self, now_ms: f64) -> bool {
        self.rolls
            .iter()
            .any(|p| p.focal.busy(now_ms) || p.rows.iter().any(|r| r.busy(now_ms)))
    }

    /// Shows `panes`: in place (`set_row_data` of what changed) while the cards and their rows are the same set, so
    /// bars ease and numbers roll; as new models otherwise. Returns whether a number is still rolling.
    fn apply(&mut self, cx: &PageCx<'_>, panes: &[PaneLayout], now_ms: f64) -> bool {
        let same_shape = self.pushed.as_ref().is_some_and(|old| {
            old.len() == panes.len()
                && old.iter().zip(panes).all(|(a, b)| a.rows.len() == b.rows.len())
        });
        if !same_shape {
            self.rolls = panes
                .iter()
                .map(|p| PaneRolls {
                    focal: Roll::default(),
                    rows: p.rows.iter().map(|_| Roll::default()).collect(),
                })
                .collect();
        }
        let count = panes.len();
        let mut pane_data_all = Vec::with_capacity(count);
        let mut row_data_all = Vec::new();
        let mut any_rolling = false;
        for (i, pane) in panes.iter().enumerate() {
            let rolls = &mut self.rolls[i];
            let focal = rolls.focal.update(
                pane.rows.first().map_or("", |r| r.number.as_str()),
                now_ms,
            );
            let (_, width) = card_frame(i, count);
            let geo = geometry(pane, width);
            for (k, (row, &g)) in pane.rows.iter().zip(&geo.rows).enumerate() {
                let percent = rolls.rows[k].update(&row.percent, now_ms);
                row_data_all.push(row_data(row, g, i, k, percent));
            }
            pane_data_all.push(pane_data(pane, i, count, &geo, focal));
            any_rolling |= rolls.focal.busy(now_ms) || rolls.rows.iter().any(|r| r.busy(now_ms));
        }
        if same_shape {
            let old = self.pushed.as_deref().unwrap_or_default();
            let busy = |p: usize, now_ms: f64, rolls: &[PaneRolls]| {
                rolls[p].focal.busy(now_ms) || rolls[p].rows.iter().any(|r| r.busy(now_ms))
            };
            let mut flat = 0;
            for (i, (new, data)) in panes.iter().zip(pane_data_all).enumerate() {
                let pane_busy = self.was_rolling || busy(i, now_ms, &self.rolls);
                if pane_busy || old[i] != *new {
                    self.panes_model.set_row_data(i, data);
                }
                for (k, row) in new.rows.iter().enumerate() {
                    let data = row_data_all[flat + k].clone();
                    if self.was_rolling || self.rolls[i].rows[k].busy(now_ms) || old[i].rows[k] != *row {
                        self.rows_model.set_row_data(flat + k, data);
                    }
                }
                flat += new.rows.len();
            }
        } else {
            self.panes_model.set_vec(pane_data_all);
            self.rows_model.set_vec(row_data_all);
        }
        push_texts(cx);
        any_rolling
    }
}

/// Pushes the texts around the cards to the page.
fn push_texts(cx: &PageCx<'_>) {
    let bridge = cx.ui.global::<AiUsageBridge<'_>>();
    bridge.set_empty_message(i18n::tr("aiUsage.chooseProviders").as_str().into());
    bridge.set_empty_icon(svg::commands(icon_data::NAV_AI).into());
    bridge.set_refresh_label(i18n::tr("aiUsage.refresh").as_str().into());
    bridge.set_settings_label(i18n::tr("aiUsage.openSettings").as_str().into());
}

/// Top of a card, from the board's `CARD_Y`.
const CARD_TOP: f32 = 44.0;
/// Card side margin on the page, gap between cards, and the card's own inset (board `CARD_X`, `INSET`).
const PAGE_PAD: f32 = 20.0;
const CARD_GAP: f32 = 10.0;
const INSET: f32 = 14.0;

/// Card-relative top of the first quota row, and the pitch parts of a row (board `quota`).
const FIRST_ROW: f32 = 84.0;
const BAR_OFFSET: f32 = 19.0;
const ROW_GAP: f32 = 8.0;
const CAPTION_LINE: f32 = 14.0;
const CARD_BOTTOM_PAD: f32 = 12.0;
/// Setup state: status text top, its line height, and the room under the button.
const STATUS_TOP: f32 = 35.5;
const STATUS_LINE: f32 = 17.0;
const BUTTON_TOP: f32 = 43.0;
const BUTTON_HEIGHT: f32 = 28.0;
const BUTTON_BOTTOM_PAD: f32 = 16.0;
/// Extra room a narrow card's stacked title takes above its status text.
const NARROW_HEADER: f32 = 21.0;

fn page_width(count: usize) -> f32 {
    if count >= 4 { WIDE as f32 } else { NARROW as f32 }
}

/// A card's frame: `(x, width)` of card `index` of `count`.
fn card_frame(index: usize, count: usize) -> (f32, f32) {
    let width = (page_width(count) - 2.0 * PAGE_PAD - CARD_GAP * (count.saturating_sub(1)) as f32)
        / count.max(1) as f32;
    (PAGE_PAD + index as f32 * (width + CARD_GAP), width)
}

/// Card-relative geometry of one pane.
struct Geo {
    /// Per row: label-line top, bar top, reset-line top.
    rows: Vec<(f32, f32, f32)>,
    footer_top: f32,
    status_top: f32,
    status_height: f32,
    button_top: f32,
    height: f32,
}

fn geometry(pane: &PaneLayout, width: f32) -> Geo {
    let mut geo = Geo {
        rows: Vec::new(),
        footer_top: 0.0,
        status_top: 0.0,
        status_height: 0.0,
        button_top: 0.0,
        height: 0.0,
    };
    if pane.button.is_some() {
        let lines = ai_page::wrapped_lines(
            pane.status.as_deref().unwrap_or_default(),
            width - 2.0 * INSET,
        );
        geo.status_top = STATUS_TOP + if pane.narrow { NARROW_HEADER } else { 0.0 };
        geo.status_height = lines * STATUS_LINE * crate::theme::look().text_scale;
        geo.button_top = geo.status_top + geo.status_height + (BUTTON_TOP - STATUS_TOP);
        geo.height = geo.button_top + BUTTON_HEIGHT + BUTTON_BOTTOM_PAD;
        return geo;
    }
    let mut bottom = FIRST_ROW - ROW_GAP;
    for row in &pane.rows {
        let top = bottom + ROW_GAP;
        let bar_top = top + BAR_OFFSET;
        bottom = bar_top + row.bar_height;
        let reset_top = bottom + 3.0;
        if row.reset.is_some() {
            bottom = reset_top + CAPTION_LINE;
        }
        geo.rows.push((top, bar_top, reset_top));
    }
    if pane.footer.is_some() {
        geo.footer_top = bottom + ROW_GAP;
        bottom = geo.footer_top + CAPTION_LINE;
    }
    geo.height = bottom + CARD_BOTTOM_PAD;
    geo
}

fn page_height(panes: &[PaneLayout]) -> f64 {
    if panes.is_empty() {
        return EMPTY_ACTION_PAGE;
    }
    let count = panes.len();
    let tallest = panes
        .iter()
        .enumerate()
        .map(|(i, p)| geometry(p, card_frame(i, count).1).height)
        .fold(0.0_f32, f32::max);
    f64::from(CARD_TOP + tallest + PAGE_PAD)
}

/// One pane for Slint, as card `index` of `count`.
#[allow(
    clippy::too_many_lines,
    reason = "one line per Slint property of the pane"
)]
fn pane_data(
    pane: &PaneLayout,
    index: usize,
    count: usize,
    geo: &Geo,
    (focal_cells, focal_progress): (ModelRc<FlowCell>, f32),
) -> AiPaneData {
    let (commands, evenodd) = split_fill_rule(pane.logo);
    let (logo_x, logo_y, logo_size) = glyph_view(commands);
    let (x, width) = card_frame(index, count);
    let (status, has_button) = pane.button.map_or_else(
        || (String::new(), false),
        |_| (pane.status.clone().unwrap_or_default(), true),
    );
    let footer = pane.footer.as_ref().map_or("", |(t, _)| t.as_str());
    AiPaneData {
        x,
        width,
        height: geo.height,
        name: pane.name.as_str().into(),
        plan: pane
            .plan
            .as_ref()
            .map_or_else(SharedString::new, |p| format!("· {p}").into()),
        show_logo: pane.show_logo,
        logo: commands.into(),
        logo_evenodd: evenodd,
        logo_x,
        logo_y,
        logo_size,
        narrow: pane.narrow,
        opens_settings: pane.opens_settings,
        focal: pane.rows.first().map_or("", |r| r.number.as_str()).into(),
        focal_cells,
        focal_progress,
        row_count: i32::try_from(pane.rows.len()).unwrap_or(0),
        status: status.as_str().into(),
        has_button,
        status_top: geo.status_top,
        status_height: geo.status_height,
        button_top: geo.button_top,
        footer: footer.into(),
        footer_top: geo.footer_top,
    }
}

/// One quota row for Slint, placed at `(top, bar_top, reset_top)`.
fn row_data(
    row: &RowLayout,
    (top, bar_top, reset_top): (f32, f32, f32),
    pane: usize,
    k: usize,
    (percent_cells, percent_progress): (ModelRc<FlowCell>, f32),
) -> AiRowData {
    AiRowData {
        pane: i32::try_from(pane).unwrap_or(0),
        k: i32::try_from(k).unwrap_or(0),
        percent_cells,
        percent_progress,
        top,
        bar_top,
        bar_height: row.bar_height,
        reset_top,
        opacity: row.opacity,
        fill: row.fill,
        state: row.state as i32,
        label: row.label.as_str().into(),
        percent: row.percent.as_str().into(),
        reset: row.reset.as_deref().unwrap_or_default().into(),
        has_reset: row.reset.is_some(),
    }
}

/// The model the snapshot tool draws for `VNOTCH_AI_SAMPLE`: `ai` (four providers), `two`, `one`, `empty`, or
/// `signedout` (a lone provider without quota rows). Debug data for `--snapshot-window notch` only.
fn sample_model(kind: &str) -> AiModel {
    use vnotch_core::ai_usage::{AiAccountUsage, AiUsageState};
    let mut model = crate::debug_samples::ai_model();
    if matches!(kind, "two" | "one" | "empty" | "signedout") {
        model.antigravity = AiAccountUsage::with_state("Antigravity", AiUsageState::Disabled);
        model.opencode_go = AiAccountUsage::with_state("OpenCode Go", AiUsageState::Disabled);
        model.copilot = AiAccountUsage::with_state("GitHub Copilot", AiUsageState::Disabled);
    }
    if matches!(kind, "one" | "empty" | "signedout") {
        model.appearance.show_claude = false;
    }
    if kind == "empty" {
        model.appearance.show_codex = false;
    }
    if kind == "signedout" {
        model.codex = AiAccountUsage::with_state("Codex", AiUsageState::SignedOut);
    }
    model
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_share_the_page_width_in_columns() {
        for count in 1..=5usize {
            let (left, _) = card_frame(0, count);
            let (x, width) = card_frame(count - 1, count);
            let right = if count >= 4 { 600.0 } else { 460.0 };
            assert!((left - 20.0).abs() < 1e-4);
            assert!(((x + width) - right).abs() < 1e-4);
        }
    }

    #[test]
    fn the_sample_models_show_the_asked_providers() {
        let all = ai_page::layout(&sample_model("ai"), 0);
        let names: Vec<&str> = all.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Codex",
                "Claude",
                "Antigravity",
                "OpenCode Go",
                "GitHub Copilot"
            ]
        );
        assert!(all.iter().all(|p| p.width > 0.0));
        assert!(all.windows(2).all(|w| w[0].left + w[0].width < w[1].left));
        assert_eq!(ai_page::layout(&sample_model("two"), 0).len(), 2);
        assert_eq!(ai_page::layout(&sample_model("one"), 0).len(), 1);
        assert!(ai_page::layout(&sample_model("empty"), 0).is_empty());
    }
}
