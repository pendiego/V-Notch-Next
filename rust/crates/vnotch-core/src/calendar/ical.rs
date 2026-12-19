//! Content lines, properties and `VEVENT` events of an iCalendar feed (untrusted input: nothing here panics).

use std::collections::HashSet;

use jiff::civil::{Date, DateTime, Time};
use jiff::{SignedDuration, Span, Timestamp};

use super::EntryKind;
use super::rrule::Rule;
use super::tz::{Ctx, Zone};

/// Longest `DURATION` / all-day span read, in days.
const MAX_DAYS: i64 = 36_500;

/// One unfolded content line.
#[derive(Debug)]
pub(super) struct Prop {
    pub(super) name: String,
    params: Vec<(String, String)>,
    pub(super) value: String,
}

impl Prop {
    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// A `VTIMEZONE`: its `TZID` and the properties of each `STANDARD`/`DAYLIGHT` block.
#[derive(Debug, Default)]
pub(super) struct RawZone {
    pub(super) tzid: String,
    pub(super) subs: Vec<Vec<Prop>>,
}

/// One raw `VEVENT` or `VTODO` component.
#[derive(Debug)]
pub(super) struct RawEntry {
    pub(super) is_task: bool,
    pub(super) props: Vec<Prop>,
}

/// The parts of a feed this reader uses.
#[derive(Debug, Default)]
pub(super) struct Doc {
    pub(super) events: Vec<RawEntry>,
    pub(super) zones: Vec<RawZone>,
}

/// Splits at the first `sep` outside double quotes.
fn split_unquoted(s: &str, sep: char) -> Option<(&str, &str)> {
    let mut quoted = false;
    for (i, c) in s.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c == sep && !quoted {
            return Some((&s[..i], &s[i + c.len_utf8()..]));
        }
    }
    None
}

fn parse_prop(line: &str) -> Option<Prop> {
    let (head, value) = split_unquoted(line, ':')?;
    let mut parts = Vec::new();
    let mut rest = head;
    while let Some((one, tail)) = split_unquoted(rest, ';') {
        parts.push(one);
        rest = tail;
    }
    parts.push(rest);
    let mut parts = parts.into_iter();
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| {
            (
                k.trim().to_ascii_uppercase(),
                v.trim().trim_matches('"').to_owned(),
            )
        })
        .collect();
    Some(Prop {
        name,
        params,
        value: value.to_owned(),
    })
}

/// Reads the `VEVENT`, `VTODO`, and `VTIMEZONE` components. Truncated feeds keep what was complete.
pub(super) fn parse(ics: &str, max_events: usize) -> Doc {
    let mut lines: Vec<String> = Vec::new();
    for raw in ics.trim_start_matches('\u{feff}').lines() {
        match (raw.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(cont), Some(prev)) => prev.push_str(cont),
            _ => lines.push(raw.to_owned()),
        }
    }
    let mut doc = Doc::default();
    let mut stack: Vec<String> = Vec::new();
    let mut event: Option<RawEntry> = None;
    for line in &lines {
        let Some(p) = parse_prop(line) else { continue };
        match p.name.as_str() {
            "BEGIN" => {
                let kind = p.value.trim().to_ascii_uppercase();
                if kind == "VEVENT" || kind == "VTODO" {
                    if let Some(prev) = event.take() {
                        doc.events.push(prev);
                    }
                    event = Some(RawEntry {
                        is_task: kind == "VTODO",
                        props: Vec::new(),
                    });
                } else if kind == "VTIMEZONE" {
                    doc.zones.push(RawZone::default());
                } else if (kind == "STANDARD" || kind == "DAYLIGHT")
                    && stack.last().is_some_and(|t| t == "VTIMEZONE")
                    && let Some(z) = doc.zones.last_mut()
                {
                    z.subs.push(Vec::new());
                }
                if stack.len() < 16 {
                    stack.push(kind);
                }
            }
            "END" => {
                let kind = p.value.trim().to_ascii_uppercase();
                if let Some(pos) = stack.iter().rposition(|k| *k == kind) {
                    stack.truncate(pos);
                    if (kind == "VEVENT" || kind == "VTODO")
                        && let Some(e) = event.take()
                    {
                        doc.events.push(e);
                    }
                }
            }
            _ => match stack.last().map(String::as_str) {
                Some("VEVENT" | "VTODO") => {
                    if let Some(e) = &mut event {
                        e.props.push(p);
                    }
                }
                Some("VTIMEZONE") => {
                    if p.name == "TZID"
                        && let Some(z) = doc.zones.last_mut()
                    {
                        p.value.trim().clone_into(&mut z.tzid);
                    }
                }
                Some("STANDARD" | "DAYLIGHT") if stack.len() >= 2 => {
                    if let Some(sub) = doc.zones.last_mut().and_then(|z| z.subs.last_mut()) {
                        sub.push(p);
                    }
                }
                _ => {}
            },
        }
        if doc.events.len() >= max_events {
            return doc;
        }
    }
    if let Some(e) = event {
        doc.events.push(e);
    }
    doc
}

