//! Owner of the AI usage monitor (Codex and Claude quota windows) behind the AI page and quota banners.
//!
//! The core monitor host polls the providers on its own actor and reports each refresh as one
//! `AiUsageUpdated` event. A worker thread drains those events exactly once, composes the page model and keeps
//! the quota alerts for the notch to present. The UI thread only reads the composed model.

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use std::thread;
#[cfg(windows)]
use std::time::{Duration, Instant};

use vnotch_core::ai_usage::{
    AiAccountUsage, AiQuotaAlert, AiQuotaWindow, AiUsageState, COPILOT_PROVIDER,
    ClaudeBridgeSetupStatus,
};
#[cfg(windows)]
use vnotch_core::ai_usage::{AntigravityGroup, antigravity_usage, parse_agy_usage, parse_copilot_user};
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use vnotch_rust::sys::m05::{
    AiUsageCombinedSnapshot, AiUsageMonitorHost, AiUsageMonitorSettings, M05Event,
    inspect_claude_bridge,
};
#[cfg(windows)]
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

use crate::i18n;
#[cfg(windows)]
use crate::local_time::now_unix_sec;
#[cfg(windows)]
use crate::log;
use crate::settings_ui::AiUsageSource;
#[cfg(windows)]
use crate::wide::wide;

/// Longest worker sleep when no Claude setup check is due; monitor reports end it sooner.
#[cfg(windows)]
const IDLE_WAIT: Duration = Duration::from_secs(3600);
#[cfg(windows)]
const SETUP_INSPECT_INTERVAL: Duration = Duration::from_secs(2);
#[cfg(windows)]
const EVENT_BATCH: usize = 32;
const FIVE_HOUR_MINUTES: i32 = 300;
const WEEKLY_MINUTES: i32 = 10_080;
const FALLBACK_CODEX_RGB: [u8; 3] = [0x00, 0xD4, 0x91];
const FALLBACK_CLAUDE_RGB: [u8; 3] = [0xD9, 0x77, 0x57];
const ANTIGRAVITY_RGB: [u8; 3] = [0x4D, 0x8B, 0xFF];
const OPENCODE_GO_RGB: [u8; 3] = [0xCF, 0xCE, 0xCD];
const COPILOT_RGB: [u8; 3] = [0x89, 0x57, 0xE5];
/// How often the Antigravity CLI is asked for its usage report, and the longest one run may take.
#[cfg(windows)]
const AGY_POLL_INTERVAL: Duration = Duration::from_secs(300);
#[cfg(windows)]
const AGY_RUN_LIMIT: Duration = Duration::from_secs(40);
/// How often `gh api /copilot_internal/user` runs.
#[cfg(windows)]
const COPILOT_POLL_INTERVAL: Duration = Duration::from_secs(300);
/// Longest one `gh api /copilot_internal/user` run may take.
#[cfg(windows)]
const COPILOT_RUN_LIMIT: Duration = Duration::from_secs(15);
/// How long after the CLI exits its output may still take to arrive.
#[cfg(windows)]
const AGY_DRAIN_GRACE: Duration = Duration::from_secs(2);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Appearance settings the AI page reads, copied from [`NotchSettings`].
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per AI usage appearance setting"
)]
pub struct AiAppearance {
    /// Show the Codex pane.
    pub show_codex: bool,
    /// Show the Claude pane.
    pub show_claude: bool,
    /// Put Claude before Codex.
    pub claude_first: bool,
    /// Show the seven-day window.
    pub show_weekly: bool,
    /// Show used percentage instead of remaining.
    pub show_used: bool,
    /// Show the reset line under each window.
    pub show_resets: bool,
    /// Show the plan name next to the provider name.
    pub show_plan: bool,
    /// Show the provider logo.
    pub show_logos: bool,
    /// Bar thickness in DIPs.
    pub bar_height: f32,
    /// Bar color: the Windows accent when on, else the provider color.
    pub status_colors: bool,
    /// Codex bar color (`[r, g, b]`).
    pub codex_rgb: [u8; 3],
    /// Claude bar color (`[r, g, b]`).
    pub claude_rgb: [u8; 3],
    /// The Antigravity ring reads the Claude and GPT model group, not the Gemini one.
    pub antigravity_claude_group: bool,
    /// Antigravity ring color (`[r, g, b]`).
    pub antigravity_rgb: [u8; 3],
    /// OpenCode Go ring color (`[r, g, b]`).
    pub opencode_go_rgb: [u8; 3],
    /// GitHub Copilot ring color (`[r, g, b]`).
    pub copilot_rgb: [u8; 3],
}

