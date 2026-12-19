//! Tokio `codex app-server --listen stdio://` + Win32 Job Object host, Claude bridge JSONC/files, and quota preview IPC.

use std::io::Read;
use std::path::PathBuf;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::Notify;
use tokio::task::AbortHandle;
use vnotch_core::VnCoreError;
use vnotch_core::ai_usage::{
    AiAccountUsage, AiQuotaAlert, AiQuotaNotificationsTracker, AiUsagePollPolicy, AiUsageState,
    ClaudeBridgeSetup, ClaudeBridgeSetupStatus, LEGACY_SCRIPT, CodexRpcLineAction, LocalClock, LocalMoment,
    MAX_CLAUDE_CLI_BYTES, MAX_OMP_USAGE_BYTES, MAX_OPENCODE_AUTH_BYTES, OpenCodeDirect, OmpProvider,
    apply_opencode_go_result, build_claude_bridge_command_utf8, chain_existing_status_line,
    choose_claude_usage,
    choose_codex_usage, claude_needs_omp, codex_needs_omp, inspect_claude_settings_json,
    inspect_codex_rpc_line, opencode_api_key, opencode_export_key, opencode_session_id,
    parse_claude_cli_usage,
    parse_claude_sample_json, parse_codex_account_identity, parse_codex_usage,
    parse_omp_usage, parse_opencode_go_usage,
    patch_claude_settings_install, patch_claude_settings_remove, refresh_claude_bridge_command,
    restore_chained_status_line, strip_jsonc_comments_and_trailing_commas,
};
use windows_sys::Win32::Foundation::{FILETIME, HANDLE, HWND, LPARAM, SYSTEMTIME, WPARAM};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, IsWindow, RegisterWindowMessageW, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SendMessageTimeoutW,
};

use super::{
    ActorCancel, M05Event, OwnedWinHandle, acquire_m05_session_queue, atomic_write_checked,
    has_reparse_point, shared_runtime, to_wide_null,
};
use crate::events::EventQueue;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CODEX_OVERALL_TIMEOUT: Duration = Duration::from_secs(25);
const CODEX_STEP_TIMEOUT: Duration = Duration::from_secs(10);
const CODEX_STDERR_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
const AI_POLL_INTERVAL: Duration = Duration::from_secs(30);
const MAX_CLAUDE_SAMPLE_BYTES: usize = 8 * 1024;
const MAX_CODEX_TOTAL_BYTES: usize = 1024 * 1024;
const MAX_CODEX_LINE_BYTES: usize = 256 * 1024;
const PREVIEW_WINDOW_MSG: &str = "VNotch.QuotaPreview.v1";

static REGISTERED_PREVIEW_HWND: AtomicIsize = AtomicIsize::new(0);

struct KillOnCloseJob(OwnedWinHandle);

impl KillOnCloseJob {
    fn create() -> Option<Self> {
        // SAFETY: Creates an unnamed Win32 Job Object closed cleanly on drop.
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION =
            // SAFETY: `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` is a plain POD C struct safely zero-initialized.
            unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let len = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(0);
        // SAFETY: `info` has exact `len` and `JobObjectExtendedLimitInformation` expects `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`.
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&info).cast(),
                len,
            )
        };
        if ok == 0 {
            let _ = OwnedWinHandle(handle);
            return None;
        }
        Some(Self(OwnedWinHandle(handle)))
    }

    fn assign(&self, raw_process_handle: Option<HANDLE>) {
        if let Some(proc_handle) = raw_process_handle
            && !proc_handle.is_null()
        {
            // SAFETY: Both `self.0.0` (Job Object) and `proc_handle` (spawned child) are live Win32 handles.
            unsafe {
                let _ = AssignProcessToJobObject(self.0.0, proc_handle);
            }
        }
    }
}

/// Settings applied to [`AiUsageMonitorHost`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiUsageMonitorSettings {
    /// Enable `OpenAI` Codex polling.
    pub enable_codex: bool,
    /// Enable Anthropic Claude Code bridge polling.
    pub enable_claude: bool,
    /// Enable OpenCode Go polling (OMP's report, else the opencode.ai usage endpoint).
    #[serde(default)]
    pub enable_opencode_go: bool,
    /// Optional explicit path to `codex.exe`.
    pub codex_exe_override: Option<String>,
    /// Read provider limits from OMP (`omp usage --json`), which contacts the providers: off when online AI
    /// requests are not allowed.
    #[serde(default)]
    pub allow_omp: bool,
    /// Skip the periodic refresh while Windows Battery Saver is on.
    #[serde(default)]
    pub pause_on_battery_saver: bool,
}

/// Combined AI usage snapshot serialized to C# UI (`vn_ai_usage_snapshot`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiUsageCombinedSnapshot {
    /// Latest Codex account usage (when enabled).
    pub codex: Option<AiAccountUsage>,
    /// Latest Claude account usage (when enabled).
    pub claude: Option<AiAccountUsage>,
    /// Latest OpenCode Go account usage (when enabled).
    pub opencode_go: Option<AiAccountUsage>,
    /// Quota alerts triggered during the last refresh.
    pub alerts: Vec<AiQuotaAlert>,
}

/// Registers the WPF/Win32 target window handle for AI quota preview notifications and returns the message ID.
#[must_use]
pub fn register_ai_preview_hwnd_v2(hwnd: isize) -> Option<u32> {
    if hwnd == 0 {
        return None;
    }
    let msg_name = to_wide_null(PREVIEW_WINDOW_MSG);
    // SAFETY: `msg_name` is a NUL-terminated UTF-16 string.
    let msg_id = unsafe { RegisterWindowMessageW(msg_name.as_ptr()) };
    if msg_id == 0 {
        return None;
    }
    REGISTERED_PREVIEW_HWND.store(hwnd, Ordering::Release);
    Some(msg_id)
}

