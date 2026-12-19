//! The AI Subscriptions settings page: C# `PanelAiUsage` (`SettingsWindow.xaml`) with
//! `SettingsWindow.AiUsage.cs` and `SettingsWindow.AiSubscriptions.cs`.
//!
//! The rows follow the panel: monitoring and its refresh, the Codex and Claude Code accounts with
//! their status lines, the appearance studio, then the connection options. Disk reads and the Codex
//! executable lookup run on a worker and are read back from a cache, so painting never waits on them.
//! The monitor belongs to the notch side and is reached through [`AiUsageSource`]. The live preview
//! cards (`AiUsageNotchView`, `AiUsageStatWidget`) are not part of this page.

#[cfg(windows)]
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use vnotch_core::ai_usage::{
    AiAccountUsage, AiUsageState, CLAUDE_SETUP_HAS_CUSTOM_ENDPOINT, CLAUDE_SETUP_HAS_SETTINGS_FILE,
    CLAUDE_SETUP_HAS_STATUS_LINE, CLAUDE_SETUP_MATCHES_BRIDGE, ClaudeBridgeSetup,
    ClaudeBridgeSetupStatus, ClaudeSetupStateInput, resolve_claude_setup_state,
};
use vnotch_core::settings::migrator::append_csv_token_if_missing;
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use vnotch_rust::sys::m05::ai_usage::{
    find_codex_executable, inspect_claude_bridge, install_claude_bridge, uninstall_claude_bridge,
};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{FILETIME, HWND, SYSTEMTIME};
#[cfg(windows)]
use windows_sys::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
#[cfg(windows)]
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
#[cfg(windows)]
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};
#[cfg(not(windows))]
use vnotch_core::error::VnCoreError;

/// Linux stand-ins for the Claude Code bridge and the Codex lookup: no bridge is written and no
/// Codex executable is found until the Linux backend exists.
#[cfg(not(windows))]
fn inspect_claude_bridge() -> ClaudeBridgeSetupStatus {
    ClaudeBridgeSetupStatus::default()
}

#[cfg(not(windows))]
fn find_codex_executable(_configured: &str) -> Option<()> {
    None
}

#[cfg(not(windows))]
fn install_claude_bridge() -> Result<ClaudeBridgeSetup, VnCoreError> {
    Err(VnCoreError::Unauthorized(
        "the Claude Code bridge is not available on this platform",
    ))
}

#[cfg(not(windows))]
fn uninstall_claude_bridge() -> Result<(), VnCoreError> {
    Err(VnCoreError::Unauthorized(
        "the Claude Code bridge is not available on this platform",
    ))
}

use super::actions::open_url;
use super::schema::{ActionCx, Button, Hint, Notice, Num, Range, Row, TextKind, Tone};
use super::tr_fmt;
use super::window::request_repaint;
use crate::agents::settings as agents_settings;
use crate::{i18n, log};

const CODEX_MANAGE_URL: &str = "https://chatgpt.com/codex/settings/usage";
const CLAUDE_MANAGE_URL: &str = "https://claude.ai/settings/usage";
const GUIDE_URL: &str =
    "https://github.com/pendiego/V-Notch-Next/blob/main/docs/AI_ACCOUNT_USAGE.md";
/// How long a read of the bridge and the Codex executable is reused before the page reads again.
const PROBE_TTL: Duration = Duration::from_secs(2);
/// Seconds from 1601-01-01, the `FILETIME` epoch, to 1970-01-01.
#[cfg(windows)]
const FILETIME_UNIX_OFFSET_SEC: i64 = 11_644_473_600;
/// `FILETIME` ticks (100 ns each) per second.
#[cfg(windows)]
const FILETIME_TICKS_PER_SEC: i64 = 10_000_000;
/// Capacity, in UTF-16 units, of the path the Codex file dialog writes.
#[cfg(windows)]
const PICK_BUFFER_UNITS: usize = 4096;

/// The notch-side AI usage monitor as this page reads it. The notch slice implements it over its
/// monitor and installs it with [`set_source`] at startup. Without it the page shows the states its
/// gates imply, and Refresh does nothing.
pub trait AiUsageSource: Send + Sync {
    /// The monitor's Codex state, as C# `AiAccountUsageMonitor.Shared.Codex`.
    fn codex(&self) -> AiAccountUsage;
    /// The monitor's Claude state, as C# `AiAccountUsageMonitor.Shared.Claude`.
    fn claude(&self) -> AiAccountUsage;
    /// Polls the enabled providers and waits for the result, as C# `RefreshAsync(forceCodex)`.
    ///
    /// # Errors
    ///
    /// Returns a message when the poll failed.
    fn refresh(&self, force_codex: bool) -> Result<(), String>;
}

static SOURCE: OnceLock<Arc<dyn AiUsageSource>> = OnceLock::new();

/// Installs the monitor the page reads states from and refreshes through. Only the first call has
/// an effect. The notch calls this when it starts the monitor.
pub fn set_source(source: Arc<dyn AiUsageSource>) {
    let _ = SOURCE.set(source);
}

/// The message under the Claude Code rows after a connect or a disconnect.
static FEEDBACK: Mutex<Option<Notice>> = Mutex::new(None);
/// Whether a forced refresh is running. The Refresh button shows it and is inert meanwhile.
static REFRESHING: AtomicBool = AtomicBool::new(false);
/// What the account rows read off the UI thread.
static PROBE: Mutex<Probe> = Mutex::new(Probe {
    wanted: String::new(),
    codex: None,
    claude: None,
    read_at: None,
    busy: false,
});

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The bridge setup and the Codex lookup, as of `read_at`.
#[derive(Clone)]
struct Probe {
    /// The Codex executable setting the page last showed. A different one triggers a new lookup.
    wanted: String,
    /// The setting the lookup ran for, and whether an executable was found.
    codex: Option<(String, bool)>,
    /// `~/.claude/settings.json` as the Claude Code bridge sees it.
    claude: Option<ClaudeBridgeSetupStatus>,
    /// When the last read finished.
    read_at: Option<Instant>,
    /// Whether a read is running.
    busy: bool,
}

