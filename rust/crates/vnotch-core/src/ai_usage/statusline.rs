//! Claude Code status-line bridge, pure part: reduces the status-line JSON Claude Code pipes in to the quota record
//! V-Notch reads, and parses the saved user status line the bridge runs after recording.
//!
//! No tokens, prompts, paths or transcripts are kept: only provider-reported quota percentages, resets and the time
//! they were observed.

use serde_json::{Map, Value};

/// The command-line flag that selects the bridge mode of `vnotch.exe`.
pub const STATUSLINE_FLAG: &str = "--claude-statusline";
/// Longest status-line input the bridge accepts, in bytes; larger input is ignored.
pub const MAX_STATUSLINE_INPUT: usize = 262_144;

/// The quota keys Claude Code reports, with the label shown in the status line.
const LIMITS: [(&str, &str); 2] = [("five_hour", "5h"), ("seven_day", "7d")];
/// `DateTimeOffset.FromUnixTimeSeconds` accepts exactly this range.
const MIN_UNIX_SEC: i64 = -62_135_596_800;
const MAX_UNIX_SEC: i64 = 253_402_300_799;

/// What one status-line invocation produces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reduced {
    /// The `claude.json` content to store.
    pub record: String,
    /// The status line to print when the user has none of their own; empty when no limit was reported.
    pub display: String,
}

/// Reduces the status-line `input` observed at `now_unix_sec`. `None` when `input` is not JSON.
///
/// Entries with a string, boolean, non-finite or out-of-range value are dropped rather than guessed. A missing
/// field replaces the old sample on purpose, so switching to API billing does not keep old plan bars.
#[must_use]
pub fn reduce(input: &str, now_unix_sec: i64) -> Option<Reduced> {
    let payload: Value = serde_json::from_str(input).ok()?;
    let mut limits = Map::new();
    let mut shown = Vec::new();
    for (key, label) in LIMITS {
        let Some(entry) = payload.get("rate_limits").and_then(|r| r.get(key)) else {
            continue;
        };
        let Some((percent, reset)) = sample_of(entry) else {
            continue;
        };
        let mut sample = Map::new();
        sample.insert("used_percentage".to_owned(), Value::from(percent));
        sample.insert(
            "resets_at".to_owned(),
            reset.map_or(Value::Null, Value::from),
        );
        limits.insert(key.to_owned(), Value::Object(sample));
        shown.push(format!("{label}: {}% left", one_decimal(100.0 - percent)));
    }
    let mut record = Map::new();
    record.insert("observed_at".to_owned(), Value::from(iso_utc(now_unix_sec)));
    record.insert("rate_limits".to_owned(), Value::Object(limits));
    let display = if shown.is_empty() {
        String::new()
    } else {
        format!("Claude {}", shown.join(" | "))
    };
    Some(Reduced {
        record: Value::Object(record).to_string(),
        display,
    })
}

/// The usable `(used_percentage, resets_at)` of one limit entry, `None` when the entry must be dropped.
fn sample_of(entry: &Value) -> Option<(f64, Option<i64>)> {
    let percent = percent_of(entry)?;
    match reset_of(entry) {
        Reset::Absent => Some((percent, None)),
        Reset::At(sec) => Some((percent, Some(sec))),
        Reset::Invalid => None,
    }
}

/// `used_percentage` as a number in `0..=100`; `None` for a missing, non-numeric or out-of-range value.
fn percent_of(entry: &Value) -> Option<f64> {
    let percent = entry.get("used_percentage")?.as_f64()?;
    (percent.is_finite() && (0.0..=100.0).contains(&percent)).then_some(percent)
}

/// How an entry's `resets_at` reads.
enum Reset {
    /// Missing or null.
    Absent,
    /// A whole, representable Unix time.
    At(i64),
    /// Anything else: the entry is dropped.
    Invalid,
}

fn reset_of(entry: &Value) -> Reset {
    match entry.get("resets_at") {
        None | Some(Value::Null) => Reset::Absent,
        Some(Value::Number(n)) => {
            let sec = n.as_i64().or_else(|| {
                let f = n.as_f64()?;
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "whole values only; range checked below"
                )]
                (f.fract() == 0.0 && f.abs() < 1e15).then_some(f as i64)
            });
            sec.filter(|s| (MIN_UNIX_SEC..=MAX_UNIX_SEC).contains(s))
                .map_or(Reset::Invalid, Reset::At)
        }
        Some(_) => Reset::Invalid,
    }
}

