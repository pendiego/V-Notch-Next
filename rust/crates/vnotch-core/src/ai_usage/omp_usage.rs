//! Provider limits from the `omp usage --json` report of OMP (Oh My Pi), so people who use OMP instead of Claude
//! Code's status line or the Codex CLI still see their limits. OMP already holds the sign-in and the refresh, so
//! the report carries no credential: only percentages, reset times and plan names.

use serde_json::Value;

use super::{AiAccountUsage, AiQuotaWindow, AiUsageState};

/// Largest `omp usage --json` output the monitor reads.
pub const MAX_OMP_USAGE_BYTES: usize = 512 * 1024;

/// Provider whose report is read from OMP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OmpProvider {
    /// Anthropic Claude (OMP provider id `anthropic`).
    Claude,
    /// `OpenAI` Codex (OMP provider id `openai-codex`).
    Codex,
    /// OpenCode Go (OMP provider id `opencode-go`).
    OpencodeGo,
}

impl OmpProvider {
    /// The provider id `omp usage --provider` takes.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Claude => "anthropic",
            Self::Codex => "openai-codex",
            Self::OpencodeGo => "opencode-go",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::OpencodeGo => "OpenCode Go",
        }
    }

    /// The window's localization key and bucket for OMP window id `window_id` (`5h`, `7d`), matching what the
    /// provider's own source reports.
    fn label(self, window_id: &str) -> Option<(&'static str, Option<String>)> {
        match (self, window_id) {
            (Self::Claude, "5h") => Some(("aiUsage.fiveHour", None)),
            (Self::Claude, "7d") => Some(("aiUsage.sevenDay", None)),
            (Self::Codex, "5h") => Some(("aiUsage.primary", Some("codex".to_owned()))),
            (Self::Codex, "7d") => Some(("aiUsage.secondary", Some("codex".to_owned()))),
            (Self::OpencodeGo, "5h") => Some(("aiUsage.fiveHour", None)),
            (Self::OpencodeGo, "7d") => Some(("aiUsage.sevenDay", None)),
            _ => None,
        }
    }
}

fn window_from_limit(
    provider: OmpProvider,
    limit: &Value,
    now_unix_sec: i64,
) -> Option<AiQuotaWindow> {
    // Tiered limits (a model family's own weekly cap) are not the account windows.
    if limit.pointer("/scope/tier").is_some() {
        return None;
    }
    let window = limit.get("window")?;
    let (label_key, bucket) = provider.label(window.get("id")?.as_str()?)?;
    let amount = limit.get("amount")?;
    if amount.get("unit").and_then(Value::as_str) != Some("percent") {
        return None;
    }
    let used = amount.get("usedFraction")?.as_f64()? * 100.0;
    if !used.is_finite() {
        return None;
    }
    let resets_at = window
        .get("resetsAt")
        .and_then(Value::as_i64)
        .map(|ms| ms / 1000);
    // A window that already reset reports nothing until the provider sends the next one.
    if resets_at.is_some_and(|at| at <= now_unix_sec) {
        return None;
    }
    Some(AiQuotaWindow {
        label_key: label_key.to_owned(),
        used_percent: used.clamp(0.0, 100.0),
        duration_minutes: window
            .get("durationMs")
            .and_then(Value::as_i64)
            .and_then(|ms| i32::try_from(ms / 60_000).ok()),
        resets_at_unix_sec: resets_at,
        bucket,
    })
}

