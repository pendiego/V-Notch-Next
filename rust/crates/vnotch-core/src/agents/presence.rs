//! Which coding-agent CLIs run on this PC and what their sessions do: Claude Code, Codex, Antigravity CLI (`agy`) and
//! Oh My Pi (`omp`). The app scans processes and session files; this module classifies what it saw and merges it with
//! the hook board into one row per tool for the Agents page and the pill glance. Pure logic only.

use super::board::Status;
use super::hook::Agent;

/// How long after a session file was last written its tool still counts as working, in milliseconds.
pub const WORKING_MS: i64 = 8_000;

/// A coding-agent CLI the notch watches. The order is the order of the rows on the Agents page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tool {
    /// Claude Code (`claude.exe`).
    Claude,
    /// Codex CLI (`codex.exe`).
    Codex,
    /// Antigravity CLI (`agy.exe`).
    Agy,
    /// Oh My Pi (`omp.exe`).
    Omp,
}

impl Tool {
    /// Every tool, in row order.
    pub const ALL: [Self; 4] = [Self::Claude, Self::Codex, Self::Agy, Self::Omp];

    /// Stable lowercase key: `claude`, `codex`, `agy`, `omp`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
            Self::Omp => "omp",
        }
    }

    /// The product name shown in the notch.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Agy => "Antigravity",
            Self::Omp => "Oh My Pi",
        }
    }

    /// The tool whose hooks the board receives, if it has hooks.
    #[must_use]
    pub const fn from_agent(agent: Agent) -> Self {
        match agent {
            Agent::Claude => Self::Claude,
            Agent::Codex => Self::Codex,
        }
    }
}

/// What the app saw of one tool in its last scan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Running processes of the tool's CLI.
    pub processes: u32,
    /// Unix milliseconds of the newest session file write, if any session file exists.
    pub last_write_ms: Option<i64>,
    /// Project (last folder of the working directory) of the newest session; empty when unknown.
    pub project: String,
}

/// What a row of the Agents page says about one tool. Later variants are more urgent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Activity {
    /// No process of the tool runs.
    NotRunning,
    /// The tool runs and none of its sessions is busy.
    Idle,
    /// A turn finished a moment ago.
    Done,
    /// A turn is running.
    Working,
    /// A permission request or question waits for an answer.
    NeedsAttention,
}

impl Activity {
    /// The board status the pill glance uses for this activity.
    #[must_use]
    pub const fn status(self) -> Status {
        match self {
            Self::NotRunning | Self::Idle => Status::Idle,
            Self::Done => Status::Done,
            Self::Working => Status::Working,
            Self::NeedsAttention => Status::NeedsAttention,
        }
    }
}

/// One row of the Agents page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The tool of the row.
    pub tool: Tool,
    /// What it does now.
    pub activity: Activity,
    /// Running processes of its CLI.
    pub processes: u32,
    /// Sessions that are not idle (from the hook board, or 1 while its session file is being written).
    pub active: usize,
    /// Project of the most relevant session; empty when unknown.
    pub project: String,
    /// Whether this is the tool used most recently of all running tools.
    pub current: bool,
}

/// What the hook board knows about the sessions of one agent: see `Board::summary`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HookSummary {
    /// Most urgent status of the agent's sessions; `None` when the board has no session of it.
    pub status: Option<Status>,
    /// Sessions that are not idle.
    pub active: usize,
    /// Project of the most recently seen session; empty when unknown.
    pub project: String,
    /// How long ago the agent's newest session last sent anything, in milliseconds.
    pub last_seen_age_ms: Option<i64>,
}

/// The tool a process image path belongs to, by file name (case-insensitive). The Claude desktop app is also
/// `claude.exe`; its install folders (`AnthropicClaude`, `WindowsApps`) do not count as Claude Code.
#[must_use]
pub fn classify(image_path: &str) -> Option<Tool> {
    let lower = image_path.to_ascii_lowercase();
    let name = lower.rsplit(['\\', '/']).next().unwrap_or_default();
    match name {
        "claude.exe"
            if !lower.contains("\\anthropicclaude\\") && !lower.contains("\\windowsapps\\") =>
        {
            Some(Tool::Claude)
        }
        "codex.exe" => Some(Tool::Codex),
        "agy.exe" => Some(Tool::Agy),
        "omp.exe" => Some(Tool::Omp),
        _ => None,
    }
}

/// Whether `pid` descends from `ancestor` through `parents` (pid → parent pid), e.g. a `codex.exe` V-Notch started
/// through `node.exe`. The walk stops after a few hops, so a parent pid reused by another process cannot loop.
#[must_use]
pub fn descends_from(parents: &std::collections::HashMap<u32, u32>, pid: u32, ancestor: u32) -> bool {
    let mut current = pid;
    for _ in 0..8 {
        match parents.get(&current) {
            Some(&parent) if parent == ancestor => return true,
            Some(&parent) if parent != 0 && parent != current => current = parent,
            _ => return false,
        }
    }
    false
}

