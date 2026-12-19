//! OpenCode Go limits from the account usage endpoint (`opencode.ai/zen/go/v1/usage`), so users without OMP
//! still see their quota running on the opencode CLI's API key.

use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::{AiAccountUsage, AiQuotaWindow, AiUsageState};

/// Provider name shown by the AI page.
pub const OPENCODE_GO_PROVIDER: &str = "OpenCode Go";
/// Largest `auth.json` file read from the opencode CLI data directory.
pub const MAX_OPENCODE_AUTH_BYTES: usize = 64 * 1024;
const FIVE_HOUR_MINUTES: i32 = 300;
const WEEKLY_MINUTES: i32 = 10_080;

/// The opencode CLI API key for OpenCode Go: the `opencode-go` entry first, then the Zen `opencode` one.
/// Only an `api` credential with a non-empty key counts; OAuth entries are ignored.
#[must_use]
pub fn opencode_api_key(auth: &Value) -> Option<String> {
    ["opencode-go", "opencode"].iter().find_map(|provider| {
        let entry = auth.get(*provider)?;
        if entry.get("type").and_then(Value::as_str) != Some("api") {
            return None;
        }
        let key = entry.get("key").and_then(Value::as_str)?.trim();
        (!key.is_empty()).then(|| key.to_owned())
    })
}

/// The key in `opencode auth export` JSON: the `opencode-go` entry first, then `opencode`; only
/// `type: "key"` values.
#[must_use]
pub fn opencode_export_key(export: &Value) -> Option<String> {
    let entries = export.as_array()?;
    let key_of = |entry: &Value| -> Option<String> {
        if entry.get("value")?.get("type").and_then(Value::as_str) != Some("key") {
            return None;
        }
        let key = entry.get("value")?.get("key").and_then(Value::as_str)?.trim();
        (!key.is_empty()).then(|| key.to_owned())
    };
    ["opencode-go", "opencode"].iter().find_map(|id| {
        entries
            .iter()
            .find(|entry| entry.get("integrationID").and_then(Value::as_str) == Some(*id))
            .and_then(key_of)
    })
}

/// One window of the usage payload: a percent `0..=100`, a known status and a future RFC 3339 reset time.
fn window(
    usage: &Value,
    key: &str,
    label_key: &str,
    minutes: i32,
    now_unix_sec: i64,
) -> Option<AiQuotaWindow> {
    let entry = usage.get(key)?;
    let percent = entry.get("percent")?.as_f64()?;
    if !percent.is_finite() {
        return None;
    }
    if !matches!(
        entry.get("status").and_then(Value::as_str),
        Some("ok" | "rate-limited")
    ) {
        return None;
    }
    let resets_at = entry
        .get("resetsAt")?
        .as_str()?
        .parse::<jiff::Timestamp>()
        .ok()?
        .as_second();
    if resets_at <= now_unix_sec {
        return None;
    }
    Some(AiQuotaWindow {
        label_key: label_key.to_owned(),
        used_percent: percent.clamp(0.0, 100.0),
        duration_minutes: Some(minutes),
        resets_at_unix_sec: Some(resets_at),
        bucket: None,
    })
}

/// Parses a `GET /zen/go/v1/usage` response into OpenCode Go's 5 h and weekly windows.
///
/// All-or-nothing: a missing, malformed or already-reset window returns `None` so the monitor keeps its last good
/// report instead of showing a partial one. The monthly window is not mapped.
#[must_use]
pub fn parse_opencode_go_usage(payload: &Value, now_unix_sec: i64) -> Option<AiAccountUsage> {
    let usage = payload.get("usage")?;
    let rolling = window(
        usage,
        "rolling",
        "aiUsage.fiveHour",
        FIVE_HOUR_MINUTES,
        now_unix_sec,
    )?;
    let weekly = window(
        usage,
        "weekly",
        "aiUsage.sevenDay",
        WEEKLY_MINUTES,
        now_unix_sec,
    )?;
    Some(AiAccountUsage {
        provider: OPENCODE_GO_PROVIDER.to_owned(),
        state: AiUsageState::Ready,
        updated_at_unix_sec: Some(now_unix_sec),
        windows: vec![rolling, weekly],
        plan: None,
        account_label: None,
    })
}