impl Probe {
    /// Whether the lookup for `path` found an executable; `None` while it has not run for `path`.
    fn codex_found(&self, path: &str) -> Option<bool> {
        self.codex
            .as_ref()
            .filter(|(probed, _)| probed.as_str() == path)
            .map(|(_, found)| *found)
    }
}

/// The probe for `settings`, with a background read started when it is stale. Never blocks.
fn probe_for(settings: &NotchSettings) -> Probe {
    let mut state = lock(&PROBE);
    if state.wanted != settings.codex_usage_executable {
        state.wanted.clone_from(&settings.codex_usage_executable);
    }
    let outdated = state.read_at.is_none_or(|at| at.elapsed() >= PROBE_TTL)
        || state
            .codex
            .as_ref()
            .is_none_or(|(probed, _)| probed != &settings.codex_usage_executable);
    if outdated && !state.busy {
        state.busy = true;
        let path = settings.codex_usage_executable.clone();
        drop(state);
        spawn_read(path);
        return lock(&PROBE).clone();
    }
    state.clone()
}

/// Reads the Claude Code bridge and the Codex lookup on a worker, then repaints when the page would
/// show something different.
fn spawn_read(path: String) {
    std::thread::spawn(move || {
        let claude = inspect_claude_bridge();
        let found = find_codex_executable(&path).is_some();
        let mut state = lock(&PROBE);
        let before = (state.codex.clone(), state.claude);
        state.codex = Some((path, found));
        state.claude = Some(claude);
        state.read_at = Some(Instant::now());
        state.busy = false;
        // The page may have asked about another executable while this read ran; it must ask again.
        let repaint = before != (state.codex.clone(), state.claude)
            || state
                .codex
                .as_ref()
                .is_some_and(|(probed, _)| probed != &state.wanted);
        drop(state);
        if repaint {
            request_repaint();
        }
    });
}

/// Forces the next paint to read the bridge and the Codex executable again.
fn invalidate_probe() {
    lock(&PROBE).read_at = None;
}

fn set_feedback(key: &'static str) {
    *lock(&FEEDBACK) = Some(Notice::new(i18n::tr(key), Tone::Muted));
}

fn bridge_feedback(_settings: &NotchSettings) -> Option<Notice> {
    lock(&FEEDBACK).clone()
}

/// What gates a provider's usage before the monitor reports, as C# `ResolveInitialState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    /// Monitoring or the provider is switched off.
    Off,
    /// The provider is tracked, but online access is blocked.
    Blocked,
    /// The monitor reads the provider.
    Open,
}

impl Gate {
    /// The state a provider starts in behind this gate.
    const fn state(self) -> AiUsageState {
        match self {
            Self::Off => AiUsageState::Disabled,
            Self::Blocked => AiUsageState::PrivacyBlocked,
            Self::Open => AiUsageState::Loading,
        }
    }
}

/// Codex also needs online access, which local-only mode and the online switch take away.
fn codex_gate(settings: &NotchSettings) -> Gate {
    if !settings.enable_ai_usage_monitoring || !settings.track_codex_usage {
        Gate::Off
    } else if settings.enable_local_only_mode || !settings.allow_online_ai {
        Gate::Blocked
    } else {
        Gate::Open
    }
}

/// Claude Code reads a local bridge, so online access never blocks it.
fn claude_gate(settings: &NotchSettings) -> Gate {
    if settings.enable_ai_usage_monitoring && settings.track_claude_usage {
        Gate::Open
    } else {
        Gate::Off
    }
}

/// The monitor only polls what both the edited and the saved settings allow, so before Apply it still reports the
/// saved gate (`Disabled`, `PrivacyBlocked`). The page shows the edited gate then, not a state the toggle contradicts.
fn follow_edit(reported: AiAccountUsage, gate: Gate) -> AiAccountUsage {
    let held_back = matches!(
        reported.state,
        AiUsageState::Disabled | AiUsageState::PrivacyBlocked
    );
    if held_back && reported.state != gate.state() {
        AiAccountUsage::with_state(&reported.provider, gate.state())
    } else {
        reported
    }
}

/// The Codex state the page shows: the monitor's, or the state its gate implies before it reports.
fn codex_usage(settings: &NotchSettings) -> AiAccountUsage {
    let gate = codex_gate(settings);
    SOURCE.get().map_or_else(
        || AiAccountUsage::with_state("Codex", gate.state()),
        |source| follow_edit(source.codex(), gate),
    )
}

/// The Claude Code state the page shows: the monitor's, or the state its gate implies before it
/// reports.
fn claude_usage(settings: &NotchSettings) -> AiAccountUsage {
    let gate = claude_gate(settings);
    SOURCE.get().map_or_else(
        || AiAccountUsage::with_state("Claude", gate.state()),
        |source| follow_edit(source.claude(), gate),
    )
}

/// What a provider's status line says, before it is translated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    /// The signed-in account: label, plan and update time.
    Account,
    /// A Codex executable was found.
    Detected,
    /// No Codex executable was found.
    Missing,
    /// A translation key.
    Key(&'static str),
}

