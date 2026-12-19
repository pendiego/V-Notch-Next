//! The capture worker: follows the system clipboard, stores each settled copy, and runs the
//! retention pass that expires sensitive entries and prunes old history.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::clipboard::exclusions::is_excluded_app;
use vnotch_core::clipboard::model::ClipboardPolicy;
use vnotch_core::settings::model::NotchSettings;

use super::store_jobs::{Ctx, ImportMode, Reply, import};
use crate::clipboard_win32::{self, CaptureKinds, Read};
use crate::settings_ui::live;

/// Retries of a busy clipboard (`ClipboardRetry.RetryCount`).
const RETRY_COUNT: u32 = 10;
/// Longest settle delay honoured, so shutdown is never held up by the setting.
const MAX_SETTLE: Duration = Duration::from_secs(2);
/// Retention pass while sensitive entries expire (`RetentionTick` every second).
const SENSITIVE_TICK: Duration = Duration::from_secs(1);
/// Retention pass otherwise (hourly).
const PRUNE_TICK: Duration = Duration::from_secs(3600);

/// Work for the capture worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// The system clipboard changed; capture it once the copy has settled.
    Clipboard,
    /// Ends the worker.
    Stop,
}

/// Delay before retry `retry` of a busy clipboard (`ClipboardRetry.DelayMilliseconds`).
const fn retry_delay(retry: u32) -> Duration {
    let shift = if retry > 3 { 3 } else { retry };
    let ms = 30u64 << shift;
    Duration::from_millis(if ms > 240 { 240 } else { ms })
}

/// Capture settings read from the live settings on every copy.
struct Config {
    kinds: CaptureKinds,
    settle: Duration,
    auto_delete_sensitive: bool,
    excluded_apps: String,
    policy: ClipboardPolicy,
}

impl Config {
    fn now() -> Self {
        let cfg: std::sync::Arc<NotchSettings> = live::current();
        Self {
            kinds: match cfg.clipboard_capture_mode.as_str() {
                "off" => CaptureKinds { text: false, images: false, files: false },
                "text" => CaptureKinds { text: true, images: false, files: false },
                "media" => CaptureKinds { text: false, images: true, files: true },
                _ => CaptureKinds { text: true, images: true, files: true },
            },
            settle: Duration::from_millis(cfg.clipboard_capture_delay.max(0) as u64)
                .min(MAX_SETTLE),
            auto_delete_sensitive: cfg.clipboard_auto_delete_sensitive,
            excluded_apps: cfg.clipboard_excluded_apps.clone(),
            policy: policy_from(&cfg),
        }
    }
}

/// The store policy the live settings ask for: the history quota and sensitive-entry deletion.
pub(super) fn policy_from(s: &NotchSettings) -> ClipboardPolicy {
    ClipboardPolicy {
        auto_delete_sensitive: s.clipboard_auto_delete_sensitive,
        allow_network_artwork: false,
        ..ClipboardPolicy::default()
    }
    .with_quota(
        s.clipboard_max_entries,
        s.clipboard_max_size_mb,
        s.clipboard_retention_days,
    )
}

/// Follows clipboard updates until [`Signal::Stop`].
pub(super) fn run(ctx: &Ctx<'_>, signals: &Receiver<Signal>) {
    let mut last_seen = 0u32;
    let mut applied: Option<ClipboardPolicy> = None;
    let mut next_prune = Instant::now() + PRUNE_TICK;
    loop {
        let cfg = Config::now();
        if applied != Some(cfg.policy) {
            apply_policy(ctx, cfg.policy);
            applied = Some(cfg.policy);
            // A smaller quota applies now, not at the next hourly pass.
            next_prune = Instant::now();
        }
        // Never sleep longer than a tick: a setting changed meanwhile (quota, delay, kinds) is read within a second.
        let wait = if cfg.auto_delete_sensitive {
            SENSITIVE_TICK
        } else {
            next_prune
                .saturating_duration_since(Instant::now())
                .min(SENSITIVE_TICK)
        };
        match signals.recv_timeout(wait) {
            Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Signal::Clipboard) => {
                // `cfg` is as old as the wait: the copy follows the settings of the moment it settles.
                if !settle(signals, Config::now().settle) {
                    return;
                }
                capture_current(ctx, &Config::now(), &mut last_seen);
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if cfg.auto_delete_sensitive || Instant::now() >= next_prune {
            prune(ctx);
            if Instant::now() >= next_prune {
                next_prune = Instant::now() + PRUNE_TICK;
            }
        }
    }
}

/// Waits until no update arrived for `delay`, so a burst of updates becomes one capture of the
/// final content (the C# debounce timer). Returns `false` when the worker must stop.
fn settle(signals: &Receiver<Signal>, delay: Duration) -> bool {
    loop {
        match signals.recv_timeout(delay) {
            Ok(Signal::Clipboard) => {}
            Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => return true,
        }
    }
}

fn apply_policy(ctx: &Ctx<'_>, policy: ClipboardPolicy) {
    if let Err(e) = ctx.host.set_policy(policy) {
        crate::log::error("CLIPBOARD", &format!("policy not applied: {e}"));
    }
}

fn prune(ctx: &Ctx<'_>) {
    match ctx.host.prune(false) {
        Ok(0) => {}
        Ok(_) => {
            ctx.shared.generation.fetch_add(1, Ordering::AcqRel);
        }
        Err(e) => crate::log::error("CLIPBOARD", &format!("retention failed: {e}")),
    }
}

/// Whether `sequence` is no longer worth reading: another copy replaced it, or it is this
/// process's own write.
fn superseded(ctx: &Ctx<'_>, sequence: u32) -> bool {
    ctx.shared.writing.load(Ordering::Acquire)
        || ctx.shared.own_sequence.load(Ordering::Acquire) == sequence
        || clipboard_win32::sequence() != sequence
}

/// Reads and stores the clipboard content of the current sequence, retrying while another process
/// holds the clipboard (`CaptureAsync`). Copies from excluded apps are read past and not stored.
fn capture_current(ctx: &Ctx<'_>, cfg: &Config, last_seen: &mut u32) {
    let sequence = clipboard_win32::sequence();
    if sequence == 0 || sequence == *last_seen || superseded(ctx, sequence) {
        return;
    }
    *last_seen = sequence;
    for retry in 0..=RETRY_COUNT {
        if superseded(ctx, sequence) {
            return;
        }
        match clipboard_win32::read_capture(cfg.kinds) {
            Read::Busy if retry < RETRY_COUNT => thread::sleep(retry_delay(retry)),
            Read::Busy | Read::Skip => return,
            Read::TooLarge => {
                let _ = ctx.replies.send(Reply::Status("clipboard.readError"));
                return;
            }
            Read::Capture(capture) => {
                if is_excluded_app(
                    &cfg.excluded_apps,
                    &capture.source_app,
                    &capture.source_executable,
                ) {
                    return;
                }
                if !superseded(ctx, sequence) {
                    import(ctx, *capture, ImportMode::Clipboard);
                }
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::retry_delay;
    use std::time::Duration;

    #[test]
    fn retry_delays_double_up_to_240ms() {
        let ms: Vec<Duration> = (0..6).map(retry_delay).collect();
        assert_eq!(ms, [30, 60, 120, 240, 240, 240].map(Duration::from_millis));
    }
}