/// `value` with at most one decimal and no trailing zero (`93.5`, `7`), like .NET's `0.#`.
fn one_decimal(value: f64) -> String {
    let text = format!("{value:.1}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ` for a Unix time.
fn iso_utc(unix_sec: i64) -> String {
    let days = unix_sec.div_euclid(86_400);
    let secs = unix_sec.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// The command of a saved user `statusLine` object the bridge can run: `type` absent or `"command"` and a
/// non-blank `command` string.
#[must_use]
pub fn chain_command(saved_status_line: &str) -> Option<String> {
    let saved: Value = serde_json::from_str(saved_status_line).ok()?;
    let plain = saved
        .get("type")
        .is_none_or(|t| t.as_str() == Some("command"));
    let command = saved.get("command")?.as_str()?;
    (plain && !command.trim().is_empty()).then(|| command.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = r#"{"model":{"id":"x"},"rate_limits":{"five_hour":{"used_percentage":6.5,"resets_at":1800003600},"seven_day":{"used_percentage":40,"resets_at":null}}}"#;

    #[test]
    fn records_both_limits_and_formats_the_display() {
        let out = reduce(INPUT, 1_800_000_000).unwrap();
        assert_eq!(out.display, "Claude 5h: 93.5% left | 7d: 60% left");
        let record: Value = serde_json::from_str(&out.record).unwrap();
        assert_eq!(record["observed_at"], "2027-01-15T08:00:00Z");
        assert_eq!(
            record["rate_limits"]["five_hour"]["resets_at"],
            1_800_003_600
        );
        assert_eq!(record["rate_limits"]["seven_day"]["resets_at"], Value::Null);
        assert_eq!(record["rate_limits"]["seven_day"]["used_percentage"], 40.0);
    }

    #[test]
    fn the_record_is_what_the_sample_parser_reads() {
        let out = reduce(INPUT, 1_800_000_000).unwrap();
        let usage =
            super::super::parse_claude_sample_json(out.record.as_bytes(), 1_800_000_000).unwrap();
        assert_eq!(usage.state, super::super::AiUsageState::Ready);
    }

    #[test]
    fn unusable_entries_are_dropped_not_guessed() {
        for bad in [
            r#"{"rate_limits":{"five_hour":{"used_percentage":"5"}}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":true}}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":101}}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":-1}}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":5,"resets_at":"soon"}}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":5,"resets_at":1.5}}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":5,"resets_at":99999999999999}}}"#,
            r#"{"rate_limits":"none"}"#,
            "[]",
        ] {
            let out = reduce(bad, 0).unwrap();
            assert_eq!(out.display, "", "{bad}");
            let record: Value = serde_json::from_str(&out.record).unwrap();
            assert_eq!(record["rate_limits"], serde_json::json!({}), "{bad}");
        }
    }

    #[test]
    fn input_that_is_not_json_records_nothing() {
        assert!(reduce("not json", 0).is_none());
        assert!(reduce("", 0).is_none());
    }

    #[test]
    fn dates_cover_the_epoch_leap_days_and_negative_times() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(-1), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn decimals_match_the_dotnet_zero_hash_format() {
        assert_eq!(one_decimal(93.5), "93.5");
        assert_eq!(one_decimal(60.0), "60");
        assert_eq!(one_decimal(0.0), "0");
        assert_eq!(one_decimal(99.96), "100");
    }

    #[test]
    fn chain_command_needs_a_plain_non_blank_command() {
        assert_eq!(
            chain_command(r#"{"type":"command","command":"my-line --x"}"#).as_deref(),
            Some("my-line --x")
        );
        assert_eq!(chain_command(r#"{"command":"a"}"#).as_deref(), Some("a"));
        assert!(chain_command(r#"{"type":"text","command":"a"}"#).is_none());
        assert!(chain_command(r#"{"command":"  "}"#).is_none());
        assert!(chain_command("nope").is_none());
    }
}