/// The project (last folder of the `cwd` field) of a session file, from its text. `head` is the start of the file and
/// `tail` its end; each tool keeps the working directory in a different place.
#[must_use]
pub fn project_from(tool: Tool, head: &str, tail: &str) -> String {
    // Raw text scan, not a JSON parse per line: a Codex `session_meta` line is longer than the head we read.
    let cwd = match tool {
        Tool::Claude => cwds(tail).last().or_else(|| cwds(head).last()),
        Tool::Codex | Tool::Omp => cwds(head).next(),
        Tool::Agy => None,
    };
    cwd.map_or_else(String::new, |c| super::hook::project_name(&c))
}

/// Every complete `"cwd":"..."` string value in `text`, in order; a value cut at the end of the text is skipped.
fn cwds(text: &str) -> impl DoubleEndedIterator<Item = String> + '_ {
    const KEY: &str = "\"cwd\":";
    text.match_indices(KEY)
        .filter_map(|(i, _)| {
            let rest = text[i + KEY.len()..].trim_start();
            let mut de = serde_json::Deserializer::from_str(rest);
            serde::Deserialize::deserialize(&mut de).ok()
        })
        .filter(|c: &String| !c.is_empty())
        .collect::<Vec<_>>()
        .into_iter()
}

/// The rows of the Agents page, one per tool in [`Tool::ALL`] order. `seen` is indexed like `Tool::ALL`; `hooks` gives
/// the board summary of the tools that have hooks. `now_ms` is unix milliseconds, the clock of `Seen::last_write_ms`.
#[must_use]
pub fn rows(seen: &[Seen; 4], hooks: impl Fn(Tool) -> HookSummary, now_ms: i64) -> Vec<Row> {
    let (mut out, ages): (Vec<Row>, Vec<Option<i64>>) = Tool::ALL
        .iter()
        .zip(seen)
        .map(|(&tool, seen)| row(tool, seen, hooks(tool), now_ms))
        .unzip();
    // `min_by_key` keeps the first of equal keys; a running tool with no known age sorts last.
    if let Some(i) = (0..out.len())
        .filter(|&i| out[i].activity != Activity::NotRunning)
        .min_by_key(|&i| ages[i].unwrap_or(i64::MAX))
    {
        out[i].current = true;
    }
    out
}

/// The activity a hook status shows; an idle hook says nothing.
const fn from_hook(status: Status) -> Option<Activity> {
    match status {
        Status::NeedsAttention => Some(Activity::NeedsAttention),
        Status::Working => Some(Activity::Working),
        Status::Done => Some(Activity::Done),
        Status::Idle => None,
    }
}

/// One row, and how long ago the tool was last active when it runs.
fn row(tool: Tool, seen: &Seen, hook: HookSummary, now_ms: i64) -> (Row, Option<i64>) {
    let hook_activity = hook.status.and_then(from_hook);
    let write_age = seen.last_write_ms.map(|t| now_ms - t);
    let file_activity = write_age
        .filter(|&a| a < WORKING_MS)
        .map(|_| Activity::Working);
    let activity = hook_activity
        .max(file_activity)
        .unwrap_or(if seen.processes > 0 {
            Activity::Idle
        } else {
            Activity::NotRunning
        });
    let active = match activity {
        Activity::NotRunning | Activity::Idle => 0,
        _ if hook.active == 0 && file_activity.is_some() => 1,
        _ => hook.active,
    };
    let age = (activity != Activity::NotRunning)
        .then(|| hook.last_seen_age_ms.into_iter().chain(write_age).min())
        .flatten();
    // A stopped tool's last session file names an old project, not what runs now.
    let running = activity != Activity::NotRunning;
    let project = Some(hook.project)
        .filter(|p| running && !p.is_empty())
        .or_else(|| running.then(|| seen.project.clone()))
        .unwrap_or_default();
    let row = Row {
        tool,
        activity,
        processes: seen.processes,
        active,
        project,
        current: false,
    };
    (row, age)
}

