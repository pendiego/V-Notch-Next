//! The AI usage page on Slint (`NotchView::AiUsage`, key `aiusage`): one card per provider with its quota rows, or its
//! setup state and an action. The layout is the one the Direct2D page used ([`crate::widgets::ai_page::layout`]: the
//! C# measured geometry, the quota maths of `vnotch_core::ai_usage`); this module only converts it for
//! `ui/notch/pages/ai_usage.slint` and turns a press on a button into the page's action (a Codex refresh, or the
//! settings window on the AI usage section). The page grows with its rows, so its size follows the model.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::settings::model::NotchSettings;

use super::svg::{glyph_view, split_fill_rule};
use super::{NotchPage, PageCx};
use crate::ai_feed::{AiModel, AiUsageFeed};
use crate::notch_ui::bridge::Wake;
use crate::settings_ui::live;
use crate::slint_ui::generated::{AiPaneData, AiRowData, AiUsageBridge};
use crate::widgets::ai_page::{self, PaneLayout, RowLayout};
use crate::{app_settings, i18n, local_time};

/// How often the page re-reads the model: the reset texts and row fades change with the clock, and the feed publishes
/// a new model without telling the page.
const POLL: Duration = Duration::from_secs(1);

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
#[derive(Default)]
pub(crate) struct AiUsage {
    laid: RefCell<Option<Laid>>,
    pushed: Option<Vec<PaneLayout>>,
    /// Per pane, whether its buttons open the settings (true) or refresh (false); read by the Slint callback.
    actions: Rc<RefCell<Vec<bool>>>,
    settings: Option<Arc<NotchSettings>>,
    /// The fixed model the snapshot tool asked for (`VNOTCH_AI_SAMPLE`); never set in the running app.
    sample: Option<String>,
}

impl AiUsage {
    /// Lays the page out again when the model or the second changed; returns the page height.
    fn relayout(&self) -> f64 {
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
        let height = ai_page::page_height_of(&panes);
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

    fn size(&self, island: bool) -> (f64, f64) {
        let (width, _) = crate::widgets::page_size(NotchView::AiUsage, island);
        (width, self.relayout())
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        // The quota banners take their alerts from the same monitor (not in a snapshot, which must not consume them).
        if !cx.ui.get_snapshot() {
            crate::notch_ui::overlay::set_quota_source(|| shared_feed().take_alerts());
        }
        if cx.ui.get_snapshot() {
            self.sample = std::env::var("VNOTCH_AI_SAMPLE").ok();
            if let Some(kind) = &self.sample {
                shared_feed().set_sample_model(sample(kind));
            }
        }
        let bridge = cx.ui.global::<AiUsageBridge<'_>>();
        let (x, y, size) = glyph_view(&ai_page::refresh_glyph());
        bridge.set_refresh_glyph(ai_page::refresh_glyph().as_str().into());
        bridge.set_refresh_x(x);
        bridge.set_refresh_y(y);
        bridge.set_refresh_size(size);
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

    fn sync(&mut self, cx: &PageCx<'_>, _now: Instant) -> Wake {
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
            shared_feed().set_sample_model(sample(kind));
        }
        self.relayout();
        let laid = self.laid.borrow();
        if let Some(l) = laid.as_ref()
            && self.pushed.as_ref() != Some(&l.panes)
        {
            push(cx, &l.panes);
            *self.actions.borrow_mut() = l.panes.iter().map(|p| p.opens_settings).collect();
            self.pushed = Some(l.panes.clone());
        }
        Wake::After(POLL)
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        if shown {
            // The first look at the page forces a Codex refresh, as the old shell did on opening it.
            shared_feed().refresh();
            self.pushed = None;
        }
    }
}

/// Pushes `panes` and the texts around them to the page.
fn push(cx: &PageCx<'_>, panes: &[PaneLayout]) {
    let bridge = cx.ui.global::<AiUsageBridge<'_>>();
    let data: Vec<AiPaneData> = panes.iter().map(pane_data).collect();
    bridge.set_panes(ModelRc::new(VecModel::from(data)));
    let dividers: Vec<f32> = ai_page::divider_xs(panes.len()).to_vec();
    bridge.set_dividers(ModelRc::new(VecModel::from(dividers)));
    bridge.set_dividers_bottom(panes.iter().map(|p| p.bottom).fold(0.0_f32, f32::max));
    bridge.set_empty_message(i18n::tr("aiUsage.chooseProviders").as_str().into());
    bridge.set_refresh_label(i18n::tr("aiUsage.refresh").as_str().into());
    bridge.set_settings_label(i18n::tr("aiUsage.openSettings").as_str().into());
}

/// One pane for Slint.
#[allow(
    clippy::too_many_lines,
    reason = "one line per Slint property of the pane"
)]
fn pane_data(pane: &PaneLayout) -> AiPaneData {
    let (commands, evenodd) = split_fill_rule(pane.logo);
    let (logo_x, logo_y, logo_size) = glyph_view(commands);
    let [r, g, b] = pane.rgb;
    let (status, has_button, button_top) = pane.button.map_or_else(
        || (String::new(), false, 0.0),
        |b| (pane.status.clone().unwrap_or_default(), true, b.top),
    );
    let (footer, footer_top) = pane
        .footer
        .as_ref()
        .map_or_else(|| (String::new(), 0.0), |(t, top)| (t.clone(), *top));
    AiPaneData {
        left: pane.left,
        width: pane.width,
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
        compact: pane.compact,
        color: Color::from_rgb_u8(r, g, b),
        opens_settings: pane.opens_settings,
        rows: ModelRc::new(VecModel::from(
            pane.rows.iter().map(row_data).collect::<Vec<_>>(),
        )),
        status: status.as_str().into(),
        has_button,
        button_top,
        footer: footer.as_str().into(),
        footer_top,
        bottom: pane.bottom,
    }
}

/// One quota row for Slint.
fn row_data(row: &RowLayout) -> AiRowData {
    AiRowData {
        top: row.top,
        line: row.line,
        percent_size: row.percent_size,
        reset_top: row.reset_top,
        bar_top: row.bar_top,
        bar_height: row.bar_height,
        opacity: row.opacity,
        fill: row.fill,
        label: row.label.as_str().into(),
        percent: row.percent.as_str().into(),
        reset: row.reset.as_deref().unwrap_or_default().into(),
        has_reset: row.reset.is_some(),
    }
}

/// The model the snapshot tool draws for `VNOTCH_AI_SAMPLE`: `ai` (three providers), `two`, `one`, `empty`, or
/// `signedout` (a lone provider without quota rows). Debug data for `--snapshot-window notch` only.
fn sample(kind: &str) -> AiModel {
    use vnotch_core::ai_usage::{AiAccountUsage, AiUsageState};
    let mut model = crate::debug_samples::ai_model();
    if matches!(kind, "two" | "one" | "empty" | "signedout") {
        model.antigravity = AiAccountUsage::with_state("Antigravity", AiUsageState::Disabled);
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
    fn the_sample_models_show_the_asked_providers() {
        assert_eq!(ai_page::layout(&sample("ai"), 0).len(), 3);
        assert_eq!(ai_page::layout(&sample("two"), 0).len(), 2);
        assert_eq!(ai_page::layout(&sample("one"), 0).len(), 1);
        assert!(ai_page::layout(&sample("empty"), 0).is_empty());
    }
}