/// Unregisters the AI quota preview window handle if it matches `hwnd` (or unconditionally if `0`).
pub fn unregister_ai_preview_hwnd(hwnd: isize) {
    if hwnd == 0 {
        REGISTERED_PREVIEW_HWND.store(0, Ordering::Release);
    } else {
        let _ =
            REGISTERED_PREVIEW_HWND.compare_exchange(hwnd, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

/// Dispatches an AI quota alert preview message via `RegisterWindowMessageW` + `SendMessageTimeoutW`.
pub fn send_ai_quota_preview(provider: i32, threshold_percent: i32) -> bool {
    let msg_name = to_wide_null(PREVIEW_WINDOW_MSG);
    // SAFETY: `msg_name` is a NUL-terminated UTF-16 string.
    let msg_id = unsafe { RegisterWindowMessageW(msg_name.as_ptr()) };
    if msg_id == 0 {
        return false;
    }
    let stored = REGISTERED_PREVIEW_HWND.load(Ordering::Acquire);
    let target: HWND = if stored != 0 {
        let h = stored as HWND;
        // SAFETY: `IsWindow` validates non-zero HWND before posting.
        if unsafe { IsWindow(h) } != 0 {
            h
        } else {
            HWND_BROADCAST
        }
    } else {
        HWND_BROADCAST
    };
    let mut result = 0usize;
    let wparam: WPARAM = usize::try_from(threshold_percent.max(0)).unwrap_or(0);
    let lparam: LPARAM = isize::try_from(provider.max(0)).unwrap_or(0);
    // SAFETY: `SendMessageTimeoutW` uses `SMTO_ABORTIFHUNG | SMTO_BLOCK` with `1000 ms` timeout.
    unsafe {
        SendMessageTimeoutW(
            target,
            msg_id,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            1_000,
            &raw mut result,
        ) != 0
    }
}

#[derive(Default)]
struct CodexCadenceState {
    policy: AiUsagePollPolicy,
    next_poll_sec: i64,
    cached: Option<AiAccountUsage>,
}

struct CodexPollCtx<'a> {
    exe_override: Option<&'a str>,
    force_codex: bool,
    now_sec: i64,
}

/// One provider's last `omp usage --json --provider` document and when it was asked for (a failure is cached
/// too, so OMP is not run again at every poll).
#[derive(Default)]
struct OmpCache {
    asked_sec: i64,
    report: Option<serde_json::Value>,
}

/// When and whether a refresh was forced, shared by the providers of one refresh.
#[derive(Clone, Copy)]
struct Poll {
    force: bool,
    now_sec: i64,
}

/// How long a usage report (OMP or direct) is reused before it is asked for again.
const USAGE_REPORT_SECS: i64 = 120;
const OMP_TIMEOUT: Duration = Duration::from_secs(20);
const CLAUDE_CLI_TIMEOUT: Duration = Duration::from_secs(30);
const OPENCODE_USAGE_URL: &str = "https://opencode.ai/zen/go/v1/usage";
const OPENCODE_HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const OPENCODE_CLI_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OPENCODE_USAGE_BYTES: usize = 128 * 1024;

/// Last direct OpenCode Go fetch, reused for [`USAGE_REPORT_SECS`].
#[derive(Default)]
struct OpenCodeGoCache {
    asked_sec: i64,
    last_good: Option<AiAccountUsage>,
    last: Option<AiAccountUsage>,
}

struct AiUsageInner {
    omp: Mutex<std::collections::HashMap<&'static str, OmpCache>>,
    opencode_go: Mutex<OpenCodeGoCache>,
    claude_cli: Mutex<(i64, Option<AiAccountUsage>)>,
    settings: Mutex<AiUsageMonitorSettings>,
    codex_state: Mutex<CodexCadenceState>,
    claude_policy: Mutex<AiUsagePollPolicy>,
    tracker: Mutex<AiQuotaNotificationsTracker>,
    snapshot: Mutex<AiUsageCombinedSnapshot>,
    events: Arc<EventQueue<M05Event>>,
    wake: Arc<Notify>,
}

impl AiUsageInner {
    fn refresh(&self, force_codex: bool, cancel: &Arc<ActorCancel>) -> AiUsageCombinedSnapshot {
        let cfg = self.settings.lock().clone();
        let poll = Poll {
            force: force_codex,
            now_sec: unix_now_sec(),
        };
        let codex = cfg
            .enable_codex
            .then(|| self.codex_usage(&cfg, poll, cancel));
        let claude = cfg
            .enable_claude
            .then(|| self.claude_usage(cfg.allow_omp, poll, cancel));
        let opencode_go = cfg
            .enable_opencode_go
            .then(|| self.opencode_go_usage(poll, cancel))
            .flatten();
        let alerts = self.collect_alerts(codex.as_ref(), claude.as_ref(), poll.now_sec);
        let combined = AiUsageCombinedSnapshot {
            codex,
            claude,
            opencode_go,
            alerts,
        };
        *self.snapshot.lock() = combined.clone();
        let _ = self.events.push(M05Event::AiUsageUpdated(combined.clone()));
        combined
    }

    /// Codex usage from the Codex CLI; OMP is asked only when the CLI cannot answer.
    fn codex_usage(
        &self,
        cfg: &AiUsageMonitorSettings,
        poll: Poll,
        cancel: &Arc<ActorCancel>,
    ) -> AiAccountUsage {
        let ctx = CodexPollCtx {
            exe_override: cfg.codex_exe_override.as_deref(),
            force_codex: poll.force,
            now_sec: poll.now_sec,
        };
        let cli = self.poll_codex(&ctx, cancel);
        let omp = (cfg.allow_omp && codex_needs_omp(&cli))
            .then(|| self.omp_usage(OmpProvider::Codex, poll, cancel))
            .flatten();
        choose_codex_usage(cli, omp)
    }

    /// Claude usage from Claude Code's bridge sample; OMP is asked only when no live session reports it.
    fn claude_usage(
        &self,
        allow_omp: bool,
        poll: Poll,
        cancel: &Arc<ActorCancel>,
    ) -> AiAccountUsage {
        // Claude Code CLI first (zero setup, same as other usage apps), then the live status-line bridge, then OMP.
        let cli = allow_omp
            .then(|| self.claude_cli_usage(poll, cancel))
            .flatten();
        let usage = cli.unwrap_or_else(|| {
            let bridge = read_claude_bridge_sample(poll.now_sec);
            let omp = (allow_omp && claude_needs_omp(&bridge, poll.now_sec))
                .then(|| self.omp_usage(OmpProvider::Claude, poll, cancel))
                .flatten();
            choose_claude_usage(bridge, omp, poll.now_sec)
        });
        let _ = self.claude_policy.lock().after_minutes(usage.state);
        usage
    }

    /// Claude usage from the Claude Code CLI, reusing its last answer (a failure too) for [`USAGE_REPORT_SECS`];
    /// a forced poll asks again.
    fn claude_cli_usage(&self, poll: Poll, cancel: &Arc<ActorCancel>) -> Option<AiAccountUsage> {
        let (asked, last) = self.claude_cli.lock().clone();
        if !poll.force && poll.now_sec - asked < USAGE_REPORT_SECS {
            return last;
        }
        let clock = LocalClock {
            now: local_now(),
            to_unix: &local_moment_to_unix,
        };
        let usage = run_claude_cli(cancel)
            .and_then(|text| parse_claude_cli_usage(&text, poll.now_sec, &clock));
        *self.claude_cli.lock() = (poll.now_sec, usage.clone());
        usage
    }

    /// `provider`'s usage from OMP, reusing its last answer for [`USAGE_REPORT_SECS`] (a forced poll asks again).
    fn omp_usage(
        &self,
        provider: OmpProvider,
        poll: Poll,
        cancel: &Arc<ActorCancel>,
    ) -> Option<AiAccountUsage> {
        let cached = self
            .omp
            .lock()
            .get(provider.id())
            .filter(|cache| !poll.force && poll.now_sec - cache.asked_sec < USAGE_REPORT_SECS)
            .map(|cache| cache.report.clone());
        let report = cached.unwrap_or_else(|| {
            let report = run_omp_usage(provider, cancel);
            self.omp.lock().insert(
                provider.id(),
                OmpCache {
                    asked_sec: poll.now_sec,
                    report: report.clone(),
                },
            );
            report
        })?;
        parse_omp_usage(&report, provider, poll.now_sec)
    }

    /// Whether the latest settings still allow an OpenCode Go request: the Codex and Claude polls before it can
    /// take long, and switching to local-only meanwhile must stop it.
    fn opencode_go_allowed(&self) -> bool {
        let cfg = self.settings.lock();
        cfg.enable_opencode_go && cfg.allow_omp
    }

    /// OpenCode Go usage: OMP's report first, else the direct account endpoint with the opencode CLI's API key.
    /// `None` when the settings stopped allowing it before a request.
    fn opencode_go_usage(&self, poll: Poll, cancel: &Arc<ActorCancel>) -> Option<AiAccountUsage> {
        if !self.opencode_go_allowed() {
            return None;
        }
        if let Some(usage) = self.omp_usage(OmpProvider::OpencodeGo, poll, cancel) {
            return Some(usage);
        }
        self.opencode_go_allowed()
            .then(|| self.direct_opencode_go_usage(poll, cancel))
    }

    /// Direct OpenCode Go lookup through [`OpenCodeGoCache`].
    fn direct_opencode_go_usage(&self, poll: Poll, cancel: &Arc<ActorCancel>) -> AiAccountUsage {
        {
            let guard = self.opencode_go.lock();
            if !poll.force
                && poll.now_sec - guard.asked_sec < USAGE_REPORT_SECS
                && let Some(last) = guard.last.clone()
            {
                return last;
            }
        }
        let result = direct_opencode_go(poll.now_sec, cancel);
        let mut guard = self.opencode_go.lock();
        guard.asked_sec = poll.now_sec;
        let usage = apply_opencode_go_result(&mut guard.last_good, result, poll.now_sec);
        guard.last = Some(usage.clone());
        usage
    }

    fn collect_alerts(
        &self,
        codex: Option<&AiAccountUsage>,
        claude: Option<&AiAccountUsage>,
        now_sec: i64,
    ) -> Vec<vnotch_core::ai_usage::AiQuotaAlert> {
        let mut alerts = Vec::new();
        let mut tracker = self.tracker.lock();
        if let Some(c) = codex {
            tracker.evaluate_usage(c, now_sec, &mut alerts);
        }
        if let Some(cl) = claude {
            tracker.evaluate_usage(cl, now_sec, &mut alerts);
        }
        alerts
    }

    fn poll_codex(&self, ctx: &CodexPollCtx<'_>, cancel: &Arc<ActorCancel>) -> AiAccountUsage {
        if !ctx.force_codex {
            let guard = self.codex_state.lock();
            if let Some(ref cached) = guard.cached
                && ctx.now_sec < guard.next_poll_sec
            {
                return cached.clone();
            }
        }
        let usage = fetch_codex_usage(ctx.exe_override, ctx.now_sec, cancel);
        let mut guard = self.codex_state.lock();
        let mins = i64::from(guard.policy.after_minutes(usage.state));
        guard.next_poll_sec = ctx.now_sec.saturating_add(mins.saturating_mul(60));
        guard.cached = Some(usage.clone());
        usage
    }
}

/// Host behind `AiUsageMonitorHandle`.
pub struct AiUsageMonitorHost {
    inner: Arc<AiUsageInner>,
    cancel: Arc<ActorCancel>,
    worker_abort: Mutex<Option<AbortHandle>>,
}

impl Default for AiUsageMonitorHost {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AiUsageMonitorHost {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(abort) = self.worker_abort.lock().take() {
            abort.abort();
        }
    }
}

impl AiUsageMonitorHost {
    /// Creates an idle AI usage monitor host without a shared session.
    #[must_use]
    pub fn new() -> Self {
        Self::for_session(0)
    }

    /// Creates an idle AI usage monitor host bound to `session`'s event queue.
    #[must_use]
    pub fn for_session(session: i64) -> Self {
        Self {
            inner: Arc::new(AiUsageInner {
                omp: Mutex::new(std::collections::HashMap::new()),
                opencode_go: Mutex::new(OpenCodeGoCache::default()),
                claude_cli: Mutex::new((0, None)),
                settings: Mutex::new(AiUsageMonitorSettings::default()),
                codex_state: Mutex::new(CodexCadenceState::default()),
                claude_policy: Mutex::new(AiUsagePollPolicy::default()),
                tracker: Mutex::new(AiQuotaNotificationsTracker::default()),
                snapshot: Mutex::new(AiUsageCombinedSnapshot::default()),
                events: acquire_m05_session_queue(session),
                wake: Arc::new(Notify::new()),
            }),
            cancel: Arc::new(ActorCancel::new()),
            worker_abort: Mutex::new(None),
        }
    }

    /// Returns the shared session event queue.
    #[must_use]
    pub fn events(&self) -> &Arc<EventQueue<M05Event>> {
        &self.inner.events
    }

    /// Updates monitor settings, resets backoff/cadence counters, and starts background actor if enabled.
    pub fn apply_settings(&self, next: AiUsageMonitorSettings) {
        let active = next.enable_codex || next.enable_claude || next.enable_opencode_go;
        if next.enable_claude {
            // Best effort: an explicit Connect reports the failure.
            let _ = refresh_claude_bridge_in_settings();
        }
        *self.inner.settings.lock() = next;
        let mut codex = self.inner.codex_state.lock();
        codex.policy.reset();
        codex.next_poll_sec = 0;
        drop(codex);
        self.inner.claude_policy.lock().reset();
        if active {
            self.try_schedule_restart();
            self.inner.wake.notify_one();
        }
    }

    /// Schedules a cancel-safe `30 s` background poll loop emitting [`M05Event::AiUsageUpdated`].
    pub fn try_schedule_restart(&self) {
        let mut guard = self.worker_abort.lock();
        if guard.is_some() || self.cancel.is_cancelled() {
            return;
        }
        let Ok(rt) = shared_runtime() else {
            return;
        };
        let cancel = Arc::clone(&self.cancel);
        let inner = Arc::clone(&self.inner);
        let handle = rt.spawn(async move {
            run_ai_usage_actor(inner, cancel).await;
        });
        *guard = Some(handle.abort_handle());
    }

    /// Returns the latest combined AI usage snapshot.
    #[must_use]
    pub fn snapshot(&self) -> AiUsageCombinedSnapshot {
        self.inner.snapshot.lock().clone()
    }

    /// Refreshes enabled AI usage providers (`Codex`, `Claude` and/or `OpenCode Go`), honoring `force_codex`.
    ///
    /// # Errors
    /// Returns [`VnCoreError::Failure`] if runtime initialization fails.
    pub fn refresh(&self, force_codex: bool) -> Result<AiUsageCombinedSnapshot, VnCoreError> {
        let _ = shared_runtime()?;
        Ok(self.inner.refresh(force_codex, &self.cancel))
    }

    /// Performs a Claude bridge operation (`0 = inspect`, `1 = install`, `2 = uninstall`, `3 = read_sample`).
    ///
    /// # Errors
    /// Returns [`VnCoreError::Failure`] on filesystem/reparse error or [`VnCoreError::InvalidArg`] for unknown op.
    pub fn claude_bridge_op(&self, op: u32) -> Result<serde_json::Value, VnCoreError> {
        match op {
            0 => serde_json::to_value(inspect_claude_bridge())
                .map_err(|e| VnCoreError::Failure(e.to_string())),
            1 => serde_json::to_value(install_claude_bridge()?)
                .map_err(|e| VnCoreError::Failure(e.to_string())),
            2 => {
                uninstall_claude_bridge()?;
                Ok(serde_json::json!({ "uninstalled": true }))
            }
            3 => serde_json::to_value(read_claude_bridge_sample(unix_now_sec()))
                .map_err(|e| VnCoreError::Failure(e.to_string())),
            _ => Err(VnCoreError::InvalidArg("unknown claude_bridge_op")),
        }
    }
}

async fn run_ai_usage_actor(inner: Arc<AiUsageInner>, cancel: Arc<ActorCancel>) {
    let notifier = cancel.notifier();
    let wake = Arc::clone(&inner.wake);
    let mut interval = tokio::time::interval(AI_POLL_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            () = notifier.notified() => break,
            () = wake.notified() => poll_ai_usage_if_enabled(&inner, &cancel).await,
            _ = interval.tick() => poll_ai_usage_on_tick(&inner, &cancel).await,
        }
    }
}

/// The periodic tick: skipped while Windows Battery Saver is on and the pause setting is enabled.
async fn poll_ai_usage_on_tick(inner: &Arc<AiUsageInner>, cancel: &Arc<ActorCancel>) {
    let pause = inner.settings.lock().pause_on_battery_saver;
    if pause && battery_saver_on() {
        return;
    }
    poll_ai_usage_if_enabled(inner, cancel).await;
}

#[cfg(windows)]
fn battery_saver_on() -> bool {
    let mut status = windows_sys::Win32::System::Power::SYSTEM_POWER_STATUS {
        ACLineStatus: 0,
        BatteryFlag: 255,
        BatteryLifePercent: 0,
        SystemStatusFlag: 0,
        BatteryLifeTime: 0,
        BatteryFullLifeTime: 0,
    };
    // SAFETY: `status` is valid stack memory filled by `GetSystemPowerStatus`.
    let ok = unsafe { windows_sys::Win32::System::Power::GetSystemPowerStatus(&raw mut status) } != 0;
    ok && (status.SystemStatusFlag & 1) != 0
}

#[cfg(not(windows))]
fn battery_saver_on() -> bool {
    false
}

async fn poll_ai_usage_if_enabled(inner: &Arc<AiUsageInner>, cancel: &Arc<ActorCancel>) {
    let any_enabled = {
        let cfg = inner.settings.lock();
        cfg.enable_codex || cfg.enable_claude || cfg.enable_opencode_go
    };
    if !any_enabled {
        return;
    }
    let inner_c = Arc::clone(inner);
    let cancel_c = Arc::clone(cancel);
    let _ = tokio::task::spawn_blocking(move || {
        let _ = inner_c.refresh(false, &cancel_c);
    })
    .await;
}

fn unix_now_sec() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

fn claude_settings_path() -> Option<PathBuf> {
    if let Some(cfg_dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        let s = cfg_dir.to_string_lossy();
        if !s.trim().is_empty() {
            return Some(PathBuf::from(cfg_dir).join("settings.json"));
        }
    }
    std::env::var_os("USERPROFILE")
        .map(|home| PathBuf::from(home).join(".claude").join("settings.json"))
}

fn claude_bridge_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|local| PathBuf::from(local).join("V-Notch").join("ai-usage"))
}

