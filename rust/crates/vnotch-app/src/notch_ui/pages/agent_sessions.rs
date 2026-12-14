//! The Agents page on Slint: one row per coding-agent CLI (Claude Code, Codex, Antigravity, Oh My Pi) in
//! `Tool::ALL` order, saying whether it runs, what its sessions do, on which project, and which one is in use now.
//! The rows come from the presence feed (`crate::agents::presence`), which scans only while the page is the active one
//! ([`NotchPage::shown`]) or the pill's agent status is on; `ui/notch/pages/agent_sessions.slint` draws them.
//!
//! For the offscreen snapshot tool, `VNOTCH_AGENTS_SAMPLE=1` shows fixed sample rows without starting the feed (the app
//! never sets it).

use std::time::{Duration, Instant};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use vnotch_core::agents::presence::{Activity, Row, Tool};
use vnotch_core::platform::shell_state::NotchView;

use super::svg::{glyph_view, split_fill_rule};
use super::{NotchPage, PageCx};
use crate::agents::presence;
use crate::notch_ui::bridge::Wake;
use crate::slint_ui::generated::{AgentSessionRow, AgentSessionsBridge};
use crate::{i18n, icon_data};

/// How often the page rereads the feed's rows while it shows; the feed itself scans every 2 s.
const POLL: Duration = Duration::from_millis(500);

/// The Agents page's model: the sample rows (snapshot tool only) and the rows last pushed (`None` while loading).
pub(crate) struct AgentSessions {
    sample: Option<Vec<Row>>,
    shown: Option<Option<Vec<Row>>>,
}

impl Default for AgentSessions {
    fn default() -> Self {
        Self {
            sample: std::env::var("VNOTCH_AGENTS_SAMPLE")
                .is_ok_and(|v| v == "1")
                .then(sample_rows),
            shown: None,
        }
    }
}

/// Fixed rows for the offscreen snapshot: every activity, a current tool, a long project name and a process count.
fn sample_rows() -> Vec<Row> {
    let row = |tool, activity, processes, project: &str, current| Row {
        tool,
        activity,
        processes,
        active: usize::from(activity > Activity::Idle),
        project: project.to_owned(),
        current,
    };
    vec![
        row(Tool::Claude, Activity::Working, 1, "V-Notch-Next", true),
        row(
            Tool::Codex,
            Activity::NeedsAttention,
            2,
            "a-very-long-project-folder-name-that-must-elide",
            false,
        ),
        row(Tool::Agy, Activity::NotRunning, 0, "", false),
        row(Tool::Omp, Activity::Idle, 3, "portfolio", false),
    ]
}

/// The brand mark of `tool`; Oh My Pi has none here, so it gets a terminal glyph.
const fn logo(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => icon_data::BRAND_CLAUDE,
        Tool::Codex => icon_data::BRAND_CODEX,
        Tool::Agy => icon_data::BRAND_ANTIGRAVITY,
        Tool::Omp => icon_data::AGENT_TERMINAL,
    }
}

/// The status word of an activity, and its tone for `agent_sessions.slint` (0 not running .. 4 needs you).
fn status(activity: Activity) -> (&'static str, i32) {
    match activity {
        Activity::NotRunning => ("agents.notRunning", 0),
        Activity::Idle => ("agents.open", 1),
        Activity::Done => ("agents.done", 2),
        Activity::Working => ("agents.working", 3),
        Activity::NeedsAttention => ("agents.needsYou", 4),
    }
}

/// One row's strings, mark and tone, as `agent_sessions.slint` draws them.
fn row_data(row: &Row) -> AgentSessionRow {
    let (commands, evenodd) = split_fill_rule(logo(row.tool));
    let (logo_x, logo_y, logo_size) = glyph_view(commands);
    let (key, tone) = status(row.activity);
    AgentSessionRow {
        name: row.tool.label().into(),
        logo: commands.into(),
        logo_evenodd: evenodd,
        logo_x,
        logo_y,
        logo_size,
        status: i18n::tr(key).into(),
        tone,
        project: row.project.as_str().into(),
        count: if row.processes > 1 {
            i18n::tr_with("agents.running", &[&row.processes.to_string()]).into()
        } else {
            SharedString::new()
        },
        current: row.current,
    }
}

impl NotchPage for AgentSessions {
    fn id(&self) -> &'static str {
        "agent-sessions"
    }

    fn view(&self) -> NotchView {
        NotchView::Agents
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        if self.sample.is_none() {
            presence::watch(shown);
        }
        if shown {
            self.shown = None;
        }
    }

    fn sync(&mut self, cx: &PageCx<'_>, _now: Instant) -> Wake {
        // Compared, not `presence::take_changed`: that flag is the pill's, one reader only.
        let rows = self.sample.clone().or_else(presence::rows);
        let loading = rows.is_none();
        if self.shown.as_ref() != Some(&rows) {
            let bridge = cx.ui.global::<AgentSessionsBridge<'_>>();
            let data: Vec<AgentSessionRow> = rows.iter().flatten().map(row_data).collect();
            bridge.set_rows(ModelRc::new(VecModel::from(data)));
            bridge.set_loading(loading);
            bridge.set_in_use_text(i18n::tr("agents.inUse").into());
            self.shown = Some(rows);
        }
        if loading {
            Wake::Frame
        } else {
            Wake::After(POLL)
        }
    }
}
