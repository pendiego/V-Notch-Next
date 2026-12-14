//! `RRULE` parsing and wall-clock expansion (DAILY/WEEKLY/MONTHLY/YEARLY).
//!
//! Not supported (the series then counts as one occurrence): sub-daily `FREQ`, `BYWEEKNO`, `BYYEARDAY`. `BYHOUR`,
//! `BYMINUTE` and `BYSECOND` are ignored: instances keep the time of `DTSTART`.

use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::{Span, Timestamp};

use super::ical::{Value, parse_value};
use super::tz::Zone;

/// Most periods (days/weeks/months/years) one expansion walks.
const MAX_PERIODS: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
    /// A frequency this reader does not expand.
    Other,
}

#[derive(Debug)]
enum Until {
    Date(Date),
    Wall(DateTime),
    Utc(Timestamp),
}

#[derive(Debug)]
pub(super) struct Rule {
    pub(super) freq: Freq,
    interval: i64,
    count: Option<u32>,
    until: Option<Until>,
    bymonth: Vec<i8>,
    bymonthday: Vec<i8>,
    byday: Vec<(Option<i32>, Weekday)>,
    bysetpos: Vec<i32>,
    wkst: Weekday,
}

pub(super) fn weekday(s: &str) -> Option<Weekday> {
    Some(match s.trim().to_ascii_uppercase().as_str() {
        "MO" => Weekday::Monday,
        "TU" => Weekday::Tuesday,
        "WE" => Weekday::Wednesday,
        "TH" => Weekday::Thursday,
        "FR" => Weekday::Friday,
        "SA" => Weekday::Saturday,
        "SU" => Weekday::Sunday,
        _ => return None,
    })
}

fn list<T: std::str::FromStr>(v: &str) -> Vec<T> {
    v.split(',').filter_map(|x| x.trim().parse().ok()).collect()
}

impl Rule {
    pub(super) fn parse(s: &str) -> Option<Self> {
        let mut r = Self {
            freq: Freq::Other,
            interval: 1,
            count: None,
            until: None,
            bymonth: Vec::new(),
            bymonthday: Vec::new(),
            byday: Vec::new(),
            bysetpos: Vec::new(),
            wkst: Weekday::Monday,
        };
        let mut saw_freq = false;
        for part in s.split(';') {
            let (k, v) = part.split_once('=')?;
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    saw_freq = true;
                    r.freq = match v.trim().to_ascii_uppercase().as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => Freq::Other,
                    };
                }
                "INTERVAL" => r.interval = v.trim().parse::<i64>().ok()?.clamp(1, 1_000_000),
                "COUNT" => r.count = Some(v.trim().parse().ok()?),
                "UNTIL" => {
                    r.until = Some(match parse_value(v)? {
                        Value::Date(d) => Until::Date(d),
                        Value::Local(w) => Until::Wall(w),
                        Value::Utc(w) => Until::Utc(Zone::utc().at(w)?),
                    });
                }
                "BYMONTH" => r.bymonth = list(v),
                "BYMONTHDAY" => r.bymonthday = list(v),
                "BYSETPOS" => r.bysetpos = list(v),
                "WKST" => r.wkst = weekday(v).unwrap_or(Weekday::Monday),
                "BYDAY" => {
                    r.byday = v
                        .split(',')
                        .filter_map(|item| {
                            let item = item.trim();
                            let split = item.len().checked_sub(2)?;
                            let (num, wd) = (item.get(..split)?, weekday(item.get(split..)?)?);
                            let ord = if num.is_empty() {
                                None
                            } else {
                                Some(num.parse::<i32>().ok()?)
                            };
                            Some((ord, wd))
                        })
                        .collect();
                }
                "BYWEEKNO" | "BYYEARDAY" => r.freq = Freq::Other,
                _ => {}
            }
        }
        saw_freq.then_some(r)
    }

    fn until_ok(&self, wall: DateTime, zone: &Zone) -> bool {
        match &self.until {
            None => true,
            Some(Until::Date(d)) => wall.date() <= *d,
            Some(Until::Wall(w)) => wall <= *w,
            Some(Until::Utc(t)) => zone.at(wall).is_none_or(|x| x <= *t),
        }
    }
}

fn add_days(d: Date, n: i64) -> Option<Date> {
    d.checked_add(Span::new().try_days(n).ok()?).ok()
}