/// The `statusLine.command` that runs this V-Notch as the bridge.
fn claude_bridge_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let dir = claude_bridge_dir()?;
    Some(build_claude_bridge_command_utf8(
        &exe.to_string_lossy(),
        &dir.to_string_lossy(),
    ))
}

fn claude_bridge_sample_path() -> Option<PathBuf> {
    claude_bridge_dir().map(|d| d.join("claude.json"))
}

/// Points an installed bridge at this V-Notch, so one installed by an older build (which ran a PowerShell script)
/// or from another location keeps working, then removes the script. Does nothing when the bridge was never installed.
///
/// # Errors
/// Returns [`VnCoreError::Failure`] when the settings cannot be parsed or rewritten; the old script is kept then,
/// because `statusLine` still runs it.
fn refresh_claude_bridge_in_settings() -> Result<(), VnCoreError> {
    let (Some(expected), Some(dir), Some(settings_path)) = (
        claude_bridge_command(),
        claude_bridge_dir(),
        claude_settings_path(),
    ) else {
        return Ok(());
    };
    let (exists, existing) = read_claude_settings_json();
    let Some(existing) = existing.filter(|_| exists) else {
        return Ok(());
    };
    if let Some(patched) = refresh_claude_bridge_command(&existing, &expected, &dir)? {
        atomic_write_checked(&settings_path, patched.as_bytes())?;
        remove_legacy_claude_bridge_script();
    }
    Ok(())
}

