//! Claude usage from the text `claude -p "/usage"` prints: the Claude Code CLI already holds the sign-in, so the
//! report carries no credential, only percentages and reset times.

use super::{AiAccountUsage, AiQuotaWindow, AiUsageState};

/// Largest `claude -p /usage` output the monitor reads.
pub const MAX_CLAUDE_CLI_BYTES: usize = 64 * 1024;

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// A local wall-clock moment, as the CLI prints reset times (system time zone, no year).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalMoment {
    /// Year.
    pub year: i32,
    /// Month, 1-12.
    pub month: u32,
    /// Day of month.
    pub day: u32,
    /// Hour, 0-23.
    pub hour: u32,
    /// Minute.
    pub minute: u32,
}

/// The local clock the CLI's reset times are read against.
pub struct LocalClock<'a> {
    /// Current local date and time.
    pub now: LocalMoment,
    /// Converts a local moment to Unix seconds.
    pub to_unix: &'a dyn Fn(LocalMoment) -> Option<i64>,
}

/// `(line prefix, localization key, window minutes)` of the account windows; model-specific weekly caps
/// (`Current week (Fable)`) are not listed.
const WINDOWS: [(&str, &str, i32); 2] = [
    ("Current session", "aiUsage.fiveHour", 300),
    ("Current week (all models)", "aiUsage.sevenDay", 10_080),
];

/// `7:05pm` / `3pm` as `(hour, minute)`.
fn parse_clock(text: &str) -> Option<(u32, u32)> {
    let t = text.trim().to_ascii_lowercase();
    let (digits, pm) = t
        .strip_suffix("pm")
        .map(|d| (d, true))
        .or_else(|| t.strip_suffix("am").map(|d| (d, false)))?;
    let digits = digits.trim();
    let (h, m) = digits.split_once(':').unwrap_or((digits, "0"));
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    if !(1..=12).contains(&h) || m > 59 {
        return None;
    }
    Some((h % 12 + if pm { 12 } else { 0 }, m))
}

/// `Dec 6, 3:20pm` as Unix seconds, or a bare `3:20pm` as the next such time.
fn parse_reset(text: &str, now_unix_sec: i64, clock: &LocalClock<'_>) -> Option<i64> {
    let (date, time) = text
        .split_once(',')
        .map_or((None, text), |(d, t)| (Some(d), t));
    let (hour, minute) = parse_clock(time)?;
    let now = clock.now;
    let at = |year, month, day| {
        (clock.to_unix)(LocalMoment {
            year,
            month,
            day,
            hour,
            minute,
        })
    };
    let Some(date) = date else {
        let today = at(now.year, now.month, now.day)?;
        return Some(if today <= now_unix_sec {
            today + 86_400
        } else {
            today
        });
    };
    let (mon, day) = date.trim().split_once(' ')?;
    let mon = mon.to_ascii_lowercase();
    let month = u32::try_from(MONTHS.iter().position(|m| mon.starts_with(m))?).ok()? + 1;
    let day = day.trim().parse::<u32>().ok()?;
    let this_year = at(now.year, month, day)?;
    // A date well behind now is next year's (a December reset read in January).
    if this_year + 86_400 < now_unix_sec {
        at(now.year + 1, month, day)
    } else {
        Some(this_year)
    }
}

/// `7% used · resets Dec 6, 3:20pm (America/Sao_Paulo)` as a window.
fn parse_window(
    rest: &str,
    spec: (&str, i32),
    now_unix_sec: i64,
    clock: &LocalClock<'_>,
) -> Option<AiQuotaWindow> {
    let (used, tail) = rest.split_once("% used")?;
    let used = used.trim().parse::<f64>().ok()?;
    let resets_at = tail
        .split_once("resets")
        .map(|(_, r)| r.split('(').next().unwrap_or(r).trim())
        .and_then(|r| parse_reset(r, now_unix_sec, clock));
    Some(AiQuotaWindow {
        label_key: spec.0.to_owned(),
        used_percent: used.clamp(0.0, 100.0),
        duration_minutes: Some(spec.1),
        resets_at_unix_sec: resets_at,
        bucket: None,
    })
}