/// The translation key of a state's status text (C# `"aiUsage.state." + State`).
const fn state_key(state: AiUsageState) -> &'static str {
    match state {
        AiUsageState::Disabled => "aiUsage.state.Disabled",
        AiUsageState::PrivacyBlocked => "aiUsage.state.PrivacyBlocked",
        AiUsageState::Loading => "aiUsage.state.Loading",
        // A ready state shows the account line. This is only its fallback without account text.
        AiUsageState::Ready => "aiUsage.statusConnected",
        AiUsageState::NotInstalled => "aiUsage.state.NotInstalled",
        AiUsageState::SignedOut => "aiUsage.state.SignedOut",
        AiUsageState::Unsupported => "aiUsage.state.Unsupported",
        AiUsageState::Waiting => "aiUsage.state.Waiting",
        AiUsageState::NoQuota => "aiUsage.state.NoQuota",
        AiUsageState::Unavailable => "aiUsage.state.Unavailable",
    }
}

/// The Codex status line (C# `PresentAiUsageConnections`). `found` is `None` while the lookup has
/// not run for the current setting; the line then waits instead of guessing.
fn codex_line(state: AiUsageState, found: Option<bool>) -> Option<Line> {
    match state {
        AiUsageState::Ready => Some(Line::Account),
        AiUsageState::NotInstalled => found.map(|present| {
            if present {
                Line::Detected
            } else {
                Line::Missing
            }
        }),
        other => Some(Line::Key(state_key(other))),
    }
}

/// The Claude Code status line (C# `AiUsageClaudeStatus` with `ResolveStatusDisplay`). A waiting or
/// failed state is explained by the bridge setup, which is `None` until it has been read.
fn claude_line(state: AiUsageState, setup: Option<ClaudeBridgeSetupStatus>) -> Option<Line> {
    match state {
        AiUsageState::Ready => Some(Line::Account),
        AiUsageState::Disabled | AiUsageState::Loading | AiUsageState::PrivacyBlocked => {
            Some(Line::Key(state_key(state)))
        }
        _ => {
            let setup = setup?;
            let input = ClaudeSetupStateInput {
                usage_state: state as i32,
                flags: setup_flags(setup),
            };
            let (_, prompt) = resolve_claude_setup_state(input);
            Some(Line::Key(prompt_key(prompt).unwrap_or(state_key(state))))
        }
    }
}

/// The key `ResolveStatusDisplay` shows for a prompt mode of `ResolveClaudeSetupState`.
fn prompt_key(mode: i32) -> Option<&'static str> {
    match mode {
        1 => Some("aiUsage.claudeNotConnected"),
        2 => Some("aiUsage.claudeCustomEndpoint"),
        3 => Some("aiUsage.claudeExistingStatusLine"),
        _ => None,
    }
}

/// The `CLAUDE_SETUP_*` bits of a bridge setup status.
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

/// The text of a status line.
fn line_text(line: Line, usage: &AiAccountUsage) -> String {
    match line {
        Line::Account => account_text(usage),
        Line::Detected => i18n::tr("aiUsage.statusDetected"),
        Line::Missing => i18n::tr("aiUsage.statusMissing"),
        Line::Key("aiUsage.state.SignedOut") => tr_fmt("aiUsage.state.SignedOut", &[&usage.provider]),
        Line::Key(key) => i18n::tr(key),
    }
}

/// C# `FormatAiUsageAccountStatus`: the account label, plan and update time, or "Connected".
fn account_text(usage: &AiAccountUsage) -> String {
    let updated = usage
        .updated_at_unix_sec
        .and_then(local_short_time)
        .map(|time| tr_fmt("aiUsage.updated", &[time.as_str()]));
    let text = join_account([
        usage.account_label.as_deref(),
        usage.plan.as_deref(),
        updated.as_deref(),
    ]);
    if text.is_empty() {
        i18n::tr("aiUsage.statusConnected")
    } else {
        text
    }
}