/// Deletes the script an older build deployed; nothing runs it once `statusLine` points at V-Notch.
fn remove_legacy_claude_bridge_script() {
    if let Some(path) = claude_bridge_dir().map(|d| d.join(LEGACY_SCRIPT))
        && path.is_file()
        && !has_reparse_point(&path)
    {
        let _ = std::fs::remove_file(path);
    }
}

/// Where the bridge keeps the user's own `statusLine` object, which the bridge runs after recording.
fn claude_bridge_chain_path() -> Option<PathBuf> {
    claude_bridge_dir().map(|d| d.join("claude-statusline-chain.json"))
}

/// The saved user `statusLine` JSON, when it exists as a plain file.
fn read_claude_bridge_chain() -> Option<String> {
    let path = claude_bridge_chain_path()?;
    (path.is_file() && !has_reparse_point(&path))
        .then(|| std::fs::read_to_string(path).ok())
        .flatten()
}

fn read_claude_settings_json() -> (bool, Option<String>) {
    let Some(path) = claude_settings_path() else {
        return (false, None);
    };
    if !path.is_file() || has_reparse_point(&path) {
        return (false, None);
    }
    match std::fs::read_to_string(&path) {
        Ok(raw) => (true, Some(strip_jsonc_comments_and_trailing_commas(&raw))),
        Err(_) => (false, None),
    }
}