/// A parsed `DATE` / `DATE-TIME` value.
#[derive(Debug, Clone, Copy)]
pub(super) enum Value {
    Date(Date),
    Local(DateTime),
    Utc(DateTime),
}

fn digits(s: &str, a: usize, b: usize) -> Option<i32> {
    let t = s.get(a..b)?;
    if t.bytes().all(|c| c.is_ascii_digit()) {
        t.parse().ok()
    } else {
        None
    }
}

pub(super) fn parse_value(v: &str) -> Option<Value> {
    let v = v.trim();
    let small = |a, b| digits(v, a, b).and_then(|n| i8::try_from(n).ok());
    let date = Date::new(
        i16::try_from(digits(v, 0, 4)?).ok()?,
        small(4, 6)?,
        small(6, 8)?,
    )
    .ok()?;
    if v.len() == 8 {
        return Some(Value::Date(date));
    }
    if v.as_bytes().get(8) != Some(&b'T') {
        return None;
    }
    let sec = small(13, 15).unwrap_or(0).min(59);
    let dt = DateTime::new(
        date.year(),
        date.month(),
        date.day(),
        small(9, 11)?,
        small(11, 13)?,
        sec,
        0,
    )
    .ok()?;
    Some(
        if v.get(15..).is_some_and(|r| r.eq_ignore_ascii_case("z")) {
            Value::Utc(dt)
        } else {
            Value::Local(dt)
        },
    )
}

/// A moment as written in the feed.
#[derive(Debug, Clone)]
pub(super) struct Moment {
    pub(super) wall: DateTime,
    /// `None`: floating.
    zone: Option<Zone>,
    pub(super) all_day: bool,
}

impl Moment {
    fn parse(value: &str, tzid: Option<&str>, ctx: &Ctx) -> Option<Self> {
        Some(match parse_value(value)? {
            Value::Date(d) => Self {
                wall: d.to_datetime(Time::midnight()),
                zone: None,
                all_day: true,
            },
            Value::Local(wall) => Self {
                wall,
                zone: tzid.and_then(|t| ctx.zone(t)),
                all_day: false,
            },
            Value::Utc(wall) => Self {
                wall,
                zone: Some(Zone::utc()),
                all_day: false,
            },
        })
    }

    /// The instant; floating and all-day moments are read in `floating`.
    pub(super) fn ts(&self, floating: &Zone) -> Option<Timestamp> {
        self.zone.as_ref().unwrap_or(floating).at(self.wall)
    }
}

fn parse_moment(p: &Prop, ctx: &Ctx) -> Option<Moment> {
    Moment::parse(&p.value, p.param("TZID"), ctx)
}

/// ISO 8601 duration to seconds (`P1DT2H`, `-PT15M`, `P2W`).
fn parse_duration(v: &str) -> Option<i64> {
    let v = v.trim();
    let (neg, v) = match v.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, v.strip_prefix('+').unwrap_or(v)),
    };
    let mut total: i64 = 0;
    let mut num: i64 = 0;
    let mut in_time = false;
    for c in v.strip_prefix(['P', 'p'])?.chars() {
        let unit = match c.to_ascii_uppercase() {
            'T' => {
                in_time = true;
                continue;
            }
            d @ '0'..='9' => {
                num = num
                    .checked_mul(10)?
                    .checked_add(i64::from(d.to_digit(10)?))?;
                continue;
            }
            'W' => 604_800,
            'D' => 86_400,
            'H' if in_time => 3600,
            'M' if in_time => 60,
            'S' if in_time => 1,
            _ => return None,
        };
        total = total.checked_add(num.checked_mul(unit)?)?;
        num = 0;
    }
    Some(if neg { -total } else { total })
}