/// The pill glance of the rows: the most urgent status and how many sessions are not idle.
#[must_use]
pub fn glance(rows: &[Row]) -> (Status, usize) {
    let status = rows
        .iter()
        .map(|r| r.activity.status())
        .max()
        .unwrap_or(Status::Idle);
    (status, rows.iter().map(|r| r.active).sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_finds_the_clis_and_skips_the_claude_desktop_app() {
        assert_eq!(
            classify(r"C:\Users\diego\.local\bin\claude.exe"),
            Some(Tool::Claude)
        );
        assert_eq!(
            classify(r"C:\Users\d\AppData\Local\Programs\OpenAI\Codex\bin\CODEX.EXE"),
            Some(Tool::Codex)
        );
        assert_eq!(
            classify(r"C:\Users\d\AppData\Local\agy\bin\agy.exe"),
            Some(Tool::Agy)
        );
        assert_eq!(
            classify(r"C:\Users\d\AppData\Local\Tern\omp\bin\omp.exe"),
            Some(Tool::Omp)
        );
        assert_eq!(
            classify(r"C:\Users\d\AppData\Local\AnthropicClaude\app-1.0\claude.exe"),
            None
        );
        assert_eq!(
            classify(r"C:\Program Files\WindowsApps\Claude_1.0\app\claude.exe"),
            None
        );
        assert_eq!(classify(r"C:\tools\notclaude.exe"), None);
    }

    #[test]
    fn vnotch_spawned_usage_polls_do_not_count_as_running_tools() {
        let parents = std::collections::HashMap::from([(10, 100), (11, 10), (20, 42), (42, 4)]);
        assert!(descends_from(&parents, 10, 100));
        assert!(descends_from(&parents, 11, 100));
        assert!(!descends_from(&parents, 20, 100));
        assert!(!descends_from(&std::collections::HashMap::from([(5, 6), (6, 5)]), 5, 100));
    }

    #[test]
    fn project_from_reads_each_tools_session_format() {
        let omp = "{\"type\":\"title\",\"v\":1}\n{\"type\":\"session\",\"version\":3,\"cwd\":\"E:\\\\V-Notch-Next\"}\n";
        assert_eq!(project_from(Tool::Omp, omp, ""), "V-Notch-Next");
        // The session_meta line is cut by the head limit after the cwd.
        let codex = "{\"type\":\"session_meta\",\"payload\":{\"id\":\"x\",\"cwd\":\"C:\\\\work\\\\deck\",\"base_instructions\":\"lo";
        assert_eq!(project_from(Tool::Codex, codex, ""), "deck");
        let claude_tail = "ut\",\"cwd\":\"C:\\\\old\"}\n{\"type\":\"user\",\"cwd\":\"C:\\\\Users\\\\diego\\\\app\"}\n{\"type\":\"assistant\",\"cwd\":\"C:\\\\cut";
        assert_eq!(project_from(Tool::Claude, "", claude_tail), "app");
        assert_eq!(
            project_from(Tool::Claude, "{\"cwd\":\"/home/me/repo\"}", "no cwd here"),
            "repo"
        );
        assert_eq!(project_from(Tool::Agy, omp, omp), "");
    }

    fn seen(processes: u32, last_write_ms: Option<i64>, project: &str) -> Seen {
        Seen {
            processes,
            last_write_ms,
            project: project.into(),
        }
    }

    #[test]
    fn rows_merge_hooks_processes_and_writes() {
        let now = 1_000_000;
        let s = [
            seen(0, Some(now - 60_000), "a"),
            seen(1, Some(now - 60_000), "b"),
            seen(0, Some(now - 60_000), "old"),
            seen(2, Some(now - 1_000), "c"),
        ];
        let hooks = |t| match t {
            Tool::Claude => HookSummary {
                status: Some(Status::NeedsAttention),
                active: 2,
                project: "hooked".into(),
                last_seen_age_ms: Some(5_000),
            },
            _ => HookSummary::default(),
        };
        let r = rows(&s, hooks, now);
        // Hooks win with no classified process (npm Claude runs as node.exe).
        assert_eq!(
            (r[0].activity, r[0].active, r[0].project.as_str()),
            (Activity::NeedsAttention, 2, "hooked")
        );
        // A stale write with a process is idle.
        assert_eq!((r[1].activity, r[1].active), (Activity::Idle, 0));
        // A stopped tool shows no project from its old session file.
        assert_eq!(
            (r[2].activity, r[2].project.as_str()),
            (Activity::NotRunning, "")
        );
        // A fresh write is working with one active session, and the most recent tool is current.
        assert_eq!(
            (r[3].activity, r[3].active, r[3].project.as_str()),
            (Activity::Working, 1, "c")
        );
        assert_eq!(
            r.iter()
                .filter(|r| r.current)
                .map(|r| r.tool)
                .collect::<Vec<_>>(),
            [Tool::Omp]
        );
        assert_eq!(glance(&r), (Status::NeedsAttention, 3));
    }

    #[test]
    fn nothing_running_has_no_current_row_and_an_idle_glance() {
        let r = rows(&Default::default(), |_| HookSummary::default(), 0);
        assert!(
            r.iter()
                .all(|r| r.activity == Activity::NotRunning && !r.current)
        );
        assert_eq!(glance(&r), (Status::Idle, 0));
    }
}