/// Inspects `~/.claude/settings.json` and current process environment for Claude bridge readiness.
#[must_use]
pub fn inspect_claude_bridge() -> ClaudeBridgeSetupStatus {
    let (exists, clean_json) = read_claude_settings_json();
    let mut status = inspect_claude_settings_json(
        clean_json.as_deref(),
        &claude_bridge_dir().unwrap_or_default(),
    );
    status.has_settings_file = exists;
    status
}

/// Idempotently patches `~/.claude/settings.json` so Claude Code runs this V-Notch as its status line.
///
/// # Errors
/// Returns [`VnCoreError::Failure`] on NTFS reparse violation or filesystem I/O error.
pub fn install_claude_bridge() -> Result<ClaudeBridgeSetup, VnCoreError> {
    let expected_cmd = claude_bridge_command()
        .ok_or_else(|| VnCoreError::Failure("LOCALAPPDATA unavailable".to_owned()))?;
    let bridge_dir = claude_bridge_dir()
        .ok_or_else(|| VnCoreError::Failure("LOCALAPPDATA unavailable".to_owned()))?;
    refresh_claude_bridge_in_settings()?;
    let settings_path = claude_settings_path()
        .ok_or_else(|| VnCoreError::Failure("USERPROFILE unavailable".to_owned()))?;
    let (_, existing) = read_claude_settings_json();
    let (outcome, maybe_patched) =
        patch_claude_settings_install(existing.as_deref(), &expected_cmd, &bridge_dir)?;
    if outcome == ClaudeBridgeSetup::ExistingStatusLine
        && let Some((patched, previous)) =
            chain_existing_status_line(
            existing.as_deref().unwrap_or_default(),
            &expected_cmd,
            &bridge_dir,
        )?
    {
        // The saved line goes first: the bridge must find it as soon as Claude runs it.
        let chain_path = claude_bridge_chain_path()
            .ok_or_else(|| VnCoreError::Failure("LOCALAPPDATA unavailable".to_owned()))?;
        atomic_write_checked(&chain_path, previous.as_bytes())?;
        atomic_write_checked(&settings_path, patched.as_bytes())?;
        return Ok(ClaudeBridgeSetup::Chained);
    }
    if let Some(patched) = maybe_patched {
        atomic_write_checked(&settings_path, patched.as_bytes())?;
    }
    Ok(outcome)
}

/// Removes the V-Notch `statusLine` entry from `~/.claude/settings.json` if owned by V-Notch.
///
/// # Errors
/// Returns [`VnCoreError::Failure`] on NTFS reparse violation or filesystem error.
pub fn uninstall_claude_bridge() -> Result<(), VnCoreError> {
    let settings_path = claude_settings_path()
        .ok_or_else(|| VnCoreError::Failure("USERPROFILE unavailable".to_owned()))?;
    let (exists, existing) = read_claude_settings_json();
    if !exists {
        return Ok(());
    }
    let bridge_dir = claude_bridge_dir()
        .ok_or_else(|| VnCoreError::Failure("LOCALAPPDATA unavailable".to_owned()))?;
    let current = existing.as_deref().unwrap_or("");
    let restored = match read_claude_bridge_chain() {
        Some(previous) => restore_chained_status_line(current, &previous, &bridge_dir)?,
        None => None,
    };
    if let Some(patched) = match restored {
        Some(patched) => Some(patched),
        None => patch_claude_settings_remove(current, &bridge_dir)?,
    } {
        atomic_write_checked(&settings_path, patched.as_bytes())?;
        if let Some(chain_path) = claude_bridge_chain_path()
            && !has_reparse_point(&chain_path)
            && chain_path.is_file()
        {
            let _ = std::fs::remove_file(chain_path);
        }
        remove_legacy_claude_bridge_script();
        if let Some(sample_path) = claude_bridge_sample_path()
            && !has_reparse_point(&sample_path)
            && sample_path.is_file()
        {
            let _ = std::fs::remove_file(sample_path);
        }
    }
    Ok(())
}

/// Reads and parses `%LOCALAPPDATA%\V-Notch\ai-usage\claude.json` with a strict `8 KiB` cap and `observed_at` freshness check.
#[must_use]
pub fn read_claude_bridge_sample(now_unix_sec: i64) -> AiAccountUsage {
    let Some(path) = claude_bridge_sample_path() else {
        return unavailable_usage("Claude", AiUsageState::Waiting, now_unix_sec);
    };
    if !path.is_file() || has_reparse_point(&path) {
        return unavailable_usage("Claude", AiUsageState::Waiting, now_unix_sec);
    }
    let Ok(file) = std::fs::File::open(&path) else {
        return unavailable_usage("Claude", AiUsageState::Waiting, now_unix_sec);
    };
    let mut bytes = Vec::with_capacity(MAX_CLAUDE_SAMPLE_BYTES);
    if file
        .take(u64::try_from(MAX_CLAUDE_SAMPLE_BYTES + 1).unwrap_or(8193))
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() > MAX_CLAUDE_SAMPLE_BYTES
    {
        return unavailable_usage("Claude", AiUsageState::Waiting, now_unix_sec);
    }
    parse_claude_sample_json(&bytes, now_unix_sec)
        .unwrap_or_else(|_| unavailable_usage("Claude", AiUsageState::Waiting, now_unix_sec))
}