/// How long each occurrence lasts.
#[derive(Debug, Clone, Copy)]
pub(super) enum Dur {
    /// Exact time (timed events).
    Secs(SignedDuration),
    /// Wall days (all-day events), at least 1.
    Days(i64),
}

/// A `VEVENT`, ready to expand.
#[derive(Debug)]
pub(super) struct Event {
    pub(super) uid: String,
    pub(super) title: String,
    pub(super) location: String,
    /// Teams, Zoom or Meet join link from the event, when it has one.
    pub(super) join_url: Option<String>,
    start: Moment,
    /// Zone `start` is read in; the local zone for all-day events.
    pub(super) zone: Zone,
    dur: Dur,
    pub(super) rule: Option<Rule>,
    rdates: Vec<Moment>,
    ex_ts: HashSet<Timestamp>,
    ex_days: HashSet<Date>,
    /// `RECURRENCE-ID`: this event replaces one instance of the series with the same `UID`.
    pub(super) rid: Option<Moment>,
    pub(super) cancelled: bool,
    pub(super) kind: EntryKind,
}

/// One occurrence: where it starts and ends, and whether it is all-day.
#[derive(Debug, Clone, Copy)]
pub(super) struct Inst {
    pub(super) start: Timestamp,
    pub(super) end: Timestamp,
}

pub(super) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

impl Event {
    /// `None` when the entry has no readable `DTSTART` (or `DUE` for `VTODO`).
    pub(super) fn build(raw: &RawEntry, index: usize, ctx: &Ctx) -> Option<Self> {
        let props = &raw.props;
        let find = |n: &str| props.iter().find(|p| p.name == n);
        let (start, end, kind) = if raw.is_task {
            let start = parse_moment(find("DTSTART").or_else(|| find("DUE"))?, ctx)?;
            let end = find("DUE")
                .or_else(|| find("DTEND"))
                .and_then(|p| parse_moment(p, ctx));
            let completed = find("STATUS")
                .is_some_and(|p| p.value.trim().eq_ignore_ascii_case("COMPLETED"));
            let kind = if completed {
                EntryKind::CompletedTask
            } else {
                EntryKind::Task
            };
            (start, end, kind)
        } else {
            let start = parse_moment(find("DTSTART")?, ctx)?;
            let end = find("DTEND").and_then(|p| parse_moment(p, ctx));
            (start, end, EntryKind::Event)
        };
        let local = Zone::Tz(ctx.local.clone());
        let zone = if start.all_day {
            local.clone()
        } else {
            start.zone.clone().unwrap_or_else(|| local.clone())
        };
        let dur_secs = find("DURATION").and_then(|p| parse_duration(&p.value));
        let dur = if start.all_day {
            let days = match (end, dur_secs) {
                (Some(e), _) => days_between(start.wall.date(), e.wall.date()),
                (None, Some(s)) => s / 86_400,
                (None, None) => 1,
            };
            Dur::Days(days.clamp(1, MAX_DAYS))
        } else {
            let secs = match (end.and_then(|e| e.ts(&zone)).zip(start.ts(&zone)), dur_secs) {
                (Some((e, s)), _) => e.as_second().saturating_sub(s.as_second()),
                (None, Some(s)) => s,
                (None, None) => 0,
            };
            Dur::Secs(SignedDuration::from_secs(secs.clamp(0, MAX_DAYS * 86_400)))
        };
        let rule = find("RRULE").and_then(|p| Rule::parse(&p.value));
        let moments = |name: &str| -> Vec<Moment> {
            props
                .iter()
                .filter(|p| p.name == name)
                .flat_map(|p| {
                    p.value
                        .split(',')
                        .filter_map(|v| Moment::parse(v.split('/').next()?, p.param("TZID"), ctx))
                })
                .collect()
        };
        let (mut ex_ts, mut ex_days) = (HashSet::new(), HashSet::new());
        for m in moments("EXDATE") {
            if m.all_day {
                ex_days.insert(m.wall.date());
            } else if let Some(t) = m.ts(&zone) {
                ex_ts.insert(t);
            }
        }
        let text = |n: &str| find(n).map_or_else(String::new, |p| unescape(&p.value));
        let join_url = [
            "URL",
            "CONFERENCE",
            "X-GOOGLE-CONFERENCE",
            "X-MICROSOFT-SKYPETEAMSMEETINGURL",
            "LOCATION",
            "DESCRIPTION",
        ]
        .iter()
        .find_map(|name| find(name).and_then(|p| super::meeting_link(&unescape(&p.value))));
        let uid = find("UID")
            .map(|p| p.value.trim().to_owned())
            .filter(|u| !u.is_empty());
        Some(Self {
            uid: uid.unwrap_or_else(|| format!("no-uid-{index}")),
            title: text("SUMMARY"),
            location: text("LOCATION"),
            join_url,
            rdates: moments("RDATE"),
            rid: find("RECURRENCE-ID").and_then(|p| parse_moment(p, ctx)),
            cancelled: find("STATUS")
                .is_some_and(|p| p.value.trim().eq_ignore_ascii_case("CANCELLED")),
            kind,
            start,
            zone,
            dur,
            rule,
            ex_ts,
            ex_days,
        })
    }