/// What one direct OpenCode Go lookup produced, before it is cached.
#[derive(Debug)]
pub enum OpenCodeDirect {
    /// Fresh limits.
    Usage(AiAccountUsage),
    /// The endpoint rejected the key (401/403).
    SignedOut,
    /// No usable credential: `NotInstalled` without OMP, `Unavailable` with OMP installed.
    Missing(AiUsageState),
    /// Network, timeout or parse failure.
    Transient,
}

fn unavailable(state: AiUsageState, now_unix_sec: i64) -> AiAccountUsage {
    AiAccountUsage {
        provider: OPENCODE_GO_PROVIDER.to_owned(),
        state,
        updated_at_unix_sec: Some(now_unix_sec),
        windows: Vec::new(),
        plan: None,
        account_label: None,
    }
}

/// Applies one direct lookup to the last good usage: a transient failure keeps serving it, while any credential
/// outcome (signed out, missing key) clears it so a removed account does not stay on screen.
#[must_use]
pub fn apply_opencode_go_result(
    last_good: &mut Option<AiAccountUsage>,
    outcome: OpenCodeDirect,
    now_unix_sec: i64,
) -> AiAccountUsage {
    match outcome {
        OpenCodeDirect::Usage(usage) => {
            *last_good = Some(usage.clone());
            usage
        }
        OpenCodeDirect::SignedOut => {
            *last_good = None;
            unavailable(AiUsageState::SignedOut, now_unix_sec)
        }
        OpenCodeDirect::Missing(state) => {
            *last_good = None;
            unavailable(state, now_unix_sec)
        }
        OpenCodeDirect::Transient => last_good
            .clone()
            .unwrap_or_else(|| unavailable(AiUsageState::Unavailable, now_unix_sec)),
    }
}