/// Resolves `name` from the absolute `PATH` entries, then `known` dirs: a GUI app started from Explorer or
/// autostart may not inherit the shell `PATH` that holds them.
fn find_executable(name: &str, known: &[(&str, &str)]) -> Option<PathBuf> {
    let path_dirs =
        std::env::var_os("PATH").map_or_else(Vec::new, |p| std::env::split_paths(&p).collect());
    let known = known
        .iter()
        .filter_map(|(var, rel)| std::env::var_os(var).map(|h| PathBuf::from(h).join(rel)));
    path_dirs
        .into_iter()
        .chain(known)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// Resolves `omp.exe` (see [`find_executable`]).
fn find_omp_executable() -> Option<PathBuf> {
    find_executable(
        "omp.exe",
        &[
            ("LOCALAPPDATA", r"Tern\omp\bin"),
            ("USERPROFILE", r".local\bin"),
            ("USERPROFILE", r".bun\bin"),
        ],
    )
}

/// Resolves the Claude Code CLI: the native installer's `~\.local\bin` or the npm global dir.
fn find_claude_executable() -> Option<PathBuf> {
    find_executable(
        "claude.exe",
        &[("USERPROFILE", r".local\bin"), ("APPDATA", "npm")],
    )
}

/// Argument sets for `claude -p "/usage"`, a local slash command that prints the account windows without a
/// model request. The first starts nothing from the user's setup (no hooks, MCP servers, plugins or tools); a
/// Claude Code too old to know `--safe-mode` rejects it and gets the second.
const CLAUDE_CLI_ARGS: [&[&str]; 2] = [
    &[
        "-p",
        "/usage",
        "--no-session-persistence",
        "--safe-mode",
        "--strict-mcp-config",
        "--tools",
        "",
    ],
    &[
        "-p",
        "/usage",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--settings",
        r#"{"disableAllHooks":true}"#,
    ],
];

/// Runs the Claude Code CLI usage command (see [`CLAUDE_CLI_ARGS`]) in its own scratch directory so it leaves
/// no trace in the user's projects, and returns its text; `None` when the CLI is missing, slow, fails or prints
/// too much.
fn run_claude_cli(cancel: &Arc<ActorCancel>) -> Option<String> {
    let exe = find_claude_executable()?;
    let dir = std::env::temp_dir().join("vnotch-claude-usage");
    std::fs::create_dir_all(&dir).ok()?;
    let rt = shared_runtime().ok()?;
    let stdout = CLAUDE_CLI_ARGS.iter().find_map(|args| {
        let (exe, dir, cancel) = (exe.clone(), dir.clone(), Arc::clone(cancel));
        rt.block_on(async move {
            let mut cmd = Command::new(exe);
            cmd.args(*args)
                .current_dir(dir)
                // Preventive, mirrors agy: a detached self-updater would get its own visible console.
                .env("DISABLE_AUTOUPDATER", "1")
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .creation_flags(CREATE_NO_WINDOW);
            let notifier = cancel.notifier();
            tokio::select! {
                () = notifier.notified() => None,
                out = tokio::time::timeout(CLAUDE_CLI_TIMEOUT, cmd.output()) => {
                    out.ok()?.ok().filter(|o| o.status.success()).map(|o| o.stdout)
                }
            }
        })
    })?;
    if stdout.len() > MAX_CLAUDE_CLI_BYTES {
        return None;
    }
    String::from_utf8(stdout).ok()
}

fn system_time_unix(st: &SYSTEMTIME) -> Option<i64> {
    let mut ft = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: both pointers refer to live, initialized stack values.
    if unsafe { SystemTimeToFileTime(st, &raw mut ft) } == 0 {
        return None;
    }
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    i64::try_from(ticks / 10_000_000)
        .ok()?
        .checked_sub(11_644_473_600)
}

/// The CLI prints reset times in the system time zone: converts one to Unix seconds.
fn local_moment_to_unix(m: LocalMoment) -> Option<i64> {
    let local = SYSTEMTIME {
        wYear: u16::try_from(m.year).ok()?,
        wMonth: u16::try_from(m.month).ok()?,
        wDayOfWeek: 0,
        wDay: u16::try_from(m.day).ok()?,
        wHour: u16::try_from(m.hour).ok()?,
        wMinute: u16::try_from(m.minute).ok()?,
        wSecond: 0,
        wMilliseconds: 0,
    };
    // SAFETY: zeroed SYSTEMTIME is valid; a null zone means the current one.
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: `local` and `utc` are live SYSTEMTIMEs for the call; null selects the current zone.
    if unsafe { TzSpecificLocalTimeToSystemTime(ptr::null(), &raw const local, &raw mut utc) } == 0
    {
        return None;
    }
    system_time_unix(&utc)
}

fn local_now() -> LocalMoment {
    // SAFETY: zeroed SYSTEMTIME is valid and GetLocalTime fills it.
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: `st` is a live SYSTEMTIME that GetLocalTime fills.
    unsafe { GetLocalTime(&raw mut st) };
    LocalMoment {
        year: i32::from(st.wYear),
        month: u32::from(st.wMonth),
        day: u32::from(st.wDay),
        hour: u32::from(st.wHour),
        minute: u32::from(st.wMinute),
    }
}

/// Runs `omp usage --json --provider <provider>` and parses its output; `None` when OMP is missing, slow,
/// fails or answers garbage.
fn run_omp_usage(provider: OmpProvider, cancel: &Arc<ActorCancel>) -> Option<serde_json::Value> {
    let exe = find_omp_executable()?;
    let rt = shared_runtime().ok()?;
    let cancel = Arc::clone(cancel);
    let stdout = rt.block_on(async move {
        let mut cmd = Command::new(exe);
        cmd.args([
            "usage",
            "--json",
            "--no-extensions",
            "--provider",
            provider.id(),
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .creation_flags(CREATE_NO_WINDOW);
        let notifier = cancel.notifier();
        tokio::select! {
            () = notifier.notified() => None,
            out = tokio::time::timeout(OMP_TIMEOUT, cmd.output()) => {
                out.ok()?.ok().filter(|o| o.status.success()).map(|o| o.stdout)
            }
        }
    })?;
    if stdout.len() > MAX_OMP_USAGE_BYTES {
        return None;
    }
    serde_json::from_slice(&stdout).ok()
}

/// The opencode CLI data directory's `auth.json`: `$XDG_DATA_HOME/opencode/auth.json` when set, else
/// `~/.local/share/opencode/auth.json` (`%USERPROFILE%` on Windows).
fn opencode_auth_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME")
        && !dir.is_empty()
    {
        return Some(PathBuf::from(dir).join("opencode").join("auth.json"));
    }
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|home| !home.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("opencode")
                .join("auth.json")
        })
}

fn opencode_direct_key(cancel: &Arc<ActorCancel>) -> Option<String> {
    if let Ok(key) = std::env::var("OPENCODE_API_KEY") {
        let key = key.trim();
        if !key.is_empty() {
            return Some(key.to_owned());
        }
    }
    opencode_auth_file_key().or_else(|| run_opencode_export(cancel))
}

