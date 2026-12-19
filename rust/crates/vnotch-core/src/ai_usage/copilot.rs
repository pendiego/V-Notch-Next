//! GitHub Copilot limits from `gh api /copilot_internal/user` (the GitHub CLI's sign-in). Only percentages and
//! reset times are read; no token is handled here.

use serde_json::Value;

use super::{AiAccountUsage, AiQuotaWindow, AiUsageState};

/// Provider name shown by the AI page.
pub const COPILOT_PROVIDER: &str = "GitHub Copilot";
/// One month, the reset period of Copilot's quota buckets.
const MONTHLY_MINUTES: i32 = 43_200;

/// Parses a reset date (`RFC 3339`, or `YYYY-MM-DD` at 00:00 UTC) into Unix seconds.
fn parse_reset(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    let owned;
    let candidate = if trimmed.len() == 10 {
        owned = format!("{trimmed}T00:00:00Z");
        owned.as_str()
    } else {
        trimmed
    };
    candidate.parse::<jiff::Timestamp>().ok().map(|t| t.as_second())
}

/// One bucket of `quota_snapshots`; skipped when unlimited, without entitlement or without quota.
fn bucket(
    snapshots: &Value,
    key: &str,
    label_key: &str,
    top_reset: Option<i64>,
) -> Option<AiQuotaWindow> {
    let entry = snapshots.get(key)?;
    if entry.get("unlimited").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    if entry
        .get("has_quota")
        .and_then(Value::as_bool)
        .is_some_and(|has| !has)
    {
        return None;
    }
    if entry
        .get("entitlement")
        .and_then(Value::as_f64)
        .is_some_and(|value| value <= 0.0)
    {
        return None;
    }
    let remaining = entry.get("percent_remaining")?.as_f64()?;
    if !remaining.is_finite() {
        return None;
    }
    let resets_at = entry
        .get("quota_reset_date_utc")
        .and_then(Value::as_str)
        .and_then(parse_reset)
        .or(top_reset);
    Some(AiQuotaWindow {
        label_key: label_key.to_owned(),
        used_percent: (100.0 - remaining).clamp(0.0, 100.0),
        duration_minutes: Some(MONTHLY_MINUTES),
        resets_at_unix_sec: resets_at,
        bucket: Some("copilot".to_owned()),
    })
}

/// Parses the JSON printed by `gh api /copilot_internal/user`.
#[must_use]
pub fn parse_copilot_user(json: &str, now_unix_sec: i64) -> AiAccountUsage {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return AiAccountUsage::with_state(COPILOT_PROVIDER, AiUsageState::Unavailable);
    };
    let Some(snapshots) = root.get("quota_snapshots") else {
        return AiAccountUsage::with_state(COPILOT_PROVIDER, AiUsageState::Unavailable);
    };
    let top_reset = root
        .get("quota_reset_date_utc")
        .and_then(Value::as_str)
        .and_then(parse_reset);
    let mut windows = Vec::new();
    for (key, label_key) in [
        ("premium_interactions", "aiUsage.copilotPremium"),
        ("chat", "aiUsage.copilotChat"),
        ("completions", "aiUsage.copilotCompletions"),
    ] {
        if let Some(window) = bucket(snapshots, key, label_key, top_reset) {
            windows.push(window);
        }
    }
    if windows.is_empty() {
        return AiAccountUsage::with_state(COPILOT_PROVIDER, AiUsageState::NoQuota);
    }
    AiAccountUsage {
        provider: COPILOT_PROVIDER.to_owned(),
        state: AiUsageState::Ready,
        updated_at_unix_sec: Some(now_unix_sec),
        windows,
        plan: root
            .get("copilot_plan")
            .and_then(Value::as_str)
            .map(str::to_owned),
        account_label: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "copilot_plan": "individual_pro",
      "quota_reset_date_utc": "2026-10-19T00:00:00Z",
      "quota_snapshots": {
        "premium_interactions": {"has_quota": true, "entitlement": 300, "unlimited": false, "percent_remaining": 73.5},
        "chat": {"has_quota": true, "entitlement": 100, "unlimited": true, "percent_remaining": 100},
        "completions": {"has_quota": true, "entitlement": 0, "unlimited": false, "percent_remaining": 100}
      }
    }"#;

    #[test]
    fn reads_premium_window_and_skips_unlimited_or_empty_buckets() {
        let usage = parse_copilot_user(SAMPLE, 1_790_000_000);
        assert_eq!(usage.state, AiUsageState::Ready);
        assert_eq!(usage.plan.as_deref(), Some("individual_pro"));
        assert_eq!(usage.windows.len(), 1);
        let window = &usage.windows[0];
        assert_eq!(window.label_key, "aiUsage.copilotPremium");
        assert_eq!(window.used_percent, 26.5);
        assert_eq!(window.duration_minutes, Some(MONTHLY_MINUTES));
        assert_eq!(window.resets_at_unix_sec, Some(1_792_368_000));
    }

    #[test]
    fn all_buckets_unlimited_is_no_quota() {
        let json = r#"{"quota_snapshots":{"premium_interactions":{"unlimited":true},"chat":{"has_quota":false}}}"#;
        assert_eq!(
            parse_copilot_user(json, 1).state,
            AiUsageState::NoQuota
        );
    }

    #[test]
    fn invalid_json_is_unavailable() {
        assert_eq!(
            parse_copilot_user("{", 1).state,
            AiUsageState::Unavailable
        );
    }
}