fn report_windows(report: &Value, provider: OmpProvider, now_unix_sec: i64) -> Vec<AiQuotaWindow> {
    report
        .get("limits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|limit| window_from_limit(provider, limit, now_unix_sec))
        .collect()
}

/// Ready with windows; without them `NoQuota` for Claude and `Unavailable` for Codex and OpenCode Go.
fn window_state(provider: OmpProvider, no_windows: bool) -> AiUsageState {
    match (no_windows, provider) {
        (false, _) => AiUsageState::Ready,
        (true, OmpProvider::Claude) => AiUsageState::NoQuota,
        (true, OmpProvider::Codex | OmpProvider::OpencodeGo) => AiUsageState::Unavailable,
    }
}

/// Reads `provider`'s limits from an `omp usage --json` document.
///
/// With several accounts for the provider, the one with the most windows (then the newest) is used. `None` when
/// the report has no entry for the provider; an entry without usable windows is `NoQuota` for Claude and
/// `Unavailable` for Codex and OpenCode Go.
#[must_use]
pub fn parse_omp_usage(
    root: &Value,
    provider: OmpProvider,
    now_unix_sec: i64,
) -> Option<AiAccountUsage> {
    let mut best: Option<(Vec<AiQuotaWindow>, i64, &Value)> = None;
    for report in root.get("reports")?.as_array()? {
        if report.get("provider").and_then(Value::as_str) != Some(provider.id()) {
            continue;
        }
        let windows = report_windows(report, provider, now_unix_sec);
        let fetched = report
            .get("fetchedAt")
            .and_then(Value::as_i64)
            .map_or(0, |ms| ms / 1000);
        if best
            .as_ref()
            .is_none_or(|(w, f, _)| (windows.len(), fetched) > (w.len(), *f))
        {
            best = Some((windows, fetched, report));
        }
    }
    let (windows, fetched, report) = best?;
    // OpenCode Go's `planType` repeats the provider name, so it has no plan line.
    let plan_key = match provider {
        OmpProvider::Claude => Some("subscriptionPlan"),
        OmpProvider::Codex => Some("planType"),
        OmpProvider::OpencodeGo => None,
    };
    Some(AiAccountUsage {
        provider: provider.name().to_owned(),
        state: window_state(provider, windows.is_empty()),
        updated_at_unix_sec: Some(fetched),
        windows,
        plan: plan_key
            .and_then(|key| report.pointer(&format!("/metadata/{key}")))
            .and_then(Value::as_str)
            .map(str::to_owned),
        account_label: None,
    })
}

/// A bridge sample newer than this is trusted over OMP's report: Claude Code is being used right now.
const BRIDGE_FRESH_SECS: i64 = 600;

/// Whether Claude Code's bridge sample is not a live session, so OMP's report is worth asking for.
#[must_use]
pub fn claude_needs_omp(bridge: &AiAccountUsage, now_unix_sec: i64) -> bool {
    !(bridge.state == AiUsageState::Ready
        && bridge
            .updated_at_unix_sec
            .is_some_and(|at| now_unix_sec - at <= BRIDGE_FRESH_SECS))
}

/// Whether the Codex CLI cannot answer (not installed, signed out or unavailable), so OMP's report is worth
/// asking for.
#[must_use]
pub const fn codex_needs_omp(cli: &AiAccountUsage) -> bool {
    matches!(
        cli.state,
        AiUsageState::NotInstalled | AiUsageState::SignedOut | AiUsageState::Unavailable
    )
}

/// Chooses Claude's usage between Claude Code's bridge sample and OMP's report: a fresh bridge sample wins (it
/// is the live session), then OMP's data, then whatever the bridge says (waiting, no quota, or an old sample).
#[must_use]
pub fn choose_claude_usage(
    bridge: AiAccountUsage,
    omp: Option<AiAccountUsage>,
    now_unix_sec: i64,
) -> AiAccountUsage {
    match omp {
        Some(omp)
            if claude_needs_omp(&bridge, now_unix_sec) && omp.state == AiUsageState::Ready =>
        {
            omp
        }
        _ => bridge,
    }
}

/// Chooses Codex's usage between the Codex CLI and OMP's report: OMP fills in only when the CLI cannot answer.
#[must_use]
pub fn choose_codex_usage(cli: AiAccountUsage, omp: Option<AiAccountUsage>) -> AiAccountUsage {
    match omp {
        Some(omp) if codex_needs_omp(&cli) && omp.state == AiUsageState::Ready => omp,
        _ => cli,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_491_200;

    fn report() -> Value {
        serde_json::json!({ "reports": [
            { "provider": "openai-codex", "fetchedAt": 1_796_491_081_114_i64,
              "limits": [
                { "id": "openai-codex:primary", "scope": {"windowId": "5h"},
                  "window": {"id": "5h", "durationMs": 18_000_000, "resetsAt": 1_796_509_083_000_i64},
                  "amount": {"usedFraction": 0.14, "unit": "percent"}, "status": "ok" },
                { "id": "openai-codex:secondary", "scope": {"windowId": "7d"},
                  "window": {"id": "7d", "durationMs": 604_800_000, "resetsAt": 1_796_904_251_000_i64},
                  "amount": {"usedFraction": 0.33, "unit": "percent"}, "status": "ok" } ],
              "metadata": { "planType": "team" } },
            { "provider": "anthropic", "fetchedAt": 1_796_491_157_219_i64,
              "limits": [
                { "id": "anthropic:5h", "scope": {"windowId": "5h", "shared": true},
                  "window": {"id": "5h", "durationMs": 18_000_000, "resetsAt": 1_796_509_200_000_i64},
                  "amount": {"usedFraction": 0.15, "unit": "percent"}, "status": "ok" },
                { "id": "anthropic:7d", "scope": {"windowId": "7d", "shared": true},
                  "window": {"id": "7d", "durationMs": 604_800_000, "resetsAt": 1_796_752_800_000_i64},
                  "amount": {"usedFraction": 0.25, "unit": "percent"}, "status": "ok" },
                { "id": "anthropic:7d:fable", "scope": {"windowId": "7d", "tier": "fable"},
                  "window": {"id": "7d", "durationMs": 604_800_000, "resetsAt": 1_796_752_800_000_i64},
                  "amount": {"usedFraction": 0.02, "unit": "percent"}, "status": "ok" } ],
              "metadata": { "subscriptionPlan": "Team 5x" } } ] })
    }

    #[test]
    fn claude_windows_match_the_bridge_conventions_and_skip_tiers() {
        let usage = parse_omp_usage(&report(), OmpProvider::Claude, NOW).unwrap();
        assert_eq!(usage.state, AiUsageState::Ready);
        assert_eq!(usage.plan.as_deref(), Some("Team 5x"));
        assert_eq!(usage.updated_at_unix_sec, Some(1_796_491_157));
        let keys: Vec<_> = usage.windows.iter().map(|w| w.label_key.as_str()).collect();
        assert_eq!(keys, ["aiUsage.fiveHour", "aiUsage.sevenDay"]);
        assert!((usage.windows[0].used_percent - 15.0).abs() < 1e-9);
        assert_eq!(usage.windows[0].duration_minutes, Some(300));
        assert_eq!(usage.windows[1].resets_at_unix_sec, Some(1_796_752_800));
    }

    #[test]
    fn codex_windows_use_primary_secondary_and_the_codex_bucket() {
        let usage = parse_omp_usage(&report(), OmpProvider::Codex, NOW).unwrap();
        assert_eq!(usage.windows[0].label_key, "aiUsage.primary");
        assert_eq!(usage.windows[1].label_key, "aiUsage.secondary");
        assert_eq!(usage.windows[1].bucket.as_deref(), Some("codex"));
        assert_eq!(usage.plan.as_deref(), Some("team"));
    }

    #[test]
    fn claude_source_priority_is_fresh_bridge_then_omp_then_bridge_state() {
        let omp = parse_omp_usage(&report(), OmpProvider::Claude, NOW);
        let sample = |state, at| AiAccountUsage {
            provider: "Claude".to_owned(),
            state,
            updated_at_unix_sec: Some(at),
            windows: Vec::new(),
            plan: None,
            account_label: None,
        };
        let live = sample(AiUsageState::Ready, NOW - 30);
        assert_eq!(choose_claude_usage(live.clone(), omp.clone(), NOW), live);
        let old = sample(AiUsageState::Ready, NOW - 3600);
        assert_eq!(
            choose_claude_usage(old.clone(), omp.clone(), NOW),
            omp.clone().unwrap()
        );
        let waiting = sample(AiUsageState::Waiting, NOW);
        assert_eq!(
            choose_claude_usage(waiting.clone(), omp.clone(), NOW),
            omp.unwrap()
        );
        assert_eq!(choose_claude_usage(waiting.clone(), None, NOW), waiting);
        let no_quota = parse_omp_usage(
            &serde_json::json!({"reports": [{"provider": "anthropic"}]}),
            OmpProvider::Claude,
            NOW,
        );
        assert_eq!(choose_claude_usage(old.clone(), no_quota, NOW), old);
    }

    #[test]
    fn codex_cli_wins_unless_it_cannot_answer() {
        let omp = parse_omp_usage(&report(), OmpProvider::Codex, NOW);
        let cli = |state| AiAccountUsage::with_state("Codex", state);
        assert_eq!(
            choose_codex_usage(cli(AiUsageState::Ready), omp.clone()),
            cli(AiUsageState::Ready)
        );
        assert_eq!(
            choose_codex_usage(cli(AiUsageState::NotInstalled), omp.clone()),
            omp.clone().unwrap()
        );
        assert_eq!(
            choose_codex_usage(cli(AiUsageState::Unsupported), omp),
            cli(AiUsageState::Unsupported)
        );
    }

    #[test]
    fn expired_windows_and_missing_providers_are_not_data() {
        // The 5 h Claude window reset before `later`; only the weekly one is left.
        let later = 1_796_509_300;
        let usage = parse_omp_usage(&report(), OmpProvider::Claude, later).unwrap();
        assert_eq!(usage.windows.len(), 1);
        let none = parse_omp_usage(
            &serde_json::json!({"reports": []}),
            OmpProvider::Claude,
            NOW,
        );
        assert!(none.is_none());
        let empty = serde_json::json!({"reports": [{"provider": "anthropic", "limits": []}]});
        assert_eq!(
            parse_omp_usage(&empty, OmpProvider::Claude, NOW)
                .unwrap()
                .state,
            AiUsageState::NoQuota
        );
        assert_eq!(
            parse_omp_usage(&serde_json::json!({}), OmpProvider::Claude, NOW),
            None
        );
    }
    #[test]
    fn opencode_go_windows_drop_the_monthly_limit_and_have_no_plan() {
        let report = serde_json::json!({ "reports": [{
            "provider": "opencode-go", "fetchedAt": 1_797_626_048_235_i64,
            "limits": [
                { "id": "rolling-5h", "label": "5 Hour limit",
                  "scope": {"provider": "opencode-go", "windowId": "5h", "shared": true},
                  "window": {"id": "5h", "label": "5 Hour", "resetsAt": 1_797_640_793_000_i64, "durationMs": 18_000_000},
                  "amount": {"used": 0, "usedFraction": 0.0, "remainingFraction": 1.0, "unit": "percent", "limit": null},
                  "status": "ok" },
                { "id": "weekly", "label": "Weekly limit",
                  "scope": {"provider": "opencode-go", "windowId": "7d", "shared": true},
                  "window": {"id": "7d", "label": "Weekly", "resetsAt": 1_797_811_200_000_i64, "durationMs": 604_800_000},
                  "amount": {"used": 0, "usedFraction": 0.0, "remainingFraction": 1.0, "unit": "percent"},
                  "status": "ok" },
                { "id": "monthly", "label": "Monthly limit",
                  "scope": {"provider": "opencode-go", "windowId": "monthly", "shared": true},
                  "window": {"id": "monthly", "label": "Monthly", "resetsAt": 1_800_301_037_000_i64},
                  "amount": {"used": 0, "usedFraction": 0.0, "remainingFraction": 1.0, "unit": "percent"},
                  "status": "ok" } ],
            "metadata": {"planType": "OpenCode Go", "endpoint": "https://opencode.ai/zen/go/v1/usage", "credentialId": 6}
        }] });
        let usage = parse_omp_usage(&report, OmpProvider::OpencodeGo, 1_797_626_048).unwrap();
        assert_eq!(usage.provider, "OpenCode Go");
        assert_eq!(usage.state, AiUsageState::Ready);
        assert_eq!(usage.plan, None);
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].label_key, "aiUsage.fiveHour");
        assert_eq!(usage.windows[1].label_key, "aiUsage.sevenDay");
        assert!((usage.windows[0].used_percent - 0.0).abs() < 1e-9);
        assert_eq!(usage.windows[0].duration_minutes, Some(300));
        assert_eq!(usage.windows[1].duration_minutes, Some(10_080));
    }

}