fn opencode_auth_file_key() -> Option<String> {
    let path = opencode_auth_path()?;
    let metadata = std::fs::metadata(&path).ok()?;
    if metadata.len() > u64::try_from(MAX_OPENCODE_AUTH_BYTES).ok()? {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if bytes.len() > MAX_OPENCODE_AUTH_BYTES {
        return None;
    }
    let auth: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    opencode_api_key(&auth)
}

fn find_opencode_executable() -> Option<PathBuf> {
    let known = [
        ("APPDATA", "npm"),
        ("USERPROFILE", r".bun\bin"),
        ("USERPROFILE", r".local\bin"),
    ];
    find_executable("opencode.exe", &known).or_else(|| find_executable("opencode.cmd", &known))
}

fn run_opencode_export(cancel: &Arc<ActorCancel>) -> Option<String> {
    ["opencode-go", "opencode"]
        .iter()
        .find_map(|target| run_opencode_export_target(target, cancel))
}

/// opencode v2 keeps credentials in `opencode.db`; only `auth export` reads them.
fn run_opencode_export_target(target: &str, cancel: &Arc<ActorCancel>) -> Option<String> {
    let exe = find_opencode_executable()?;
    let rt = shared_runtime().ok()?;
    let cancel = Arc::clone(cancel);
    let target = target.to_owned();
    let stdout = rt.block_on(async move {
        let mut cmd = Command::new(exe);
        cmd.args(["auth", "export", &target])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .creation_flags(CREATE_NO_WINDOW);
        let notifier = cancel.notifier();
        tokio::select! {
            () = notifier.notified() => None,
            out = tokio::time::timeout(OPENCODE_CLI_TIMEOUT, cmd.output()) => {
                out.ok()?.ok().filter(|o| o.status.success()).map(|o| o.stdout)
            }
        }
    })?;
    if stdout.len() > MAX_OPENCODE_AUTH_BYTES {
        return None;
    }
    let export: serde_json::Value = serde_json::from_slice(&stdout).ok()?;
    opencode_export_key(&export)
}

enum OpenCodeHttp {
    Ok(serde_json::Value),
    AuthFailed,
    Transient,
}

/// Calls the OpenCode Go usage endpoint with a bounded timeout, cancelled with the actor.
fn fetch_opencode_go_usage(key: &str, cancel: &Arc<ActorCancel>) -> OpenCodeHttp {
    let Ok(rt) = shared_runtime() else {
        return OpenCodeHttp::Transient;
    };
    let Ok(client) = reqwest::Client::builder()
        .timeout(OPENCODE_HTTP_TIMEOUT)
        .user_agent(concat!("V-Notch-Next/", env!("CARGO_PKG_VERSION")))
        .build()
    else {
        return OpenCodeHttp::Transient;
    };
    let request = client
        .get(OPENCODE_USAGE_URL)
        .header("accept", "application/json")
        .header("x-opencode-session", opencode_session_id())
        .bearer_auth(key);
    let notifier = Arc::clone(cancel).notifier();
    rt.block_on(async move {
        tokio::select! {
            () = notifier.notified() => OpenCodeHttp::Transient,
            timed = tokio::time::timeout(OPENCODE_HTTP_TIMEOUT, async {
                let Ok(response) = request.send().await else {
                    return OpenCodeHttp::Transient;
                };
                let status = response.status();
                if matches!(status.as_u16(), 401 | 403) {
                    return OpenCodeHttp::AuthFailed;
                }
                if !status.is_success() {
                    return OpenCodeHttp::Transient;
                }
                let Ok(bytes) = response.bytes().await else {
                    return OpenCodeHttp::Transient;
                };
                if bytes.len() > MAX_OPENCODE_USAGE_BYTES {
                    return OpenCodeHttp::Transient;
                }
                serde_json::from_slice(&bytes).map_or(OpenCodeHttp::Transient, OpenCodeHttp::Ok)
            }) => timed.unwrap_or(OpenCodeHttp::Transient),
        }
    })
}

/// One direct OpenCode Go attempt: env or auth-file key, then the usage endpoint.
fn direct_opencode_go(now_sec: i64, cancel: &Arc<ActorCancel>) -> OpenCodeDirect {
    let Some(key) = opencode_direct_key(cancel) else {
        let state = if find_omp_executable().is_some() {
            AiUsageState::Unavailable
        } else {
            AiUsageState::NotInstalled
        };
        return OpenCodeDirect::Missing(state);
    };
    match fetch_opencode_go_usage(&key, cancel) {
        OpenCodeHttp::Ok(payload) => parse_opencode_go_usage(&payload, now_sec)
            .map_or(OpenCodeDirect::Transient, OpenCodeDirect::Usage),
        OpenCodeHttp::AuthFailed => OpenCodeDirect::SignedOut,
        OpenCodeHttp::Transient => OpenCodeDirect::Transient,
    }
}

fn unavailable_usage(provider: &str, state: AiUsageState, now_sec: i64) -> AiAccountUsage {
    AiAccountUsage {
        provider: provider.to_owned(),
        state,
        updated_at_unix_sec: Some(now_sec),
        windows: Vec::new(),
        plan: None,
        account_label: None,
    }
}

/// Resolved Codex CLI executable and optional script argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexLaunchSpec {
    /// Executable path (`codex.exe` or `node.exe`).
    pub exe_path: String,
    /// Optional JS entry script (`codex.js`) when launched via `node.exe`.
    pub script_arg: Option<String>,
}

/// Resolves the Codex CLI executable matching C# `CodexAccountUsageReader.FindExecutable`.
#[must_use]
pub fn find_codex_executable(configured: &str) -> Option<CodexLaunchSpec> {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        let p = PathBuf::from(trimmed);
        let is_exe = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        return (p.is_absolute() && is_exe && p.is_file()).then(|| CodexLaunchSpec {
            exe_path: trimmed.to_owned(),
            script_arg: None,
        });
    }

    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path_var)
        .filter(|p| p.is_absolute())
        .collect();

    for dir in &dirs {
        let candidate = dir.join("codex.exe");
        if candidate.is_file() {
            return Some(CodexLaunchSpec {
                exe_path: candidate.to_string_lossy().into_owned(),
                script_arg: None,
            });
        }
    }

    find_store_codex_exe().or_else(|| find_node_codex_spec(&dirs))
}

fn find_store_codex_exe() -> Option<CodexLaunchSpec> {
    let pm = windows::Management::Deployment::PackageManager::new().ok()?;
    let pkgs = pm
        .FindPackagesByUserSecurityIdPackageFamilyName(
            &windows::core::HSTRING::new(),
            &windows::core::HSTRING::from("OpenAI.Codex_2p2nqsd0c76g0"),
        )
        .ok()?;
    for pkg in pkgs {
        if let Ok(path_h) = pkg.InstalledPath() {
            let candidate = PathBuf::from(path_h.to_string_lossy())
                .join("app")
                .join("resources")
                .join("codex.exe");
            if candidate.is_file() {
                return Some(CodexLaunchSpec {
                    exe_path: candidate.to_string_lossy().into_owned(),
                    script_arg: None,
                });
            }
        }
    }
    None
}

fn find_node_codex_spec(dirs: &[PathBuf]) -> Option<CodexLaunchSpec> {
    let node = dirs
        .iter()
        .map(|d| d.join("node.exe"))
        .find(|p| p.is_file())?;
    for dir in dirs {
        let script = dir
            .join("node_modules")
            .join("@openai")
            .join("codex")
            .join("bin")
            .join("codex.js");
        if script.is_file() {
            return Some(CodexLaunchSpec {
                exe_path: node.to_string_lossy().into_owned(),
                script_arg: Some(script.to_string_lossy().into_owned()),
            });
        }
    }
    None
}