/// The parts that are not blank, joined with " · ".
fn join_account(parts: [Option<&str>; 3]) -> String {
    parts
        .into_iter()
        .flatten()
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The Codex status line under its toggle.
fn codex_hint(settings: &NotchSettings) -> String {
    let found = probe_for(settings).codex_found(&settings.codex_usage_executable);
    let usage = codex_usage(settings);
    codex_line(usage.state, found).map_or_else(String::new, |line| line_text(line, &usage))
}

/// The Claude Code status line under its toggle.
fn claude_hint(settings: &NotchSettings) -> String {
    let setup = probe_for(settings).claude;
    let usage = claude_usage(settings);
    claude_line(usage.state, setup).map_or_else(String::new, |line| line_text(line, &usage))
}

fn monitoring(settings: &NotchSettings) -> bool {
    settings.enable_ai_usage_monitoring
}

/// Refresh needs monitoring and a tracked provider. While one runs the button stays listed and
/// reads "Loading"; `refresh_limits` ignores the press, so a second poll is never started.
fn can_refresh(settings: &NotchSettings) -> bool {
    monitoring(settings)
        && (settings.track_codex_usage
            || settings.track_claude_usage
            || settings.track_opencode_go_usage
            || settings.track_copilot_usage)
}

fn custom_palette(settings: &NotchSettings) -> bool {
    !settings.ai_usage_status_colors
}

fn antigravity_tracked(settings: &NotchSettings) -> bool {
    settings.track_antigravity_usage
}

/// The folded pill draws rings only while monitoring is on (`PillModel::ai_pill_on`).
fn pill_rings_on(settings: &NotchSettings) -> bool {
    settings.pill_show_ai && settings.enable_ai_usage_monitoring
}

/// Claude Code's bridge is the one in `settings.json` (C# `MatchesBridgeCommand`). False while the
/// setup is unknown.
fn claude_connected(settings: &NotchSettings) -> bool {
    probe_for(settings)
        .claude
        .is_some_and(|setup| setup.matches_bridge_command)
}

/// The bridge setup is known and the bridge is not connected (C# `AiUsageClaudeConnectButton`).
fn claude_disconnected(settings: &NotchSettings) -> bool {
    probe_for(settings)
        .claude
        .is_some_and(|setup| !setup.matches_bridge_command)
}

fn refresh_caption(_settings: &NotchSettings) -> String {
    let key = if REFRESHING.load(Ordering::Acquire) {
        "aiUsage.state.Loading"
    } else {
        "aiUsage.refresh"
    };
    i18n::tr(key)
}

/// A caption made of the provider name, " · " and the translated `key`, as the C# buttons read.
fn provider_caption(provider: &str, key: &str) -> String {
    format!("{provider} · {}", i18n::tr(key))
}

fn codex_auto_caption(_settings: &NotchSettings) -> String {
    provider_caption("Codex", "translation.autoDetect")
}

fn codex_manage_caption(_settings: &NotchSettings) -> String {
    provider_caption("Codex", "aiUsage.manage")
}

fn claude_manage_caption(_settings: &NotchSettings) -> String {
    provider_caption("Claude", "aiUsage.manage")
}

/// C# `AiUsageOption_Changed`: turning monitoring on lists the AI tab among the visible tabs.
fn set_monitoring(settings: &mut NotchSettings, on: bool) {
    settings.enable_ai_usage_monitoring = on;
    if on {
        settings.visible_nav_tabs =
            append_csv_token_if_missing(&settings.visible_nav_tabs, "AiUsage");
    }
}

/// C# `RefreshAsync(forceCodex: true)` on a worker. The button stays inert until it ends.
fn refresh_limits(_cx: &mut ActionCx<'_>) -> Option<Notice> {
    let source = Arc::clone(SOURCE.get()?);
    if REFRESHING.swap(true, Ordering::AcqRel) {
        return None;
    }
    // A failure shown by an earlier press (offline) must not outlive a press that succeeds.
    *lock(&FEEDBACK) = None;
    std::thread::spawn(move || {
        if let Err(e) = source.refresh(true) {
            log::error(
                "AI-USAGE-REFRESH",
                &format!("Failed to refresh AI usage: {e}"),
            );
            *lock(&FEEDBACK) = Some(Notice::new(tr_fmt("error.unexpected", &[&e]), Tone::Error));
        }
        REFRESHING.store(false, Ordering::Release);
        request_repaint();
    });
    None
}

/// C# `AiUsageCodexBrowse_Click`: the executable the user picks replaces the setting.
fn browse_codex(cx: &mut ActionCx<'_>) -> Option<Notice> {
    if let Some(path) = pick_codex_executable(cx.hwnd) {
        cx.draft.codex_usage_executable = path;
    }
    None
}

/// C# `AiUsageCodexAuto_Click`: an empty setting lets the lookup find Codex by itself.
fn detect_codex(cx: &mut ActionCx<'_>) -> Option<Notice> {
    cx.draft.codex_usage_executable.clear();
    None
}

fn open_codex_manage(_cx: &mut ActionCx<'_>) -> Option<Notice> {
    open_url(CODEX_MANAGE_URL);
    None
}

fn open_claude_manage(_cx: &mut ActionCx<'_>) -> Option<Notice> {
    open_url(CLAUDE_MANAGE_URL);
    None
}

fn open_guide(_cx: &mut ActionCx<'_>) -> Option<Notice> {
    open_url(GUIDE_URL);
    None
}

/// C# `AiUsageClaudeConnect_Click`: writes the bridge into `settings.json` on a worker.
fn connect_claude(_cx: &mut ActionCx<'_>) -> Option<Notice> {
    spawn_bridge_change(install_bridge);
    None
}

/// C# `AiUsageClaudeRemove_Click`: removes the bridge from `settings.json` on a worker.
fn disconnect_claude(_cx: &mut ActionCx<'_>) -> Option<Notice> {
    spawn_bridge_change(uninstall_bridge);
    None
}

/// Writes the coding-agent hooks and reports the outcome under the button.
#[allow(clippy::unnecessary_wraps, reason = "ActionFn returns an Option")]
fn install_agent_hooks(_cx: &mut ActionCx<'_>) -> Option<Notice> {
    Some(agent_notice(agents_settings::install(), "agents.installed"))
}

/// Deletes the coding-agent hooks this app wrote and reports the outcome under the button.
#[allow(clippy::unnecessary_wraps, reason = "ActionFn returns an Option")]
fn remove_agent_hooks(_cx: &mut ActionCx<'_>) -> Option<Notice> {
    Some(agent_notice(agents_settings::remove(), "agents.removed"))
}

fn agent_notice(result: Result<(), String>, done_key: &str) -> Notice {
    match result {
        Ok(()) => Notice::new(i18n::tr(done_key), Tone::Success),
        Err(e) => Notice::new(tr_fmt("agents.failed", &[&e]), Tone::Error),
    }
}

/// Installs the bridge and returns the message to show.
fn install_bridge() -> &'static str {
    match install_claude_bridge() {
        Ok(setup) => install_key(setup),
        Err(e) => {
            log::error(
                "AI-USAGE",
                &format!("Claude Code bridge install failed: {e}"),
            );
            "aiUsage.error"
        }
    }
}

/// The message after an install: a custom status line was kept, or the bridge is connected.
const fn install_key(setup: ClaudeBridgeSetup) -> &'static str {
    match setup {
        ClaudeBridgeSetup::ExistingStatusLine => "aiUsage.setupConflict",
        ClaudeBridgeSetup::Chained => "aiUsage.setupChained",
        ClaudeBridgeSetup::Installed | ClaudeBridgeSetup::AlreadyInstalled => "aiUsage.setupDone",
    }
}