/// Everything the AI page draws, composed once per monitor update.
#[derive(Debug, Clone)]
pub struct AiModel {
    /// Codex usage, or the state the monitor is in before its first poll.
    pub codex: AiAccountUsage,
    /// Claude usage, or the state the monitor is in before its first poll.
    pub claude: AiAccountUsage,
    /// Antigravity usage (read from the Antigravity CLI), or the state it is in before its first report.
    pub antigravity: AiAccountUsage,
    /// OpenCode Go usage (from OMP or the opencode.ai usage endpoint), or the state it is in before its first
    /// report.
    pub opencode_go: AiAccountUsage,
    /// GitHub Copilot usage (read through `gh`), or the state it is in before its first report.
    pub copilot: AiAccountUsage,
    /// Claude bridge state in `~/.claude/settings.json`.
    pub claude_setup: ClaudeBridgeSetupStatus,
    /// Appearance settings.
    pub appearance: AiAppearance,
}

#[cfg(windows)]
/// What the monitor is asked to track, derived from the settings.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "mirrors the settings that gate each provider"
)]
struct Policy {
    enabled: bool,
    track_codex: bool,
    track_claude: bool,
    track_antigravity: bool,
    track_opencode_go: bool,
    track_copilot: bool,
    blocked: bool,
    pause_on_saver: bool,
    codex_exe: String,
}

#[cfg(windows)]
impl Policy {
    fn from_settings(s: &NotchSettings) -> Self {
        Self {
            enabled: s.enable_ai_usage_monitoring,
            track_codex: s.track_codex_usage,
            track_claude: s.track_claude_usage,
            track_antigravity: s.track_antigravity_usage,
            track_opencode_go: s.track_opencode_go_usage,
            track_copilot: s.track_copilot_usage,
            blocked: s.enable_local_only_mode || !s.allow_online_ai,
            pause_on_saver: s.pause_refresh_on_battery_saver,
            codex_exe: s.codex_usage_executable.clone(),
        }
    }

    /// The policy the monitor may act on while the settings window previews unsaved changes: a provider is polled
    /// only when both the preview and the saved settings allow it, the online gates close as soon as either
    /// closes, and the Codex executable (which is run) is the saved one. Cancelling cannot undo a query already
    /// made, so nothing is loosened before Apply.
    fn gated(preview: &NotchSettings, committed: &NotchSettings) -> Self {
        let (p, c) = (Self::from_settings(preview), Self::from_settings(committed));
        Self {
            enabled: p.enabled && c.enabled,
            track_codex: p.track_codex && c.track_codex,
            track_claude: p.track_claude && c.track_claude,
            track_antigravity: p.track_antigravity && c.track_antigravity,
            track_opencode_go: p.track_opencode_go && c.track_opencode_go,
            track_copilot: p.track_copilot && c.track_copilot,
            blocked: p.blocked || c.blocked,
            pause_on_saver: p.pause_on_saver || c.pause_on_saver,
            codex_exe: c.codex_exe,
        }
    }

    /// Codex is polled only when it is tracked and online access is allowed.
    const fn codex_polled(&self) -> bool {
        self.enabled && self.track_codex && !self.blocked
    }

    /// Antigravity is polled only when it is tracked and online access is allowed (the CLI contacts Google).
    const fn antigravity_polled(&self) -> bool {
        self.enabled && self.track_antigravity && !self.blocked
    }

    /// Initial state of Antigravity before its first report: `Disabled` when not tracked, `PrivacyBlocked` when
    /// online access is off, else `Loading`.
    const fn antigravity_static_state(&self) -> AiUsageState {
        if !(self.enabled && self.track_antigravity) {
            AiUsageState::Disabled
        } else if self.blocked {
            AiUsageState::PrivacyBlocked
        } else {
            AiUsageState::Loading
        }
    }

    /// OpenCode Go is polled only when it is tracked and online access is allowed (OMP or the usage endpoint
    /// contacts the provider).
    const fn opencode_go_polled(&self) -> bool {
        self.enabled && self.track_opencode_go && !self.blocked
    }

    /// Initial state of OpenCode Go before its first report: `Disabled`, `PrivacyBlocked` or `Loading`.
    const fn opencode_go_static_state(&self) -> AiUsageState {
        if !(self.enabled && self.track_opencode_go) {
            AiUsageState::Disabled
        } else if self.blocked {
            AiUsageState::PrivacyBlocked
        } else {
            AiUsageState::Loading
        }
    }

    /// GitHub Copilot is polled only when it is tracked and online access is allowed (the `gh` CLI contacts GitHub).
    const fn copilot_polled(&self) -> bool {
        self.enabled && self.track_copilot && !self.blocked
    }

    /// Initial state of GitHub Copilot before its first report: `Disabled`, `PrivacyBlocked` or `Loading`.
    const fn copilot_static_state(&self) -> AiUsageState {
        if !(self.enabled && self.track_copilot) {
            AiUsageState::Disabled
        } else if self.blocked {
            AiUsageState::PrivacyBlocked
        } else {
            AiUsageState::Loading
        }
    }