/// Reads the account windows from `claude -p "/usage"` output; `None` when it has none (signed out, an API key
/// login, a Claude Code that does not print them).
#[must_use]
pub fn parse_claude_cli_usage(
    text: &str,
    now_unix_sec: i64,
    clock: &LocalClock<'_>,
) -> Option<AiAccountUsage> {
    let windows: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            WINDOWS.iter().find_map(|&(prefix, key, minutes)| {
                let rest = line.strip_prefix(prefix)?.strip_prefix(':')?;
                parse_window(rest, (key, minutes), now_unix_sec, clock)
            })
        })
        .collect();
    (!windows.is_empty()).then(|| AiAccountUsage {
        provider: "Claude".to_owned(),
        state: AiUsageState::Ready,
        updated_at_unix_sec: Some(now_unix_sec),
        windows,
        plan: None,
        account_label: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "You are currently using your subscription\n\n\
        Current session: 7% used · resets Dec 6, 3:20pm (America/Sao_Paulo)\n\
        Current week (all models): 36% used · resets Dec 8, 3pm (America/Sao_Paulo)\n\
        Current week (Fable): 2% used · resets Dec 8, 3pm (America/Sao_Paulo)\n";

    // Fake zone with 31-day months: unix = (((m*31+d)*24+h)*60+min)*60 + year offset.
    #[allow(clippy::unnecessary_wraps, reason = "matches the converter signature")]
    fn to_unix(m: LocalMoment) -> Option<i64> {
        let days = i64::from(m.year) * 372 + i64::from(m.month) * 31 + i64::from(m.day);
        Some(((days * 24 + i64::from(m.hour)) * 60 + i64::from(m.minute)) * 60)
    }

    fn clock(month: u32, day: u32, year: i32) -> (LocalMoment, i64) {
        let now = LocalMoment {
            year,
            month,
            day,
            hour: 12,
            minute: 0,
        };
        (now, to_unix(now).unwrap())
    }

    #[test]
    fn reads_account_windows_and_skips_model_caps() {
        let (now, now_sec) = clock(12, 6, 2026);
        let clock = LocalClock {
            now,
            to_unix: &to_unix,
        };
        let u = parse_claude_cli_usage(TEXT, now_sec, &clock).unwrap();
        assert_eq!(u.state, AiUsageState::Ready);
        assert_eq!(u.windows.len(), 2);
        assert_eq!(u.windows[0].label_key, "aiUsage.fiveHour");
        assert!((u.windows[0].used_percent - 7.0).abs() < f64::EPSILON);
        let reset = |m, d, h, min| {
            to_unix(LocalMoment {
                year: 2026,
                month: m,
                day: d,
                hour: h,
                minute: min,
            })
        };
        assert_eq!(u.windows[0].resets_at_unix_sec, reset(12, 6, 15, 20));
        assert_eq!(u.windows[1].resets_at_unix_sec, reset(12, 8, 15, 0));
    }

    #[test]
    fn bare_time_is_the_next_occurrence_and_past_dates_roll_the_year() {
        let (now, now_sec) = clock(12, 6, 2026);
        let c = LocalClock {
            now,
            to_unix: &to_unix,
        };
        let at = |h, m| {
            to_unix(LocalMoment {
                year: 2026,
                month: 12,
                day: 6,
                hour: h,
                minute: m,
            })
            .unwrap()
        };
        assert_eq!(parse_reset("3:20pm", now_sec, &c), Some(at(15, 20)));
        assert_eq!(parse_reset("9am", now_sec, &c), Some(at(9, 0) + 86_400));
        let (now, now_sec) = clock(12, 30, 2026);
        let c = LocalClock {
            now,
            to_unix: &to_unix,
        };
        let jan = to_unix(LocalMoment {
            year: 2027,
            month: 1,
            day: 1,
            hour: 9,
            minute: 0,
        });
        assert_eq!(parse_reset("Jan 1, 9am", now_sec, &c), jan);
    }

    #[test]
    fn text_without_windows_is_none() {
        let (now, now_sec) = clock(12, 6, 2026);
        let clock = LocalClock {
            now,
            to_unix: &to_unix,
        };
        assert!(parse_claude_cli_usage("Not logged in", now_sec, &clock).is_none());
    }
}