/// Removes the bridge and returns the message to show.
fn uninstall_bridge() -> &'static str {
    match uninstall_claude_bridge() {
        Ok(()) => "aiUsage.removed",
        Err(e) => {
            log::error(
                "AI-USAGE",
                &format!("Claude Code bridge removal failed: {e}"),
            );
            "aiUsage.error"
        }
    }
}

/// Runs a bridge write on a worker, then shows its message and re-reads the bridge. The limits are
/// refreshed last because the poll can take a while.
fn spawn_bridge_change(change: fn() -> &'static str) {
    std::thread::spawn(move || {
        set_feedback(change());
        invalidate_probe();
        request_repaint();
        if let Some(source) = SOURCE.get()
            && let Err(e) = source.refresh(false)
        {
            log::error(
                "AI-USAGE-REFRESH",
                &format!("Failed to refresh AI usage: {e}"),
            );
        }
        request_repaint();
    });
}

/// C# `AiUsageResetAppearance_Click`: the appearance returns to the model defaults. Accounts and the
/// monitoring switches keep their values.
fn reset_appearance(cx: &mut ActionCx<'_>) -> Option<Notice> {
    let defaults = NotchSettings::default();
    cx.draft.ai_usage_show_codex = defaults.ai_usage_show_codex;
    cx.draft.ai_usage_show_claude = defaults.ai_usage_show_claude;
    cx.draft.ai_usage_show_weekly = defaults.ai_usage_show_weekly;
    cx.draft.ai_usage_show_resets = defaults.ai_usage_show_resets;
    cx.draft.ai_usage_show_plan = defaults.ai_usage_show_plan;
    cx.draft.ai_usage_show_logos = defaults.ai_usage_show_logos;
    cx.draft.ai_usage_claude_first = defaults.ai_usage_claude_first;
    cx.draft.ai_usage_compact = defaults.ai_usage_compact;
    cx.draft.ai_usage_show_used_percent = defaults.ai_usage_show_used_percent;
    cx.draft.ai_usage_status_colors = defaults.ai_usage_status_colors;
    cx.draft.ai_usage_bar_height = defaults.ai_usage_bar_height;
    cx.draft.ai_usage_codex_color = defaults.ai_usage_codex_color;
    cx.draft.ai_usage_claude_color = defaults.ai_usage_claude_color;
    None
}

/// A row holding only a button. Its caption is the button's, so the row has no label.
const fn action(button: Button) -> Row {
    Row::button("", button).hint(Hint::None)
}

/// The AI Subscriptions page rows, in C# `PanelAiUsage` order.
pub const ROWS: &[Row] = &[
    Row::toggle_with(
        "aiUsage.enable",
        |s| &mut s.enable_ai_usage_monitoring,
        Some(set_monitoring),
        None,
    )
    .hint(Hint::Key("aiUsage.hint")),
    Row::button(
        "aiUsage.preview",
        Button::new("aiUsage.refresh", refresh_limits).caption_fn(refresh_caption),
    )
    .shown(monitoring)
    .when(can_refresh)
    .child(),
    Row::section("aiUsage.connections"),
    Row::toggle("Codex", |s| &mut s.track_codex_usage)
        .hint(Hint::Dynamic(codex_hint))
        .when(monitoring)
        .child(),
    Row::toggle("Claude Code", |s| &mut s.track_claude_usage)
        .hint(Hint::Dynamic(claude_hint))
        .when(monitoring)
        .child(),
    Row::toggle("Antigravity", |s| &mut s.track_antigravity_usage)
        .hint(Hint::Key("aiUsage.antigravityHint"))
        .when(monitoring)
        .child(),
    Row::toggle("OpenCode Go", |s| &mut s.track_opencode_go_usage)
        .hint(Hint::Key("aiUsage.opencodeGoHint"))
        .when(monitoring)
        .child(),
    Row::toggle("GitHub Copilot", |s| &mut s.track_copilot_usage)
        .hint(Hint::Key("aiUsage.copilotHint"))
        .when(monitoring)
        .child(),
    action(Button::new("aiUsage.install", connect_claude))
        .shown(claude_disconnected)
        .child(),
    Row::status("", bridge_feedback).child(),
    Row::section("agents.section"),
    Row::note("agents.hint"),
    Row::toggle("agents.status", |s| &mut s.agents_status),
    Row::toggle("agents.ask", |s| &mut s.agents_ask),
    action(Button::new("agents.install", install_agent_hooks)),
    action(Button::new("agents.remove", remove_agent_hooks)),
    Row::section("aiUsage.customize"),
    Row::note("aiUsage.customizeHint"),
    Row::toggle("aiUsage.showCodex", |s| &mut s.ai_usage_show_codex),
    Row::toggle("aiUsage.showClaude", |s| &mut s.ai_usage_show_claude),
    Row::radio(
        "aiUsage.order",
        |s| &mut s.ai_usage_claude_first,
        "Codex → Claude",
        "Claude → Codex",
    ),
    Row::radio(
        "aiUsage.density",
        |s| &mut s.ai_usage_compact,
        "aiUsage.comfortable",
        "aiUsage.compact",
    ),
    Row::radio(
        "aiUsage.metric",
        |s| &mut s.ai_usage_show_used_percent,
        "aiUsage.remaining",
        "aiUsage.usedMetric",
    ),
    Row::radio(
        "aiUsage.antigravityGroup",
        |s| &mut s.ai_usage_antigravity_claude_group,
        "aiUsage.antigravityGemini",
        "aiUsage.antigravityClaude",
    )
    .when(antigravity_tracked)
    .child(),
    Row::section("aiUsage.pillSection"),
    Row::toggle("aiUsage.pillRings", |s| &mut s.pill_show_ai)
        .hint(Hint::Key("aiUsage.pillHint"))
        .when(monitoring)
        .why_off("aiUsage.why.monitoring"),
    Row::radio(
        "aiUsage.pillWindow",
        |s| &mut s.pill_ai_weekly,
        "aiUsage.pillSession",
        "aiUsage.pillWeekly",
    )
    .when(pill_rings_on)
    .child(),
    Row::toggle("aiUsage.pillPercent", |s| &mut s.pill_ai_percent)
        .when(pill_rings_on)
        .child(),
    Row::toggle("aiUsage.pillOverMusic", |s| &mut s.pill_ai_over_music)
        .when(pill_rings_on)
        .child(),
    Row::section("aiUsage.visibleDetails"),
    Row::toggle("aiUsage.showWeekly", |s| &mut s.ai_usage_show_weekly),
    Row::toggle("aiUsage.showResets", |s| &mut s.ai_usage_show_resets),
    Row::toggle("aiUsage.showPlan", |s| &mut s.ai_usage_show_plan),
    Row::toggle("aiUsage.showLogos", |s| &mut s.ai_usage_show_logos),
    Row::section("aiUsage.colorsAndBars"),
    Row::radio(
        "aiUsage.palette",
        |s| &mut s.ai_usage_status_colors,
        "aiUsage.customColors",
        "aiUsage.statusColors",
    ),
    Row::text("Codex", |s| &mut s.ai_usage_codex_color, TextKind::Color)
        .when(custom_palette)
        .child(),
    Row::text("Claude", |s| &mut s.ai_usage_claude_color, TextKind::Color)
        .when(custom_palette)
        .child(),
    Row::note("aiUsage.colorHint").when(custom_palette).child(),
    Row::slider(
        "aiUsage.barHeight",
        Num::Int(|s| &mut s.ai_usage_bar_height),
        Range::new(3.0, 10.0, 1.0, " px"),
    ),
    action(Button::new("aiUsage.resetAppearance", reset_appearance)),
    Row::section("Codex"),
    action(Button::new("aiUsage.browse", browse_codex)).child(),
    action(Button::new("translation.autoDetect", detect_codex).caption_fn(codex_auto_caption))
        .child(),
    action(Button::new("aiUsage.manage", open_codex_manage).caption_fn(codex_manage_caption))
        .child(),
    Row::section("Claude"),
    action(Button::new("aiUsage.remove", disconnect_claude))
        .when(claude_connected)
        .child(),
    action(Button::new("aiUsage.manage", open_claude_manage).caption_fn(claude_manage_caption))
        .child(),
    action(Button::new("aiUsage.guide", open_guide)),
];

