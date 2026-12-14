//! Time zones of a feed: IANA names through jiff, `VTIMEZONE` blocks (Outlook/Windows names) as the fallback.

use std::collections::HashMap;
use std::sync::Arc;

use jiff::civil::DateTime;
use jiff::tz::{Offset, TimeZone};
use jiff::{Span, Timestamp};

use super::ical::{Prop, RawZone, Value, parse_value};
use super::rrule::{Rule, expand};

/// A zone wall-clock times are read in.
#[derive(Debug, Clone)]
pub(super) enum Zone {
    Tz(TimeZone),
    Vtz(Arc<Vtz>),
}

impl Zone {
    pub(super) fn utc() -> Self {
        Self::Tz(TimeZone::UTC)
    }

    /// The instant of `wall` in this zone. A DST gap or fold resolves the `compatible` way (never fails there).
    pub(super) fn at(&self, wall: DateTime) -> Option<Timestamp> {
        match self {
            Self::Tz(tz) => tz.to_ambiguous_timestamp(wall).compatible().ok(),
            Self::Vtz(v) => v.at(wall),
        }
    }
}

/// One `STANDARD` or `DAYLIGHT` block: from `onset` (and each recurrence) the offset is `to`.
#[derive(Debug)]
struct Sub {
    onset: DateTime,
    from: i32,
    to: i32,
    rule: Option<Rule>,
    rdates: Vec<DateTime>,
}

impl Sub {
    /// The latest onset at or before `wall` (wall clock in the offset before the change).
    fn latest_onset(&self, wall: DateTime) -> Option<DateTime> {
        if self.onset > wall {
            return None;
        }
        let mut best = self.onset;
        for r in &self.rdates {
            if *r <= wall && *r > best {
                best = *r;
            }
        }
        if let Some(rule) = &self.rule {
            let near = wall
                .checked_sub(Span::new().days(1100))
                .unwrap_or(self.onset);
            let mut hits = expand(rule, self.onset, near, wall, &Zone::utc(), 4000);
            if hits.is_empty() {
                // shortcut: a rule that ended over three years ago falls back to its first onset when the near window is empty.
                hits = expand(rule, self.onset, self.onset, wall, &Zone::utc(), 4000);
            }
            if let Some(last) = hits.last() {
                best = best.max(*last);
            }
        }
        Some(best)
    }
}

/// A `VTIMEZONE` component.
#[derive(Debug, Default)]
pub(super) struct Vtz {
    subs: Vec<Sub>,
}

impl Vtz {
    fn at(&self, wall: DateTime) -> Option<Timestamp> {
        let mut best: Option<(DateTime, i32)> = None;
        for s in &self.subs {
            if let Some(o) = s.latest_onset(wall)
                && best.is_none_or(|(b, _)| o > b)
            {
                best = Some((o, s.to));
            }
        }
        let secs = match best {
            Some((_, to)) => to,
            // Before every onset: the offset the earliest block replaced.
            None => self.subs.iter().min_by_key(|s| s.onset)?.from,
        };
        Offset::from_seconds(secs).ok()?.to_timestamp(wall).ok()
    }
}

/// `+HHMM` / `-HHMMSS` to seconds.
fn parse_offset(v: &str) -> Option<i32> {
    let v = v.trim();
    let (sign, rest) = match v.as_bytes().first()? {
        b'-' => (-1, v.get(1..)?),
        b'+' => (1, v.get(1..)?),
        _ => (1, v),
    };
    let num = |a: usize, b: usize| -> Option<i32> { rest.get(a..b)?.parse().ok() };
    let secs =
        num(0, 2)? * 3600 + num(2, 4)? * 60 + rest.get(4..6).map_or(Some(0), |s| s.parse().ok())?;
    Some(sign * secs)
}

fn build_sub(props: &[Prop]) -> Option<Sub> {
    let mut onset = None;
    let (mut from, mut to) = (None, None);
    let mut rule = None;
    let mut rdates = Vec::new();
    for p in props {
        match p.name.as_str() {
            "DTSTART" => {
                if let Some(Value::Local(d) | Value::Utc(d)) = parse_value(&p.value) {
                    onset = Some(d);
                }
            }
            "TZOFFSETFROM" => from = parse_offset(&p.value),
            "TZOFFSETTO" => to = parse_offset(&p.value),
            "RRULE" => rule = Rule::parse(&p.value),
            "RDATE" => {
                rdates.extend(p.value.split(',').filter_map(|v| match parse_value(v) {
                    Some(Value::Local(d) | Value::Utc(d)) => Some(d),
                    _ => None,
                }));
            }
            _ => {}
        }
    }
    let to = to?;
    Some(Sub {
        onset: onset?,
        from: from.unwrap_or(to),
        to,
        rule,
        rdates,
    })
}

/// Zones in effect while reading one feed.
pub(super) struct Ctx {
    pub(super) local: TimeZone,
    zones: HashMap<String, Arc<Vtz>>,
}

impl Ctx {
    pub(super) fn new(raw: &[RawZone], local: &TimeZone) -> Self {
        let mut zones = HashMap::new();
        for z in raw {
            let subs: Vec<Sub> = z.subs.iter().filter_map(|s| build_sub(s)).collect();
            if !subs.is_empty() {
                zones.insert(z.tzid.clone(), Arc::new(Vtz { subs }));
            }
        }
        Self {
            local: local.clone(),
            zones,
        }
    }

    /// The zone named by a `TZID` parameter: IANA first, then the feed's own `VTIMEZONE`; `None` reads as floating.
    pub(super) fn zone(&self, tzid: &str) -> Option<Zone> {
        let tzid = tzid.trim().trim_matches('"');
        if let Ok(tz) = TimeZone::get(tzid) {
            return Some(Zone::Tz(tz));
        }
        self.zones.get(tzid).map(|v| Zone::Vtz(Arc::clone(v)))
    }
}