/// A random session id for the `x-opencode-session` header, stable for this process.
///
/// shortcut: per-process session id, persist if OpenCode starts rejecting.
#[must_use]
pub fn opencode_session_id() -> String {
    static ID: LazyLock<String> = LazyLock::new(|| {
        let mut bytes = [0_u8; 16];
        if getrandom::fill(&mut bytes).is_err() {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            bytes.copy_from_slice(&nanos.to_le_bytes());
        }
        // UUID v4 version and variant bits.
        bytes[6] = (bytes[6] & 0x0F) | 0x40;
        bytes[8] = (bytes[8] & 0x3F) | 0x80;
        let hex = |bytes: &[u8]| -> String {
            bytes.iter().map(|b| format!("{b:02x}")).collect()
        };
        format!(
            "{}-{}-{}-{}-{}",
            hex(&bytes[0..4]),
            hex(&bytes[4..6]),
            hex(&bytes[6..8]),
            hex(&bytes[8..10]),
            hex(&bytes[10..16])
        )
    });
    ID.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 0;

    fn payload(rolling_percent: f64, weekly_percent: f64) -> Value {
        serde_json::json!({
            "usage": {
                "rolling": {
                    "percent": rolling_percent,
                    "status": "ok",
                    "resetsAt": "1970-01-01T05:00:00Z"
                },
                "weekly": {
                    "percent": weekly_percent,
                    "status": "rate-limited",
                    "resetsAt": "1970-01-07T00:00:00Z"
                },
                "monthly": {
                    "percent": 10,
                    "status": "ok",
                    "resetsAt": "1970-02-01T00:00:00Z"
                }
            }
        })
    }

    #[test]
    fn api_key_prefers_opencode_go_and_ignores_oauth_or_blank_keys() {
        let auth = serde_json::json!({
            "opencode": {"type": "api", "key": "zen-key"},
            "opencode-go": {"type": "api", "key": "  go-key  "}
        });
        assert_eq!(opencode_api_key(&auth).as_deref(), Some("go-key"));
        let zen_only = serde_json::json!({
            "opencode-go": {"type": "oauth", "access": "token"},
            "opencode": {"type": "api", "key": "zen-key"}
        });
        assert_eq!(opencode_api_key(&zen_only).as_deref(), Some("zen-key"));
        let blank = serde_json::json!({"opencode-go": {"type": "api", "key": "  "}});
        assert_eq!(opencode_api_key(&blank), None);
        assert_eq!(opencode_api_key(&serde_json::json!({})), None);
    }

    #[test]
    fn export_key_reads_the_opencode_integration() {
        let export = serde_json::json!([
            {"id": "cred_1", "integrationID": "other", "label": "Other", "active": true,
             "value": {"type": "key", "key": "other-key"}},
            {"id": "cred_2", "integrationID": "opencode", "label": "OpenCode", "active": true,
             "value": {"type": "key", "key": "oc_sk_test"}}
        ]);
        assert_eq!(opencode_export_key(&export).as_deref(), Some("oc_sk_test"));
        let oauth_only = serde_json::json!([
            {"integrationID": "opencode", "value": {"type": "oauth", "access": "token"}}
        ]);
        assert_eq!(opencode_export_key(&oauth_only), None);
        assert_eq!(opencode_export_key(&serde_json::json!({})), None);
    }

    #[test]
    fn usage_parses_five_hour_and_weekly_and_drops_monthly() {
        let usage = parse_opencode_go_usage(&payload(40.0, 75.0), NOW).unwrap();
        assert_eq!(usage.provider, "OpenCode Go");
        assert_eq!(usage.state, AiUsageState::Ready);
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].label_key, "aiUsage.fiveHour");
        assert!((usage.windows[0].used_percent - 40.0).abs() < 1e-9);
        assert_eq!(usage.windows[0].duration_minutes, Some(300));
        assert_eq!(usage.windows[0].resets_at_unix_sec, Some(5 * 3600));
        assert_eq!(usage.windows[1].label_key, "aiUsage.sevenDay");
        assert!((usage.windows[1].used_percent - 75.0).abs() < 1e-9);
        assert_eq!(usage.windows[1].duration_minutes, Some(10_080));
        assert_eq!(usage.windows[1].resets_at_unix_sec, Some(6 * 86_400));
    }

    #[test]
    fn malformed_missing_or_reset_windows_return_none() {
        let mut partial = payload(10.0, 20.0);
        partial["usage"].as_object_mut().unwrap().remove("weekly");
        assert!(parse_opencode_go_usage(&partial, NOW).is_none());
        let mut bad_status = payload(10.0, 20.0);
        bad_status["usage"]["rolling"]["status"] = "weird".into();
        assert!(parse_opencode_go_usage(&bad_status, NOW).is_none());
        let mut bad_percent = payload(10.0, 20.0);
        bad_percent["usage"]["weekly"]["percent"] = "20".into();
        assert!(parse_opencode_go_usage(&bad_percent, NOW).is_none());
        let mut bad_reset = payload(10.0, 20.0);
        bad_reset["usage"]["rolling"]["resetsAt"] = "not-a-date".into();
        assert!(parse_opencode_go_usage(&bad_reset, NOW).is_none());
        assert!(parse_opencode_go_usage(&payload(10.0, 20.0), 5 * 3600).is_none());
        assert!(parse_opencode_go_usage(&serde_json::json!({}), NOW).is_none());
    }

    #[test]
    fn removing_the_key_clears_the_last_good_usage() {
        let mut last_good = None;
        let usage = parse_opencode_go_usage(&payload(10.0, 20.0), NOW).unwrap();
        let first = apply_opencode_go_result(&mut last_good, OpenCodeDirect::Usage(usage), 100);
        assert_eq!(first.state, AiUsageState::Ready);
        let kept = apply_opencode_go_result(&mut last_good, OpenCodeDirect::Transient, 200);
        assert_eq!(kept.state, AiUsageState::Ready);
        let gone = apply_opencode_go_result(
            &mut last_good,
            OpenCodeDirect::Missing(AiUsageState::Unavailable),
            300,
        );
        assert_eq!(gone.state, AiUsageState::Unavailable);
        assert!(last_good.is_none());
        let still = apply_opencode_go_result(&mut last_good, OpenCodeDirect::Transient, 400);
        assert_eq!(still.state, gone.state);
        assert!(still.windows.is_empty());
    }

    #[test]
    fn percent_is_clamped_and_session_id_is_stable() {
        let usage = parse_opencode_go_usage(&payload(140.0, -5.0), NOW).unwrap();
        assert!((usage.windows[0].used_percent - 100.0).abs() < 1e-9);
        assert!((usage.windows[1].used_percent - 0.0).abs() < 1e-9);
        let id = opencode_session_id();
        assert_eq!(id.len(), 36);
        assert_eq!(id, opencode_session_id());
    }
}