/// Asks for a Codex executable with the C# filter, modal to `owner`. `None` when cancelled.
#[cfg(windows)]
fn pick_codex_executable(owner: HWND) -> Option<String> {
    let filter = dialog_filter(&[
        ("Codex executable", "codex.exe"),
        ("Executable files", "*.exe"),
    ]);
    let mut file = vec![0u16; PICK_BUFFER_UNITS];
    // SAFETY: `OPENFILENAMEW` is a plain C struct of integers and pointers, so all zeros is valid.
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = u32::try_from(std::mem::size_of::<OPENFILENAMEW>()).unwrap_or(0);
    dialog.hwndOwner = owner;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = file.as_mut_ptr();
    dialog.nMaxFile = u32::try_from(file.len()).unwrap_or(0);
    dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    // SAFETY: `dialog` names the owner window, the NUL-terminated filter and the writable `file`
    // buffer; all of them outlive the modal call, which writes at most `nMaxFile` units.
    if unsafe { GetOpenFileNameW(&raw mut dialog) } == 0 {
        return None;
    }
    let len = file
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(file.len());
    file.get(..len).map(String::from_utf16_lossy)
}

/// Linux build: the Codex executable dialog is unavailable, so no path is picked.
#[cfg(not(windows))]
fn pick_codex_executable(_owner: super::HWND) -> Option<String> {
    None
}

/// The `lpstrFilter` of a common file dialog: each `(description, pattern)` as two NUL-terminated
/// strings, the list closed by one more NUL.
#[cfg(windows)]
fn dialog_filter(entries: &[(&str, &str)]) -> Vec<u16> {
    let mut filter = Vec::new();
    for (description, pattern) in entries {
        filter.extend(description.encode_utf16());
        filter.push(0);
        filter.extend(pattern.encode_utf16());
        filter.push(0);
    }
    filter.push(0);
    filter
}

/// `text` as a NUL-terminated UTF-16 string.
#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
const fn zero_time() -> SYSTEMTIME {
    SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    }
}

/// The local time of `unix_sec` in the app culture's short format, as C# `ToLocalTime().ToString("t")`.
#[cfg(windows)]
fn local_short_time(unix_sec: i64) -> Option<String> {
    let local = local_system_time(unix_sec)?;
    short_time_text(&local)
}

#[cfg(not(windows))]
fn local_short_time(unix_sec: i64) -> Option<String> {
    let text = crate::local_time::short_time(unix_sec, &i18n::culture());
    (!text.is_empty()).then_some(text)
}