fn days_between(a: Date, b: Date) -> i64 {
    a.until(b).map_or(0, |s| i64::from(s.get_days()))
}

fn week_start(d: Date, wkst: Weekday) -> Option<Date> {
    let back = (d.weekday().to_monday_zero_offset() - wkst.to_monday_zero_offset()).rem_euclid(7);
    add_days(d, -i64::from(back))
}

fn month_index(d: Date) -> i64 {
    i64::from(d.year()) * 12 + i64::from(d.month()) - 1
}

/// First period (index) that can hold wall times at or after `lo`.
fn first_period(rule: &Rule, start: Date, lo: Date) -> i64 {
    let diff = match rule.freq {
        Freq::Daily => days_between(start, lo),
        Freq::Weekly => match (week_start(start, rule.wkst), week_start(lo, rule.wkst)) {
            (Some(a), Some(b)) => days_between(a, b) / 7,
            _ => 0,
        },
        Freq::Monthly => month_index(lo) - month_index(start),
        Freq::Yearly => i64::from(lo.year()) - i64::from(start.year()),
        Freq::Other => 0,
    };
    (diff / rule.interval).max(0)
}

/// First date of period `k`.
fn period_start(rule: &Rule, start: Date, k: i64) -> Option<Date> {
    let step = k.checked_mul(rule.interval)?;
    match rule.freq {
        Freq::Daily => add_days(start, step),
        Freq::Weekly => add_days(week_start(start, rule.wkst)?, step.checked_mul(7)?),
        Freq::Monthly => {
            let idx = month_index(start).checked_add(step)?;
            let (y, m) = (idx.div_euclid(12), idx.rem_euclid(12) + 1);
            Date::new(i16::try_from(y).ok()?, i8::try_from(m).ok()?, 1).ok()
        }
        Freq::Yearly => Date::new(
            i16::try_from(i64::from(start.year()).checked_add(step)?).ok()?,
            1,
            1,
        )
        .ok(),
        Freq::Other => None,
    }
}

/// Dates in `first..=last` that fall on `wd`; `ord` picks the nth from the start (positive) or end (negative).
fn byday_in_range(first: Date, last: Date, wd: Weekday, ord: Option<i32>) -> Vec<Date> {
    let off = (wd.to_monday_zero_offset() - first.weekday().to_monday_zero_offset()).rem_euclid(7);
    let mut all = Vec::new();
    let mut cur = add_days(first, i64::from(off));
    while let Some(d) = cur.filter(|d| *d <= last) {
        all.push(d);
        cur = add_days(d, 7);
    }
    match ord {
        None => all,
        Some(0) => Vec::new(),
        Some(n) => {
            let idx = if n > 0 {
                usize::try_from(n - 1).ok()
            } else {
                usize::try_from(n.unsigned_abs())
                    .ok()
                    .and_then(|m| all.len().checked_sub(m))
            };
            idx.and_then(|i| all.get(i).copied()).into_iter().collect()
        }
    }
}

fn month_matches(rule: &Rule, m: i8) -> bool {
    rule.bymonth.is_empty() || rule.bymonth.contains(&m)
}

fn monthday_matches(rule: &Rule, d: Date) -> bool {
    rule.bymonthday.is_empty()
        || rule.bymonthday.iter().any(|&n| {
            if n > 0 {
                n == d.day()
            } else {
                n < 0 && i16::from(d.days_in_month()) + i16::from(n) + 1 == i16::from(d.day())
            }
        })
}

fn weekday_matches(rule: &Rule, d: Date) -> bool {
    rule.byday.is_empty() || rule.byday.iter().any(|(_, w)| *w == d.weekday())
}

/// Days of one month chosen by `BYMONTHDAY`/`BYDAY`, or the day of `DTSTART` when neither is present.
fn month_days(rule: &Rule, year: i16, month: i8, start_day: i8) -> Vec<Date> {
    let Ok(first) = Date::new(year, month, 1) else {
        return Vec::new();
    };
    let last = first.last_of_month();
    let md: Vec<Date> = rule
        .bymonthday
        .iter()
        .filter_map(|&n| {
            let day = if n > 0 {
                n
            } else {
                last.day().checked_add(n)?.checked_add(1)?
            };
            if n == 0 {
                None
            } else {
                Date::new(year, month, day).ok()
            }
        })
        .collect();
    let bd: Vec<Date> = rule
        .byday
        .iter()
        .flat_map(|&(o, w)| byday_in_range(first, last, w, o))
        .collect();
    match (rule.bymonthday.is_empty(), rule.byday.is_empty()) {
        (true, true) => Date::new(year, month, start_day).ok().into_iter().collect(),
        (false, true) => md,
        (true, false) => bd,
        (false, false) => md.into_iter().filter(|d| bd.contains(d)).collect(),
    }
}