fn fetch_codex_usage(
    exe_override: Option<&str>,
    now_unix_sec: i64,
    cancel: &Arc<ActorCancel>,
) -> AiAccountUsage {
    let Some(spec) = find_codex_executable(exe_override.unwrap_or("")) else {
        return unavailable_usage("Codex", AiUsageState::NotInstalled, now_unix_sec);
    };
    let Ok(rt) = shared_runtime() else {
        return unavailable_usage("Codex", AiUsageState::Unavailable, now_unix_sec);
    };
    let cancel_clone = Arc::clone(cancel);
    rt.block_on(async move {
        let notifier = cancel_clone.notifier();
        tokio::select! {
            () = notifier.notified() => {
                unavailable_usage("Codex", AiUsageState::Unavailable, now_unix_sec)
            }
            res = tokio::time::timeout(CODEX_OVERALL_TIMEOUT, query_codex_rpc(&spec, now_unix_sec)) => {
                res.unwrap_or_else(|_| unavailable_usage("Codex", AiUsageState::Unavailable, now_unix_sec))
            }
        }
    })
}

struct CodexPipes {
    child: Child,
    job: Option<KillOnCloseJob>,
    stdin: ChildStdin,
    stdout: ChildStdout,
    stderr: ChildStderr,
}

fn spawn_codex_child(spec: &CodexLaunchSpec) -> Option<CodexPipes> {
    let mut cmd = Command::new(&spec.exe_path);
    if let Some(ref script) = spec.script_arg {
        cmd.arg(script);
    }
    cmd.args(["app-server", "--listen", "stdio://"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn().ok()?;
    let job = KillOnCloseJob::create();
    if let Some(ref j) = job {
        j.assign(child.raw_handle().map(|h| h as HANDLE));
    }
    let stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let stderr = child.stderr.take()?;
    Some(CodexPipes {
        child,
        job,
        stdin,
        stdout,
        stderr,
    })
}

async fn exchange_codex_rpc<R: AsyncBufRead + Unpin>(
    stdin: &mut ChildStdin,
    reader: &mut R,
    total_read: &mut usize,
    now_unix_sec: i64,
) -> Option<AiAccountUsage> {
    const INIT: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"V-Notch\",\"version\":\"2.5.0\"}}}\n";
    const INITED: &[u8] = b"{\"jsonrpc\":\"2.0\",\"method\":\"initialized\",\"params\":{}}\n";
    const ACCT: &[u8] =
        b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"account/read\",\"params\":{}}\n";
    const LIMITS: &[u8] =
        b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"account/rateLimits/read\",\"params\":{}}\n";

    stdin.write_all(INIT).await.ok()?;
    let _ = wait_rpc_id(stdin, reader, 1, total_read).await?;
    stdin.write_all(INITED).await.ok()?;
    stdin.write_all(ACCT).await.ok()?;
    let acct_val = wait_rpc_id(stdin, reader, 2, total_read).await?;
    let (acct_state, plan, label) = parse_codex_account_identity(&acct_val);
    if acct_state != AiUsageState::Ready {
        return Some(unavailable_usage("Codex", acct_state, now_unix_sec));
    }
    stdin.write_all(LIMITS).await.ok()?;
    let limits_val = wait_rpc_id(stdin, reader, 3, total_read).await?;
    Some(parse_codex_usage(
        &limits_val,
        now_unix_sec,
        plan.as_deref(),
        label.as_deref(),
    ))
}

async fn query_codex_rpc(spec: &CodexLaunchSpec, now_unix_sec: i64) -> AiAccountUsage {
    let Some(mut pipes) = spawn_codex_child(spec) else {
        return unavailable_usage("Codex", AiUsageState::NotInstalled, now_unix_sec);
    };
    let stderr_task = tokio::spawn(drain_bounded_stderr(pipes.stderr));
    let mut reader = BufReader::new(pipes.stdout);
    let mut total_read = 0usize;
    let res =
        exchange_codex_rpc(&mut pipes.stdin, &mut reader, &mut total_read, now_unix_sec).await;
    let _ = pipes.child.kill().await;
    let _ = tokio::time::timeout(CODEX_STDERR_DRAIN_TIMEOUT, stderr_task).await;
    drop(pipes.job);
    res.unwrap_or_else(|| unavailable_usage("Codex", AiUsageState::Unavailable, now_unix_sec))
}

async fn drain_bounded_stderr(mut stderr: ChildStderr) {
    let mut buf = [0u8; 2048];
    let mut drained = 0usize;
    while drained < MAX_CODEX_LINE_BYTES {
        match stderr.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => drained = drained.saturating_add(n),
        }
    }
}

async fn read_bounded_rpc_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    total_read: &mut usize,
) -> Option<String> {
    let mut line_buf = Vec::with_capacity(4096);
    loop {
        let chunk = reader.fill_buf().await.ok()?;
        if chunk.is_empty() {
            break;
        }
        let newline_pos = chunk.iter().position(|&b| b == b'\n');
        let take_len = newline_pos.map_or(chunk.len(), |p| p + 1);
        let next_total = total_read.saturating_add(take_len);
        if next_total > MAX_CODEX_TOTAL_BYTES
            || line_buf.len().saturating_add(take_len) > MAX_CODEX_LINE_BYTES
        {
            return None;
        }
        line_buf.extend_from_slice(&chunk[..take_len]);
        *total_read = next_total;
        reader.consume(take_len);
        if newline_pos.is_some() {
            break;
        }
    }
    if line_buf.is_empty() {
        return None;
    }
    String::from_utf8(line_buf).ok()
}

async fn wait_rpc_id<R: AsyncBufRead + Unpin>(
    stdin: &mut ChildStdin,
    reader: &mut R,
    expected_id: i32,
    total_read: &mut usize,
) -> Option<serde_json::Value> {
    for _ in 0..128 {
        let Ok(Some(line)) = tokio::time::timeout(
            CODEX_STEP_TIMEOUT,
            read_bounded_rpc_line(reader, total_read),
        )
        .await
        else {
            return None;
        };
        match inspect_codex_rpc_line(line.trim_end(), expected_id).ok()? {
            CodexRpcLineAction::Ignore => {}
            CodexRpcLineAction::ReplyMethodNotFound(id_json) => {
                let reply = format!(
                    "{{\"jsonrpc\":\"2.0\",\"id\":{id_json},\"error\":{{\"code\":-32601,\"message\":\"Method not found\"}}}}\n"
                );
                let _ = stdin.write_all(reply.as_bytes()).await;
            }
            CodexRpcLineAction::ResponseResult(val) => return Some(val),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::AiUsageMonitorSettings;

    #[test]
    fn monitor_settings_without_pause_field_defaults_to_not_pausing() {
        let parsed: AiUsageMonitorSettings =
            serde_json::from_str(r#"{"enableCodex":true,"enableClaude":false,"allowOmp":true}"#)
                .unwrap();
        assert!(parsed.enable_codex);
        assert!(!parsed.pause_on_battery_saver);
    }
}