    const fn claude_polled(&self) -> bool {
        self.enabled && self.track_claude
    }

    /// Initial state of Codex before its first poll: `Disabled` when not tracked, `PrivacyBlocked` when
    /// online access is off, else `Loading`.
    const fn codex_static_state(&self) -> AiUsageState {
        if !(self.enabled && self.track_codex) {
            AiUsageState::Disabled
        } else if self.blocked {
            AiUsageState::PrivacyBlocked
        } else {
            AiUsageState::Loading
        }
    }

    /// Initial state of Claude before its first poll: `Disabled` when not tracked, else `Loading`.
    const fn claude_static_state(&self) -> AiUsageState {
        if self.enabled && self.track_claude {
            AiUsageState::Loading
        } else {
            AiUsageState::Disabled
        }
    }

    fn monitor_settings(&self) -> AiUsageMonitorSettings {
        AiUsageMonitorSettings {
            enable_codex: self.codex_polled(),
            enable_claude: self.claude_polled(),
            enable_opencode_go: self.opencode_go_polled(),
            codex_exe_override: (!self.codex_exe.is_empty()).then(|| self.codex_exe.clone()),
            allow_omp: !self.blocked,
            pause_on_battery_saver: self.pause_on_saver,
        }
    }
}

impl AiAppearance {
    pub(crate) fn from_settings(s: &NotchSettings) -> Self {
        Self {
            show_codex: s.ai_usage_show_codex,
            show_claude: s.ai_usage_show_claude,
            claude_first: s.ai_usage_claude_first,
            show_weekly: s.ai_usage_show_weekly,
            show_used: s.ai_usage_show_used_percent,
            show_resets: s.ai_usage_show_resets,
            show_plan: s.ai_usage_show_plan,
            show_logos: s.ai_usage_show_logos,
            bar_height: s.ai_usage_bar_height as f32,
            status_colors: s.ai_usage_status_colors,
            codex_rgb: parse_hex_rgb(&s.ai_usage_codex_color, FALLBACK_CODEX_RGB),
            claude_rgb: parse_hex_rgb(&s.ai_usage_claude_color, FALLBACK_CLAUDE_RGB),
            antigravity_claude_group: s.ai_usage_antigravity_claude_group,
            antigravity_rgb: ANTIGRAVITY_RGB,
            opencode_go_rgb: OPENCODE_GO_RGB,
            copilot_rgb: COPILOT_RGB,
        }
    }
}

/// `#RRGGBB` or `#AARRGGBB` to RGB; `fallback` for anything else.
fn parse_hex_rgb(text: &str, fallback: [u8; 3]) -> [u8; 3] {
    let digits = text.strip_prefix('#').unwrap_or(text);
    let digits = match digits.len() {
        6 => digits,
        8 => &digits[2..],
        _ => return fallback,
    };
    let channel = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    match (channel(0), channel(2), channel(4)) {
        (Some(r), Some(g), Some(b)) => [r, g, b],
        _ => fallback,
    }
}

/// The Windows accent (DWM `AccentColor`, stored as `0xAABBGGRR`), or `None` when unset.
#[cfg(windows)]
fn windows_accent_rgb() -> Option<[u8; 3]> {
    let key = wide(r"Software\Microsoft\Windows\DWM");
    let value = wide("AccentColor");
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: the wide strings are NUL-terminated and outlive the call; `data` and `size` are a DWORD
    // out-buffer of exactly `size` bytes, as `RRF_RT_REG_DWORD` requires.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut data).cast(),
            &raw mut size,
        )
    };
    (status == 0).then(|| {
        let [r, g, b, _] = data.to_le_bytes();
        [r, g, b]
    })
}

#[cfg(not(windows))]
fn windows_accent_rgb() -> Option<[u8; 3]> {
    None
}

/// One provider's usage: the monitor's report when it polls the provider, else `fallback`.
#[cfg(windows)]
fn provider_usage(
    name: &str,
    polled: bool,
    fallback: AiUsageState,
    last: Option<AiAccountUsage>,
) -> AiAccountUsage {
    match (polled, last) {
        (true, Some(usage)) => usage,
        _ => AiAccountUsage::with_state(name, fallback),
    }
}