/// `unix_sec` as the local wall-clock `SYSTEMTIME`.
#[cfg(windows)]
fn local_system_time(unix_sec: i64) -> Option<SYSTEMTIME> {
    // FILETIME counts 100 ns ticks from 1601-01-01.
    let ticks = unix_sec
        .checked_add(FILETIME_UNIX_OFFSET_SEC)?
        .checked_mul(FILETIME_TICKS_PER_SEC)?;
    let ticks = u64::try_from(ticks).ok()?;
    let file_time = FILETIME {
        dwLowDateTime: u32::try_from(ticks & 0xFFFF_FFFF).ok()?,
        dwHighDateTime: u32::try_from(ticks >> 32).ok()?,
    };
    let mut utc = zero_time();
    let mut local = zero_time();
    // SAFETY: `file_time` is a live FILETIME and `utc` a live SYSTEMTIME that the call fills.
    if unsafe { FileTimeToSystemTime(&raw const file_time, &raw mut utc) } == 0 {
        return None;
    }
    // SAFETY: a null zone selects the local time zone; `utc` is read and `local` is written, both
    // live for the call.
    let converted =
        unsafe { SystemTimeToTzSpecificLocalTime(ptr::null(), &raw const utc, &raw mut local) };
    (converted != 0).then_some(local)
}

/// `local` in the app culture's short time format, without seconds.
#[cfg(windows)]
fn short_time_text(local: &SYSTEMTIME) -> Option<String> {
    let culture = wide(&i18n::culture());
    let mut buffer = [0u16; 64];
    // SAFETY: `culture` is NUL-terminated, `local` is a live SYSTEMTIME, and `buffer` is passed with
    // its exact length; a null format selects the culture's short time pattern.
    let written = unsafe {
        GetTimeFormatEx(
            culture.as_ptr(),
            TIME_NOSECONDS,
            local,
            ptr::null(),
            buffer.as_mut_ptr(),
            64,
        )
    };
    // `written` counts the terminating NUL.
    let len = usize::try_from(written).ok()?.checked_sub(1)?;
    buffer.get(..len).map(String::from_utf16_lossy)
}