fn candidates(rule: &Rule, start: Date, pstart: Date) -> Vec<Date> {
    let mut c: Vec<Date> = match rule.freq {
        Freq::Daily => vec![pstart],
        Freq::Weekly => (0..7).filter_map(|i| add_days(pstart, i)).collect(),
        Freq::Monthly => month_days(rule, pstart.year(), pstart.month(), start.day()),
        Freq::Yearly => {
            let y = pstart.year();
            if !rule.bymonth.is_empty() || !rule.bymonthday.is_empty() || rule.byday.is_empty() {
                let months: Vec<i8> = if !rule.bymonth.is_empty() {
                    rule.bymonth.clone()
                } else if rule.bymonthday.is_empty() {
                    vec![start.month()]
                } else {
                    (1..=12).collect()
                };
                months
                    .into_iter()
                    .flat_map(|m| month_days(rule, y, m, start.day()))
                    .collect()
            } else {
                // `BYDAY` alone: ordinals count inside the year.
                match (Date::new(y, 1, 1), Date::new(y, 12, 31)) {
                    (Ok(a), Ok(b)) => rule
                        .byday
                        .iter()
                        .flat_map(|&(o, w)| byday_in_range(a, b, w, o))
                        .collect(),
                    _ => Vec::new(),
                }
            }
        }
        Freq::Other => Vec::new(),
    };
    match rule.freq {
        Freq::Daily | Freq::Weekly => {
            let weekly = rule.freq == Freq::Weekly;
            c.retain(|d| {
                month_matches(rule, d.month())
                    && monthday_matches(rule, *d)
                    && if weekly && rule.byday.is_empty() {
                        d.weekday() == start.weekday()
                    } else {
                        weekday_matches(rule, *d)
                    }
            });
        }
        Freq::Monthly if !month_matches(rule, pstart.month()) => c.clear(),
        _ => {}
    }
    c.sort_unstable();
    c.dedup();
    if !rule.bysetpos.is_empty() {
        let n = i64::try_from(c.len()).unwrap_or(0);
        let mut picked: Vec<Date> = rule
            .bysetpos
            .iter()
            .filter_map(|&p| {
                let i = if p > 0 {
                    i64::from(p) - 1
                } else {
                    n + i64::from(p)
                };
                c.get(usize::try_from(i).ok()?).copied()
            })
            .collect();
        picked.sort_unstable();
        picked.dedup();
        c = picked;
    }
    c
}

/// Wall-clock instances of `rule` anchored at `start` that fall in `[lo, hi]`, at most `cap` of them.
///
/// `COUNT` counts from `start`, so such a series is walked from its first period; others jump straight to `lo`.
pub(super) fn expand(
    rule: &Rule,
    start: DateTime,
    lo: DateTime,
    hi: DateTime,
    zone: &Zone,
    cap: usize,
) -> Vec<DateTime> {
    let mut out = Vec::new();
    if rule.freq == Freq::Other {
        return out;
    }
    let time: Time = start.time();
    let mut k = if rule.count.is_some() {
        0
    } else {
        first_period(rule, start.date(), lo.date())
    };
    let mut seen: u32 = 0;
    for _ in 0..MAX_PERIODS {
        let Some(pstart) = period_start(rule, start.date(), k) else {
            break;
        };
        if pstart > hi.date() {
            break;
        }
        for d in candidates(rule, start.date(), pstart) {
            let wall = d.to_datetime(time);
            if wall < start {
                continue;
            }
            seen = seen.saturating_add(1);
            if rule.count.is_some_and(|c| seen > c) || !rule.until_ok(wall, zone) || wall > hi {
                return out;
            }
            if wall >= lo {
                out.push(wall);
                if out.len() >= cap {
                    return out;
                }
            }
        }
        k += 1;
    }
    out
}