/// Builds the page model from the monitor's last report and the settings.
#[cfg(windows)]
fn compose(
    policy: &Policy,
    appearance: AiAppearance,
    reports: (
        Option<&AiUsageCombinedSnapshot>,
        Option<&AgyReport>,
        Option<&AiAccountUsage>,
    ),
    setup: ClaudeBridgeSetupStatus,
) -> AiModel {
    let (last, agy, copilot_last) = reports;
    let codex = provider_usage(
        "Codex",
        policy.codex_polled(),
        policy.codex_static_state(),
        last.and_then(|s| s.codex.clone()),
    );
    let claude = provider_usage(
        "Claude",
        policy.claude_polled(),
        policy.claude_static_state(),
        last.and_then(|s| s.claude.clone()),
    );
    let antigravity = match agy {
        Some(report) if policy.antigravity_polled() => antigravity_usage(
            &report.groups,
            appearance.antigravity_claude_group,
            report.reported_at_unix_sec,
        ),
        _ => AiAccountUsage::with_state("Antigravity", policy.antigravity_static_state()),
    };
    let opencode_go = provider_usage(
        "OpenCode Go",
        policy.opencode_go_polled(),
        policy.opencode_go_static_state(),
        last.and_then(|s| s.opencode_go.clone()),
    );
    let copilot = provider_usage(
        COPILOT_PROVIDER,
        policy.copilot_polled(),
        policy.copilot_static_state(),
        copilot_last.cloned(),
    );
    AiModel {
        codex,
        claude,
        antigravity,
        opencode_go,
        copilot,
        claude_setup: setup,
        appearance,
    }
}

/// The last Antigravity report and when it was read, so old data can show as stale.
#[cfg(windows)]
struct AgyReport {
    groups: Vec<AntigravityGroup>,
    reported_at_unix_sec: i64,
}

#[cfg(windows)]
struct State {
    policy: Policy,
    appearance: AiAppearance,
    last: Option<AiUsageCombinedSnapshot>,
    agy: Option<AgyReport>,
    /// The last GitHub Copilot report; `None` before the first one.
    copilot: Option<AiAccountUsage>,
    setup: ClaudeBridgeSetupStatus,
    setup_inspected_at: Instant,
}

/// State shared by the UI thread and the worker.
#[cfg(windows)]
struct Core {
    host: AiUsageMonitorHost,
    state: Mutex<State>,
    model: Mutex<Arc<AiModel>>,
    alerts: Mutex<Vec<AiQuotaAlert>>,
    refreshing: AtomicBool,
    /// The next Antigravity poll runs now instead of at its interval.
    agy_now: AtomicBool,
    /// The next GitHub Copilot poll runs now instead of at its interval.
    copilot_now: AtomicBool,
}

#[cfg(windows)]
impl Core {
    fn publish(&self, state: &State) {
        let model = compose(
            &state.policy,
            state.appearance.clone(),
            (
                state.last.as_ref(),
                state.agy.as_ref(),
                state.copilot.as_ref(),
            ),
            state.setup,
        );
        if let Ok(mut slot) = self.model.lock() {
            *slot = Arc::new(model);
        }
        crate::notch::wake();
    }

    /// The model as of the last update.
    fn current(&self) -> Arc<AiModel> {
        self.model
            .lock()
            .map_or_else(|_| Arc::new(fallback_model()), |m| Arc::clone(&m))
    }

    /// Drains the monitor's events, refreshes the Claude setup state and republishes when either changed.
    fn pump(&self) {
        let mut events = Vec::new();
        self.host.events().drain_into(&mut events, EVENT_BATCH);
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let mut changed = self.absorb(&mut state, events);
        if state.policy.claude_polled()
            && state.setup_inspected_at.elapsed() >= SETUP_INSPECT_INTERVAL
        {
            let setup = inspect_claude_bridge();
            state.setup_inspected_at = Instant::now();
            changed |= setup != state.setup;
            state.setup = setup;
        }
        if changed {
            self.publish(&state);
        }
    }

    /// How long the worker may sleep: until the next Claude setup check when one is due, else `IDLE_WAIT`.
    fn next_wait(&self) -> Duration {
        self.state.lock().map_or(IDLE_WAIT, |state| {
            if state.policy.claude_polled() {
                SETUP_INSPECT_INTERVAL.saturating_sub(state.setup_inspected_at.elapsed())
            } else {
                IDLE_WAIT
            }
        })
    }

    /// Stores each monitor report and queues its quota alerts; returns whether a report arrived.
    fn absorb(&self, state: &mut State, events: Vec<M05Event>) -> bool {
        let mut changed = false;
        for event in events {
            let M05Event::AiUsageUpdated(combined) = event else {
                continue;
            };
            if let Ok(mut pending) = self.alerts.lock() {
                pending.extend(combined.alerts.iter().cloned());
            }
            state.last = Some(combined);
            changed = true;
        }
        if changed {
            crate::notch::wake();
        }
        changed
    }
}

/// Runs the monitor's `pump` on a background thread whenever it reports or a Claude setup check falls due.
#[cfg(windows)]
fn spawn_worker(core: Arc<Core>) {
    thread::spawn(move || {
        loop {
            let _ = core.host.events().wait_non_empty(core.next_wait());
            core.pump();
        }
    });
}

