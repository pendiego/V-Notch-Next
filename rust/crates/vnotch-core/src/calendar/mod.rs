//! iCalendar (RFC 5545) feeds: resolves the events that occur inside a time window.
//!
//! Series are expanded in the event's own zone (a 09:00 meeting stays 09:00 across DST) and only around the window.
//! An instance replaced by a `RECURRENCE-ID` override is removed and the override takes its place; `RANGE=THISANDFUTURE`
//! is ignored (the override applies to its one instance).

#![allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::too_many_arguments,
    reason = "RFC 5545 reading is long match-on-keyword code and short date names (y, m, d) read best"
)]

mod ical;
mod rrule;
#[cfg(test)]
mod tests;
mod tz;

/// The first https link in `text` that points to Teams, Zoom or Google Meet, with surrounding punctuation trimmed.
#[must_use]
pub fn meeting_link(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(offset) = lower[from..].find("https://") {
        let start = from + offset;
        let rest = &text[start..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
            .unwrap_or(rest.len());
        let candidate = rest[..end].trim_end_matches(['.', ',', ';', ')']);
        if let Some(url) = accepted_meeting_url(candidate) {
            return Some(url);
        }
        from = start + "https://".len();
    }
    None
}

/// `candidate` when its host is a supported meeting provider, keeping the original case in the path.
fn accepted_meeting_url(candidate: &str) -> Option<String> {
    let rest = candidate.strip_prefix("https://")?;
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..host_end];
    if host.is_empty() || host.contains('@') || host.contains(':') {
        return None;
    }
    let host = host.to_ascii_lowercase();
    let allowed = matches!(
        host.as_str(),
        "meet.google.com" | "teams.microsoft.com" | "teams.live.com" | "zoom.us"
    ) || host.ends_with(".zoom.us");
    allowed.then(|| candidate.to_owned())
}

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Largest feed read, in bytes; a bigger one yields nothing.
const MAX_INPUT: usize = 32 * 1024 * 1024;
/// Most `VEVENT`s read from one feed.
const MAX_EVENTS: usize = 50_000;
/// Most instances taken from one series (and from `RDATE`s).
const MAX_PER_SERIES: usize = 2_000;
/// Most occurrences returned.
const MAX_OUT: usize = 50_000;

/// Whether a calendar entry is a regular event, an open task, or a completed task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EntryKind {
    /// A `VEVENT` calendar event.
    #[default]
    Event,
    /// An open `VTODO` task.
    Task,
    /// A `VTODO` task with `STATUS:COMPLETED`.
    CompletedTask,
}

/// One event occurrence inside the asked window, recurring series already expanded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    /// The event's `UID`.
    pub uid: String,
    /// `SUMMARY`, unescaped; empty when the event has none.
    pub title: String,
    /// `LOCATION`, unescaped; empty when none.
    pub location: String,
    /// First instant of the occurrence. An all-day event starts at local midnight of its first day.
    pub start: Timestamp,
    /// End instant, exclusive. An all-day event ends at local midnight after its last day.
    pub end: Timestamp,
    /// `DTSTART` was a date, not a date-time.
    pub all_day: bool,
    /// Event or `VTODO` task status.
    pub kind: EntryKind,
    /// Teams, Zoom or Meet join link from the event, when it has one.
    pub join_url: Option<String>,
}

/// The occurrences of the events in `ics` that overlap `[from, to)`, sorted by start then title. Floating times and
/// all-day dates are read in `local`.
#[must_use]
pub fn occurrences(ics: &str, from: Timestamp, to: Timestamp, local: &TimeZone) -> Vec<Occurrence> {
    if to <= from || ics.len() > MAX_INPUT {
        return Vec::new();
    }
    let doc = ical::parse(ics, MAX_EVENTS);
    let ctx = tz::Ctx::new(&doc.zones, local);
    let events: Vec<ical::Event> = doc
        .events
        .iter()
        .enumerate()
        .filter_map(|(i, props)| ical::Event::build(props, i, &ctx))
        .collect();

    let masters: HashMap<&str, &ical::Event> = events
        .iter()
        .filter(|e| e.rid.is_none())
        .map(|e| (e.uid.as_str(), e))
        .collect();
    // Original start of every overridden instance, cancelled overrides included.
    let overridden: HashSet<(&str, Timestamp)> = events
        .iter()
        .filter_map(|e| {
            let rid = e.rid.as_ref()?;
            let zone = masters.get(e.uid.as_str()).map_or(&e.zone, |m| &m.zone);
            Some((e.uid.as_str(), rid.ts(zone)?))
        })
        .collect();

    let mut out = Vec::new();
    let mut seen: HashSet<(&str, Timestamp)> = HashSet::new();
    for e in &events {
        if e.cancelled {
            continue;
        }
        let insts = if e.rid.is_some() {
            e.first().into_iter().collect()
        } else {
            e.instances(from, to, MAX_PER_SERIES)
        };
        for i in insts {
            let overlaps = i.start < to && (i.end > from || i.start >= from);
            if !overlaps || overridden.contains(&(e.uid.as_str(), i.start)) && e.rid.is_none() {
                continue;
            }
            if seen.insert((e.uid.as_str(), i.start)) {
                out.push(Occurrence {
                    uid: e.uid.clone(),
                    title: e.title.clone(),
                    location: e.location.clone(),
                    start: i.start,
                    end: i.end,
                    all_day: e.all_day(),
                    kind: e.kind,
                    join_url: e.join_url.clone(),
                });
            }
        }
        if out.len() >= MAX_OUT {
            break;
        }
    }
    out.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.title.cmp(&b.title)));
    out
}
