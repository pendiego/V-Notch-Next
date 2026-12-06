//! Antigravity limits from the report of `agy -p "/usage"` (the Google Antigravity CLI). The CLI already holds the
//! sign-in and prints the report without a model call, so the monitor only reads percentages and reset times.
//!
//! Each report line is tab separated: `<model group>\t<window name>\t<NN%>\t<RFC 3339 reset>`. A group's models share
//! a weekly and a five hour limit. A reset time at the Unix epoch means the window has not started.

use super::{AiAccountUsage, AiQuotaWindow, AiUsageState};

/// Provider name of the record built from the report.
pub const ANTIGRAVITY_PROVIDER: &str = "Antigravity";

const FIVE_HOUR_MINUTES: i32 = 300;
const WEEKLY_MINUTES: i32 = 10_080;

/// One model group of the report and the windows it shares.
#[derive(Debug, Clone, PartialEq)]
pub struct AntigravityGroup {
    /// Group name as the CLI prints it (`Gemini Models`, `Claude and GPT models`).
    pub name: String,
    /// The group's five hour and weekly windows that the report gave.
    pub windows: Vec<AiQuotaWindow>,
}

impl AntigravityGroup {
    /// Whether this is the group of Claude and GPT models rather than the Gemini one.
    #[must_use]
    pub fn is_claude_group(&self) -> bool {
        self.name.to_ascii_lowercase().contains("claude")
    }
}

/// Unix seconds of `YYYY-MM-DDTHH:MM:SSZ`; `None` for any other shape.
fn parse_utc(text: &str) -> Option<i64> {
    let b = text.trim().as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> {
        std::str::from_utf8(&b[from..to]).ok()?.parse().ok()
    };
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, minute, second) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

/// The group name and window of one report line; `None` for a line that is not a limit.
fn parse_line(line: &str) -> Option<(&str, AiQuotaWindow)> {
    let mut cols = line.split('\t');
    let (name, label, percent, reset) = (cols.next()?, cols.next()?, cols.next()?, cols.next()?);
    let (minutes, label_key) = match label.trim() {
        l if l.starts_with("Five Hour") => (FIVE_HOUR_MINUTES, "aiUsage.fiveHour"),
        l if l.starts_with("Weekly") => (WEEKLY_MINUTES, "aiUsage.sevenDay"),
        _ => return None,
    };
    let remaining = percent
        .trim()
        .strip_suffix('%')?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|p| p.is_finite())?;
    let window = AiQuotaWindow {
        label_key: label_key.to_owned(),
        used_percent: (100.0 - remaining).clamp(0.0, 100.0),
        duration_minutes: Some(minutes),
        resets_at_unix_sec: parse_utc(reset).filter(|at| *at > 0),
        bucket: None,
    };
    Some((name.trim(), window))
}

/// The groups of an `agy -p "/usage"` report, in the order printed. Lines that do not parse are skipped.
#[must_use]
pub fn parse_agy_usage(text: &str) -> Vec<AntigravityGroup> {
    let mut groups: Vec<AntigravityGroup> = Vec::new();
    for (name, window) in text.lines().filter_map(parse_line) {
        match groups.iter_mut().find(|g| g.name == name) {
            Some(group) => group.windows.push(window),
            None => groups.push(AntigravityGroup {
                name: name.to_owned(),
                windows: vec![window],
            }),
        }
    }
    groups
}

/// The record the AI model carries: the Claude and GPT group when `claude_group`, else the Gemini one. `Ready` with
/// the group's windows; `Unavailable` when the report has no such group.
#[must_use]
pub fn antigravity_usage(
    groups: &[AntigravityGroup],
    claude_group: bool,
    now_unix_sec: i64,
) -> AiAccountUsage {
    let Some(group) = groups
        .iter()
        .find(|g| g.is_claude_group() == claude_group && !g.windows.is_empty())
    else {
        return AiAccountUsage::with_state(ANTIGRAVITY_PROVIDER, AiUsageState::Unavailable);
    };
    // The report lists the weekly window first; the pages and rings lead with the short one.
    let mut windows = group.windows.clone();
    windows.sort_by_key(|w| w.duration_minutes);
    AiAccountUsage {
        provider: ANTIGRAVITY_PROVIDER.to_owned(),
        state: AiUsageState::Ready,
        updated_at_unix_sec: Some(now_unix_sec),
        windows,
        plan: None,
        account_label: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "Gemini Models\tWeekly Limit Remaining\t100%\t2026-12-13T03:14:33Z\n\
        Gemini Models\tFive Hour Limit Remaining\t72%\t2026-12-06T08:14:33Z\n\
        Claude and GPT models\tWeekly Limit Remaining\t100%\t1970-01-01T00:00:00Z\n\
        Claude and GPT models\tFive Hour Limit Remaining\t40%\t1970-01-01T00:00:00Z\n";

    #[test]
    fn utc_times_become_unix_seconds() {
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_utc("2026-12-06T08:14:33Z"), Some(1_796_544_873));
        assert_eq!(parse_utc("nonsense"), None);
    }

    #[test]
    fn report_splits_into_two_groups_of_two_windows() {
        let groups = parse_agy_usage(REPORT);
        assert_eq!(groups.len(), 2);
        assert!(groups.iter().all(|g| g.windows.len() == 2));
        assert!(!groups[0].is_claude_group() && groups[1].is_claude_group());
    }

    #[test]
    fn used_is_the_complement_and_the_epoch_reset_is_none() {
        let gemini = antigravity_usage(&parse_agy_usage(REPORT), false, 5);
        assert_eq!(gemini.state, AiUsageState::Ready);
        assert!((gemini.windows[0].used_percent - 28.0).abs() < 1e-9);
        assert_eq!(gemini.windows[0].duration_minutes, Some(300));
        let claude = antigravity_usage(&parse_agy_usage(REPORT), true, 5);
        assert!((claude.windows[0].used_percent - 60.0).abs() < 1e-9);
        assert_eq!(claude.windows[0].resets_at_unix_sec, None);
    }

    #[test]
    fn a_report_without_the_group_is_unavailable() {
        let usage = antigravity_usage(&[], false, 5);
        assert_eq!(usage.state, AiUsageState::Unavailable);
    }
}