/// Polls the Antigravity CLI for its usage report while Antigravity is tracked, and publishes the model after each
/// report. A failed run keeps the last good report; switching the tracking off forgets it.
#[cfg(windows)]
fn spawn_agy_worker(core: Arc<Core>) {
    thread::spawn(move || {
        let mut last_poll: Option<Instant> = None;
        loop {
            let polled = core
                .state
                .lock()
                .is_ok_and(|state| state.policy.antigravity_polled());
            if !polled {
                last_poll = None;
                if let Ok(mut state) = core.state.lock()
                    && state.agy.take().is_some()
                {
                    core.publish(&state);
                }
            } else {
                let forced = core.agy_now.swap(false, Ordering::AcqRel);
                let due = last_poll.is_none_or(|at| at.elapsed() >= AGY_POLL_INTERVAL);
                let paused = !forced
                    && core.state.lock().is_ok_and(|state| {
                        state.policy.pause_on_saver && crate::power::battery_now().is_battery_saver
                    });
                if paused {
                    // Re-check Battery Saver sooner than the full poll interval.
                    last_poll = Some(Instant::now() - AGY_POLL_INTERVAL + Duration::from_secs(60));
                } else if forced || due {
                    last_poll = Some(Instant::now());
                    let groups = run_agy_usage();
                    let reported_at = now_unix_sec();
                    if let Ok(mut state) = core.state.lock() {
                        if !groups.is_empty() || state.agy.is_none() {
                            state.agy = Some(AgyReport {
                                groups,
                                reported_at_unix_sec: reported_at,
                            });
                        }
                        core.publish(&state);
                    }
                }
            }
            thread::sleep(Duration::from_secs(5));
        }
    });
}

/// The Antigravity CLI (`agy`): the per-user install, else whatever `PATH` resolves.
#[cfg(windows)]
fn agy_executable() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|dir| std::path::Path::new(&dir).join(r"agy\bin\agy.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| "agy".into())
}

/// Waits for `child` up to `limit`; kills it and returns `None` when it runs longer.
#[cfg(windows)]
fn finished_in_time(
    child: &mut std::process::Child,
    limit: Duration,
) -> Option<std::process::ExitStatus> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if started.elapsed() < limit => {
                thread::sleep(Duration::from_millis(100));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Starts `agy -p "/usage"` with its output drained on its own thread, so a full pipe cannot stall the child and a
/// writer that outlives it (a helper the CLI left running) cannot stall the monitor.
#[cfg(windows)]
fn start_agy_usage() -> Option<(std::process::Child, std::sync::mpsc::Receiver<String>)> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let spawned = Command::new(agy_executable())
        .args(["-p", "/usage", "--print-timeout", "30s"])
        // The updater agy starts every 15 min gets its own console, which pops up a terminal window.
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let mut child = spawned
        .inspect_err(|e| log::error("AI", &format!("antigravity usage not started: {e}")))
        .ok()?;
    let (sender, receiver) = std::sync::mpsc::channel();
    let stdout = child.stdout.take();
    thread::spawn(move || {
        let mut report = String::new();
        if let Some(out) = stdout {
            let _ = out.take(64 * 1024).read_to_string(&mut report);
        }
        let _ = sender.send(report);
    });
    Some((child, receiver))
}

/// Runs the Antigravity usage report (no model call) and parses it; empty when it fails, exits with an error or
/// times out. The read gets a short grace after the exit.
#[cfg(windows)]
fn run_agy_usage() -> Vec<AntigravityGroup> {
    let Some((mut child, receiver)) = start_agy_usage() else {
        return Vec::new();
    };
    let Some(status) = finished_in_time(&mut child, AGY_RUN_LIMIT) else {
        log::error("AI", "antigravity usage timed out");
        return Vec::new();
    };
    let report = receiver.recv_timeout(AGY_DRAIN_GRACE).unwrap_or_default();
    let groups = if status.success() {
        parse_agy_usage(&report)
    } else {
        Vec::new()
    };
    if groups.is_empty() {
        log::error("AI", "antigravity usage report had no limits");
    }
    groups
}

/// Polls GitHub Copilot through the `gh` CLI while Copilot is tracked, in the same way as the Antigravity worker.
#[cfg(windows)]
fn spawn_copilot_worker(core: Arc<Core>) {
    thread::spawn(move || {
        let mut last_poll: Option<Instant> = None;
        loop {
            let polled = core
                .state
                .lock()
                .is_ok_and(|state| state.policy.copilot_polled());
            if !polled {
                last_poll = None;
                if let Ok(mut state) = core.state.lock()
                    && state.copilot.take().is_some()
                {
                    core.publish(&state);
                }
            } else {
                let forced = core.copilot_now.swap(false, Ordering::AcqRel);
                let due = last_poll.is_none_or(|at| at.elapsed() >= COPILOT_POLL_INTERVAL);
                let paused = !forced
                    && core.state.lock().is_ok_and(|state| {
                        state.policy.pause_on_saver && crate::power::battery_now().is_battery_saver
                    });
                if paused {
                    last_poll =
                        Some(Instant::now() - COPILOT_POLL_INTERVAL + Duration::from_secs(60));
                } else if forced || due {
                    last_poll = Some(Instant::now());
                    if let Some(usage) = run_copilot_usage() {
                        if let Ok(mut state) = core.state.lock() {
                            state.copilot = Some(usage);
                            core.publish(&state);
                        }
                    }
                }
            }
            thread::sleep(Duration::from_secs(5));
        }
    });
}