    pub(super) fn all_day(&self) -> bool {
        self.start.all_day
    }

    /// Start and end of the instance whose first wall time is `wall` (already read in `self.zone`).
    fn bounds(&self, start: Timestamp, wall: DateTime) -> Option<Inst> {
        let end = match self.dur {
            Dur::Secs(d) => start.checked_add(d).ok()?,
            Dur::Days(n) => {
                let last = wall
                    .date()
                    .checked_add(Span::new().try_days(n).ok()?)
                    .ok()?;
                self.zone.at(last.to_datetime(Time::midnight()))?
            }
        };
        Some(Inst { start, end })
    }

    /// The first instant of the event as written (the one an override or `EXDATE` refers to).
    pub(super) fn first(&self) -> Option<Inst> {
        self.bounds(self.start.ts(&self.zone)?, self.start.wall)
    }

    /// The instances (series expanded, `EXDATE`s removed) that may overlap `[from, to)`; the caller checks overlap.
    pub(super) fn instances(&self, from: Timestamp, to: Timestamp, cap: usize) -> Vec<Inst> {
        let slack = match self.dur {
            Dur::Secs(d) => d,
            Dur::Days(n) => SignedDuration::from_hours(24 * (n + 1)),
        };
        let mut cands: Vec<(Timestamp, DateTime)> = Vec::new();
        match self
            .rule
            .as_ref()
            .filter(|r| r.freq != super::rrule::Freq::Other)
        {
            Some(rule) => {
                let utc = jiff::tz::TimeZone::UTC;
                let pad = |ts: Timestamp, days: i64| {
                    Span::new()
                        .try_days(days)
                        .ok()
                        .and_then(|s| utc.to_datetime(ts).checked_add(s).ok())
                };
                let lo_ts = from.checked_sub(slack).unwrap_or(Timestamp::MIN);
                if let (Some(lo), Some(hi)) = (pad(lo_ts, -2), pad(to, 2)) {
                    for w in super::rrule::expand(rule, self.start.wall, lo, hi, &self.zone, cap) {
                        if let Some(t) = self.zone.at(w) {
                            cands.push((t, w));
                        }
                    }
                }
            }
            None => cands.extend(self.start.ts(&self.zone).map(|t| (t, self.start.wall))),
        }
        for r in self.rdates.iter().take(cap) {
            if let Some(t) = r.ts(&self.zone) {
                cands.push((t, r.wall));
            }
        }
        cands
            .into_iter()
            .filter(|(t, w)| !self.ex_ts.contains(t) && !self.ex_days.contains(&w.date()))
            .filter_map(|(t, w)| self.bounds(t, w))
            .collect()
    }
}

fn days_between(a: Date, b: Date) -> i64 {
    a.until(b).map_or(1, |s| i64::from(s.get_days()))
}