/// The `#RRGGBB` colour `input` names, trimmed and uppercased, or `None` when it names none. This is
/// the rule of C# `AiUsageColor_Blur` and `NormalizeAiUsageColor`.
#[must_use]
pub(super) fn normalize_hex_color(input: &str) -> Option<String> {
    let text = input.trim();
    let digits = text.strip_prefix('#')?;
    (digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| text.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_BRIDGE: ClaudeBridgeSetupStatus = ClaudeBridgeSetupStatus {
        has_settings_file: false,
        has_status_line: false,
        matches_bridge_command: false,
        has_custom_api_endpoint: false,
    };
    /// The V-Notch bridge is the status line.
    const CONNECTED: ClaudeBridgeSetupStatus = ClaudeBridgeSetupStatus {
        has_settings_file: true,
        has_status_line: true,
        matches_bridge_command: true,
        ..NO_BRIDGE
    };
    /// A status line that is not the bridge.
    const EXISTING_LINE: ClaudeBridgeSetupStatus = ClaudeBridgeSetupStatus {
        has_settings_file: true,
        has_status_line: true,
        ..NO_BRIDGE
    };
    /// The bridge is in place next to an API key, token or proxy.
    const CUSTOM_ENDPOINT: ClaudeBridgeSetupStatus = ClaudeBridgeSetupStatus {
        has_custom_api_endpoint: true,
        ..CONNECTED
    };

    #[test]
    fn hex_colours_are_trimmed_and_uppercased() {
        assert_eq!(normalize_hex_color("#00d491").as_deref(), Some("#00D491"));
        assert_eq!(
            normalize_hex_color("  #d97757 ").as_deref(),
            Some("#D97757")
        );
    }

    #[test]
    fn hex_colours_need_a_hash_and_six_hex_digits() {
        for rejected in [
            "00D491", "#00D49", "#00D4910", "#00D49G", "#00D 91", "#ÄBCDEF", "",
        ] {
            assert_eq!(normalize_hex_color(rejected), None, "{rejected:?}");
        }
    }

    #[test]
    fn gates_start_a_provider_off_blocked_or_loading() {
        let mut settings = NotchSettings::default();
        assert_eq!(codex_gate(&settings).state(), AiUsageState::Disabled);
        settings.enable_ai_usage_monitoring = true;
        assert_eq!(codex_gate(&settings).state(), AiUsageState::Loading);
        assert_eq!(claude_gate(&settings).state(), AiUsageState::Loading);
        settings.allow_online_ai = false;
        assert_eq!(codex_gate(&settings).state(), AiUsageState::PrivacyBlocked);
        assert_eq!(claude_gate(&settings).state(), AiUsageState::Loading);
        settings.allow_online_ai = true;
        settings.enable_local_only_mode = true;
        assert_eq!(codex_gate(&settings).state(), AiUsageState::PrivacyBlocked);
        settings.track_codex_usage = false;
        assert_eq!(codex_gate(&settings).state(), AiUsageState::Disabled);
        settings.track_claude_usage = false;
        assert_eq!(claude_gate(&settings).state(), AiUsageState::Disabled);
    }

    #[test]
    fn codex_line_names_the_install_only_when_it_is_known() {
        assert_eq!(codex_line(AiUsageState::Ready, None), Some(Line::Account));
        assert_eq!(
            codex_line(AiUsageState::NotInstalled, Some(true)),
            Some(Line::Detected)
        );
        assert_eq!(
            codex_line(AiUsageState::NotInstalled, Some(false)),
            Some(Line::Missing)
        );
        assert_eq!(codex_line(AiUsageState::NotInstalled, None), None);
        assert_eq!(
            codex_line(AiUsageState::Loading, Some(false)),
            Some(Line::Key("aiUsage.state.Loading"))
        );
    }

    #[test]
    fn claude_line_reads_the_state_before_the_bridge() {
        assert_eq!(claude_line(AiUsageState::Ready, None), Some(Line::Account));
        assert_eq!(
            claude_line(AiUsageState::Loading, None),
            Some(Line::Key("aiUsage.state.Loading"))
        );
        assert_eq!(claude_line(AiUsageState::Waiting, None), None);
    }

    #[test]
    fn claude_line_explains_a_waiting_bridge_by_its_setup() {
        assert_eq!(
            claude_line(AiUsageState::Waiting, Some(CONNECTED)),
            Some(Line::Key("aiUsage.state.Waiting"))
        );
        assert_eq!(
            claude_line(AiUsageState::Waiting, Some(NO_BRIDGE)),
            Some(Line::Key("aiUsage.claudeNotConnected"))
        );
        assert_eq!(
            claude_line(AiUsageState::Waiting, Some(EXISTING_LINE)),
            Some(Line::Key("aiUsage.claudeExistingStatusLine"))
        );
        assert_eq!(
            claude_line(AiUsageState::Unavailable, Some(NO_BRIDGE)),
            Some(Line::Key("aiUsage.state.Unavailable"))
        );
    }

    #[test]
    fn claude_line_reports_a_custom_endpoint_before_the_bridge() {
        assert_eq!(
            claude_line(AiUsageState::Waiting, Some(CUSTOM_ENDPOINT)),
            Some(Line::Key("aiUsage.claudeCustomEndpoint"))
        );
    }

    #[test]
    fn account_line_skips_blank_parts() {
        assert_eq!(
            join_account([Some("me@example.com"), Some("plus"), Some("Updated 10:00")]),
            "me@example.com · plus · Updated 10:00"
        );
        assert_eq!(
            join_account([Some("  "), None, Some("Updated 10:00")]),
            "Updated 10:00"
        );
        assert_eq!(join_account([None, Some(""), None]), "");
    }

    #[test]
    fn bridge_install_reports_a_kept_status_line() {
        assert_eq!(
            install_key(ClaudeBridgeSetup::Installed),
            "aiUsage.setupDone"
        );
        assert_eq!(
            install_key(ClaudeBridgeSetup::AlreadyInstalled),
            "aiUsage.setupDone"
        );
        assert_eq!(
            install_key(ClaudeBridgeSetup::ExistingStatusLine),
            "aiUsage.setupConflict"
        );
        assert_eq!(
            install_key(ClaudeBridgeSetup::Chained),
            "aiUsage.setupChained"
        );
    }

    #[cfg(windows)]
    #[test]
    fn dialog_filter_closes_each_entry_and_the_list() {
        assert_eq!(
            dialog_filter(&[("Codex executable", "codex.exe")]),
            "Codex executable\0codex.exe\0\0"
                .encode_utf16()
                .collect::<Vec<u16>>()
        );
    }

    #[test]
    fn probe_detects_only_the_executable_it_looked_for() {
        let probe = Probe {
            wanted: String::from(r"C:\tools\codex.exe"),
            codex: Some((String::from(r"C:\tools\codex.exe"), true)),
            claude: None,
            read_at: None,
            busy: false,
        };
        assert_eq!(probe.codex_found(r"C:\tools\codex.exe"), Some(true));
        assert_eq!(probe.codex_found(r"C:\other\codex.exe"), None);
    }

    #[test]
    fn the_page_shows_the_edited_gate_while_the_monitor_still_holds_the_saved_one() {
        let held = |state| AiAccountUsage::with_state("Codex", state);
        // Saved off, edited on: Loading instead of a "Disabled" line under a toggle that is on.
        let shown = follow_edit(held(AiUsageState::Disabled), Gate::Open);
        assert_eq!(shown.state, AiUsageState::Loading);
        // Saved blocked, edited open.
        let shown = follow_edit(held(AiUsageState::PrivacyBlocked), Gate::Open);
        assert_eq!(shown.state, AiUsageState::Loading);
        // Edited off while the monitor still reports: the saved-off state is kept.
        let shown = follow_edit(held(AiUsageState::Disabled), Gate::Off);
        assert_eq!(shown.state, AiUsageState::Disabled);
        // A real reading is never replaced.
        let shown = follow_edit(held(AiUsageState::Ready), Gate::Open);
        assert_eq!(shown.state, AiUsageState::Ready);
        let shown = follow_edit(held(AiUsageState::NotInstalled), Gate::Open);
        assert_eq!(shown.state, AiUsageState::NotInstalled);
    }

    #[test]
    fn refresh_button_stays_listed_while_a_refresh_runs() {
        let mut settings = NotchSettings::default();
        assert!(!can_refresh(&settings), "monitoring is off by default");
        settings.enable_ai_usage_monitoring = true;
        settings.track_codex_usage = false;
        settings.track_claude_usage = false;
        assert!(!can_refresh(&settings), "no provider to poll");
        settings.track_claude_usage = true;
        REFRESHING.store(true, Ordering::Release);
        let listed = can_refresh(&settings);
        REFRESHING.store(false, Ordering::Release);
        assert!(listed, "a running refresh must not hide the button");
    }

    #[test]
    fn pill_ring_options_follow_the_toggle_and_monitoring() {
        let mut settings = NotchSettings {
            pill_show_ai: true,
            ..NotchSettings::default()
        };
        assert!(
            !pill_rings_on(&settings),
            "the pill draws no rings without monitoring"
        );
        settings.enable_ai_usage_monitoring = true;
        assert!(pill_rings_on(&settings));
        settings.pill_show_ai = false;
        assert!(!pill_rings_on(&settings));
    }
}