/// The standard per-machine GitHub CLI install, else `gh` from `PATH`.
#[cfg(windows)]
fn gh_executable() -> std::path::PathBuf {
    std::env::var_os("ProgramFiles")
        .map(|dir| std::path::Path::new(&dir).join(r"GitHub CLI\gh.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| "gh".into())
}

/// Runs `gh api /copilot_internal/user`; `None` keeps the last good report on timeout or spawn errors other than a
/// missing `gh`.
#[cfg(windows)]
fn run_copilot_usage() -> Option<AiAccountUsage> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let spawned = Command::new(gh_executable())
        .args(["api", "/copilot_internal/user"])
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => {
            log::error("AI", &format!("copilot usage not started: {e}"));
            return (e.kind() == std::io::ErrorKind::NotFound).then(|| {
                AiAccountUsage::with_state(COPILOT_PROVIDER, AiUsageState::NotInstalled)
            });
        }
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    let stdout = child.stdout.take();
    thread::spawn(move || {
        let mut report = String::new();
        if let Some(out) = stdout {
            let _ = out.take(256 * 1024).read_to_string(&mut report);
        }
        let _ = sender.send(report);
    });
    let Some(status) = finished_in_time(&mut child, COPILOT_RUN_LIMIT) else {
        log::error("AI", "copilot usage timed out");
        return None;
    };
    let report = receiver.recv_timeout(AGY_DRAIN_GRACE).unwrap_or_default();
    if status.success() {
        Some(parse_copilot_user(&report, now_unix_sec()))
    } else {
        Some(AiAccountUsage::with_state(
            COPILOT_PROVIDER,
            AiUsageState::SignedOut,
        ))
    }
}

/// Logs which providers the monitor polls.
#[cfg(windows)]
fn log_started(policy: &Policy) {
    log::info(
        "AI",
        &format!(
            "monitor started codex={} claude={} antigravity={} opencode_go={} copilot={}",
            policy.codex_polled(),
            policy.claude_polled(),
            policy.antigravity_polled(),
            policy.opencode_go_polled(),
            policy.copilot_polled()
        ),
    );
}

#[cfg(windows)]
impl AiUsageSource for Core {
    fn codex(&self) -> AiAccountUsage {
        self.current().codex.clone()
    }

    fn claude(&self) -> AiAccountUsage {
        self.current().claude.clone()
    }

    fn refresh(&self, force_codex: bool) -> Result<(), String> {
        self.host.refresh(force_codex).map_err(|e| e.to_string())?;
        self.pump();
        Ok(())
    }
}

/// The AI usage monitor as seen by the notch: composed model, quota alerts and refresh.
#[cfg(windows)]
pub struct AiUsageFeed {
    core: Arc<Core>,
}

#[cfg(windows)]
impl AiUsageFeed {
    /// Creates the monitor, applies the settings and starts the worker thread.
    #[must_use]
    pub fn start(settings: &NotchSettings) -> Self {
        let policy = Policy::from_settings(settings);
        let appearance = appearance_with_accent(AiAppearance::from_settings(settings));
        let setup = if policy.claude_polled() {
            inspect_claude_bridge()
        } else {
            ClaudeBridgeSetupStatus::default()
        };
        let state = State {
            policy: policy.clone(),
            appearance,
            last: None,
            agy: None,
            copilot: None,
            setup,
            setup_inspected_at: Instant::now(),
        };
        let core = Arc::new(Core {
            host: AiUsageMonitorHost::new(),
            model: Mutex::new(Arc::new(compose(
                &state.policy,
                state.appearance.clone(),
                (None, None, None),
                setup,
            ))),
            state: Mutex::new(state),
            alerts: Mutex::new(Vec::new()),
            refreshing: AtomicBool::new(false),
            agy_now: AtomicBool::new(false),
            copilot_now: AtomicBool::new(false),
        });
        core.host.apply_settings(policy.monitor_settings());
        spawn_worker(Arc::clone(&core));
        spawn_agy_worker(Arc::clone(&core));
        spawn_copilot_worker(Arc::clone(&core));
        log_started(&policy);
        Self { core }
    }

    /// Applies a settings change to the running monitor. `preview` is the live (possibly unsaved) settings and
    /// `committed` the saved ones: the appearance follows the preview, but what the monitor may query follows
    /// the stricter of the two, so a permission only takes effect once it is saved while a block applies at once
    /// (see [`Policy::gated`]). Without this the monitor keeps the settings it started with until a restart.
    pub fn apply_settings(&self, preview: &NotchSettings, committed: &NotchSettings) {
        let policy = Policy::gated(preview, committed);
        let appearance = appearance_with_accent(AiAppearance::from_settings(preview));
        let Ok(mut state) = self.core.state.lock() else {
            return;
        };
        let policy_changed = policy != state.policy;
        if policy.claude_polled() && !state.policy.claude_polled() {
            state.setup = inspect_claude_bridge();
            state.setup_inspected_at = Instant::now();
        }
        state.policy = policy.clone();
        state.appearance = appearance;
        self.core.publish(&state);
        drop(state);
        if policy_changed {
            self.core.host.apply_settings(policy.monitor_settings());
            log_started(&policy);
            if policy.codex_polled() || policy.claude_polled() {
                self.refresh();
            }
        }
    }

    /// The monitor as the settings page reads and refreshes it.
    #[must_use]
    pub fn usage_source(&self) -> Arc<dyn AiUsageSource> {
        Arc::clone(&self.core) as Arc<dyn AiUsageSource>
    }

    /// The composed page model as of the last monitor update.
    #[must_use]
    pub fn model(&self) -> Arc<AiModel> {
        self.core
            .model
            .lock()
            .map_or_else(|_| Arc::new(fallback_model()), |m| Arc::clone(&m))
    }

    /// Starts a forced Codex refresh on a background thread; ignored while one is running.
    pub fn refresh(&self) {
        if self.core.refreshing.swap(true, Ordering::AcqRel) {
            return;
        }
        log::info("AI", "refresh requested");
        self.core.agy_now.store(true, Ordering::Release);
        self.core.copilot_now.store(true, Ordering::Release);
        let core = Arc::clone(&self.core);
        thread::spawn(move || {
            if let Err(e) = core.host.refresh(true) {
                log::error("AI", &format!("refresh failed: {e}"));
            }
            core.refreshing.store(false, Ordering::Release);
        });
    }

    /// Takes the quota alerts raised since the last call that may still show: the provider is tracked (Codex
    /// also needs online access) and its window has not reset.
    #[must_use]
    pub fn take_alerts(&self) -> Vec<AiQuotaAlert> {
        let raised = self
            .core
            .alerts
            .lock()
            .map_or_else(|_| Vec::new(), |mut pending| std::mem::take(&mut *pending));
        let Ok(state) = self.core.state.lock() else {
            return Vec::new();
        };
        let now = now_unix_sec();
        raised
            .into_iter()
            .filter(|alert| alert_allowed(&state.policy, alert, now))
            .collect()
    }

    /// Replaces the model with a fixed sample for the offscreen snapshot tool only.
    pub fn set_sample_model(&self, model: AiModel) {
        if let Ok(mut slot) = self.core.model.lock() {
            *slot = Arc::new(model);
        }
    }
}

fn appearance_with_accent(mut appearance: AiAppearance) -> AiAppearance {
    if appearance.status_colors
        && let Some(accent) = windows_accent_rgb()
    {
        appearance.codex_rgb = accent;
        appearance.claude_rgb = accent;
        appearance.antigravity_rgb = accent;
        appearance.opencode_go_rgb = accent;
        appearance.copilot_rgb = accent;
    }
    appearance
}

fn fallback_model() -> AiModel {
    AiModel {
        codex: AiAccountUsage::with_state("Codex", AiUsageState::Disabled),
        claude: AiAccountUsage::with_state("Claude", AiUsageState::Disabled),
        antigravity: AiAccountUsage::with_state("Antigravity", AiUsageState::Disabled),
        opencode_go: AiAccountUsage::with_state("OpenCode Go", AiUsageState::Disabled),
        copilot: AiAccountUsage::with_state(COPILOT_PROVIDER, AiUsageState::Disabled),
        claude_setup: ClaudeBridgeSetupStatus::default(),
        appearance: AiAppearance::from_settings(&NotchSettings::default()),
    }
}

/// Name of a quota window: the 5-hour and 7-day windows have their own labels, others use the key.
#[must_use]
pub fn window_label(window: &AiQuotaWindow) -> String {
    match window.duration_minutes {
        Some(FIVE_HOUR_MINUTES) => i18n::tr("aiUsage.fiveHour"),
        Some(WEEKLY_MINUTES) => i18n::tr("aiUsage.sevenDay"),
        _ => i18n::tr(&window.label_key),
    }
}

/// Whether a quota alert may show: the provider is tracked (Codex also needs online access) and its window has
/// not reset already.
#[cfg(windows)]
fn alert_allowed(policy: &Policy, alert: &AiQuotaAlert, now_sec: i64) -> bool {
    let tracked = match alert.provider.as_str() {
        "Codex" => policy.enabled && policy.track_codex && !policy.blocked,
        "Claude" => policy.enabled && policy.track_claude,
        _ => false,
    };
    let expired = alert
        .window
        .resets_at_unix_sec
        .is_some_and(|reset| reset <= now_sec);
    tracked && !expired
}

#[cfg(all(test, windows))]
mod gated_tests {
    use super::*;

    /// Whether AI usage monitoring is on and whether online AI is allowed, for the gate tests.
    #[derive(Clone, Copy)]
    struct Toggles {
        monitoring: bool,
        online: bool,
    }

    fn settings(toggles: Toggles) -> NotchSettings {
        NotchSettings {
            enable_ai_usage_monitoring: toggles.monitoring,
            track_codex_usage: true,
            track_claude_usage: true,
            allow_online_ai: toggles.online,
            enable_local_only_mode: false,
            ..NotchSettings::default()
        }
    }

    #[test]
    fn allowing_online_ai_waits_until_it_is_saved() {
        // Preview allows, the saved settings still block: Cancel must not leave a query made.
        let preview = Toggles {
            monitoring: true,
            online: true,
        };
        let saved = Toggles {
            monitoring: true,
            online: false,
        };
        let policy = Policy::gated(&settings(preview), &settings(saved));
        assert!(policy.blocked);
        assert!(!policy.codex_polled());
        // After Apply both agree.
        let applied = Toggles {
            monitoring: true,
            online: true,
        };
        assert!(Policy::gated(&settings(applied), &settings(applied)).codex_polled());
    }

    #[test]
    fn blocking_and_disabling_apply_at_once() {
        let saved = settings(Toggles {
            monitoring: true,
            online: true,
        });
        let blocked = Toggles {
            monitoring: true,
            online: false,
        };
        let disabled = Toggles {
            monitoring: false,
            online: true,
        };
        assert!(Policy::gated(&settings(blocked), &saved).blocked);
        assert!(!Policy::gated(&settings(disabled), &saved).claude_polled());
    }

    #[test]
    fn enabling_monitoring_waits_until_it_is_saved() {
        let preview = Toggles {
            monitoring: true,
            online: true,
        };
        let saved = Toggles {
            monitoring: false,
            online: true,
        };
        assert!(!Policy::gated(&settings(preview), &settings(saved)).claude_polled());
    }
}

/// Usage source of a platform without the AI usage monitor: providers are disabled and refresh fails.
#[cfg(not(windows))]
struct NoUsage;

#[cfg(not(windows))]
impl AiUsageSource for NoUsage {
    fn codex(&self) -> AiAccountUsage {
        AiAccountUsage::with_state("Codex", AiUsageState::Disabled)
    }

    fn claude(&self) -> AiAccountUsage {
        AiAccountUsage::with_state("Claude", AiUsageState::Disabled)
    }

    fn refresh(&self, _force_codex: bool) -> Result<(), String> {
        Err("unsupported on this platform".to_owned())
    }
}

/// The AI usage monitor needs the Windows monitor host; on this platform no usage is ever reported.
#[cfg(not(windows))]
pub struct AiUsageFeed {
    model: Mutex<Arc<AiModel>>,
}

#[cfg(not(windows))]
impl AiUsageFeed {
    /// Holds the settings' appearance with every provider disabled, since no monitor runs here.
    #[must_use]
    pub fn start(settings: &NotchSettings) -> Self {
        let model = AiModel {
            appearance: appearance_with_accent(AiAppearance::from_settings(settings)),
            ..fallback_model()
        };
        Self {
            model: Mutex::new(Arc::new(model)),
        }
    }

    /// No monitor runs here, so there is nothing to apply the settings to.
    pub fn apply_settings(&self, _preview: &NotchSettings, _committed: &NotchSettings) {}

    /// Reports every provider as disabled, through the same interface the Windows monitor serves.
    #[must_use]
    pub fn usage_source(&self) -> Arc<dyn AiUsageSource> {
        Arc::new(NoUsage)
    }

    /// The model as set at start or by [`Self::set_sample_model`].
    #[must_use]
    pub fn model(&self) -> Arc<AiModel> {
        self.model
            .lock()
            .map_or_else(|_| Arc::new(fallback_model()), |m| Arc::clone(&m))
    }

    /// No monitor to refresh.
    pub fn refresh(&self) {}

    /// No monitor to refresh.
    pub fn refresh_now(&self) {}

    /// No monitor raises quota alerts here.
    #[must_use]
    pub fn take_alerts(&self) -> Vec<AiQuotaAlert> {
        Vec::new()
    }

    /// Replaces the model with a fixed sample for the offscreen snapshot tool only.
    pub fn set_sample_model(&self, model: AiModel) {
        if let Ok(mut slot) = self.model.lock() {
            *slot = Arc::new(model);
        }
    }
}
