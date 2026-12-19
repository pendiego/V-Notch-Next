//! Fixtures are inline feeds; the window is a few days in December 2026.

#![allow(clippy::assert_is_empty, clippy::too_many_lines, reason = "table-style fixtures")]

use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::{EntryKind, Occurrence, occurrences};

fn ts(s: &str) -> Timestamp {
    s.parse().unwrap_or(Timestamp::UNIX_EPOCH)
}

fn feed(body: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{body}END:VCALENDAR\r\n")
}

fn run(body: &str, from: &str, to: &str, tz: &str) -> Vec<Occurrence> {
    let local = TimeZone::get(tz).unwrap_or(TimeZone::UTC);
    occurrences(&feed(body), ts(from), ts(to), &local)
}

/// Window: Monday 2026-12-14 (UTC) for one day.
fn today(body: &str) -> Vec<Occurrence> {
    run(body, "2026-12-14T00:00:00Z", "2026-12-15T00:00:00Z", "UTC")
}

fn starts(o: &[Occurrence]) -> Vec<String> {
    o.iter().map(|x| x.start.to_string()).collect()
}

fn ev(lines: &str) -> String {
    format!("BEGIN:VEVENT\r\n{lines}END:VEVENT\r\n")
}

#[test]
fn timed_event_inside_and_outside() {
    let body =
        ev("UID:a\r\nSUMMARY:Standup\r\nDTSTART:20261214T090000Z\r\nDTEND:20261214T093000Z\r\n");
    let o = today(&body);
    assert_eq!(starts(&o), ["2026-12-14T09:00:00Z"]);
    assert_eq!(o[0].end, ts("2026-12-14T09:30:00Z"));
    assert!(!o[0].all_day);
    assert!(run(&body, "2026-12-15T00:00:00Z", "2026-12-16T00:00:00Z", "UTC").is_empty());
    // Ends exactly at the window start: not inside.
    assert!(run(&body, "2026-12-14T09:30:00Z", "2026-12-15T00:00:00Z", "UTC").is_empty());
}

#[test]
fn all_day_single_and_multi() {
    let single = ev("UID:s\r\nSUMMARY:Holiday\r\nDTSTART;VALUE=DATE:20261214\r\n");
    let o = today(&single);
    assert_eq!(
        (o[0].start, o[0].end, o[0].all_day),
        (ts("2026-12-14T00:00:00Z"), ts("2026-12-15T00:00:00Z"), true)
    );
    let multi = ev("UID:m\r\nDTSTART;VALUE=DATE:20261212\r\nDTEND;VALUE=DATE:20261215\r\n");
    let o = today(&multi);
    assert_eq!(
        (o[0].start, o[0].end),
        (ts("2026-12-12T00:00:00Z"), ts("2026-12-15T00:00:00Z"))
    );
    // DTEND is exclusive: the 15th is free.
    assert!(
        run(
            &multi,
            "2026-12-15T00:00:00Z",
            "2026-12-16T00:00:00Z",
            "UTC"
        )
        .is_empty()
    );
    // Read in the local zone.
    let o = run(
        &single,
        "2026-12-14T00:00:00Z",
        "2026-12-15T00:00:00Z",
        "America/Sao_Paulo",
    );
    assert_eq!(o[0].start, ts("2026-12-14T03:00:00Z"));
}

#[test]
fn old_weekly_series_occurs_today() {
    let body = ev(
        "UID:w\r\nSUMMARY:Weekly\r\nDTSTART:20260608T100000Z\r\nDTEND:20260608T110000Z\r\nRRULE:FREQ=WEEKLY\r\n",
    );
    assert_eq!(starts(&today(&body)), ["2026-12-14T10:00:00Z"]);
}

#[test]
fn cancelled_override_removes_one_instance() {
    let body = format!(
        "{}{}",
        ev(
            "UID:w\r\nSUMMARY:Weekly\r\nDTSTART:20260608T100000Z\r\nDTEND:20260608T110000Z\r\nRRULE:FREQ=WEEKLY\r\n"
        ),
        ev(
            "UID:w\r\nRECURRENCE-ID:20261214T100000Z\r\nSTATUS:CANCELLED\r\nDTSTART:20261214T100000Z\r\nSUMMARY:Weekly\r\n"
        )
    );
    assert!(today(&body).is_empty());
    let next = run(&body, "2026-12-21T00:00:00Z", "2026-12-22T00:00:00Z", "UTC");
    assert_eq!(starts(&next), ["2026-12-21T10:00:00Z"]);
}

#[test]
fn override_moves_instance_in_and_out_of_window() {
    let master = ev(
        "UID:w\r\nSUMMARY:Weekly\r\nDTSTART:20260608T100000Z\r\nDTEND:20260608T110000Z\r\nRRULE:FREQ=WEEKLY\r\n",
    );
    // Today's instance moved to tomorrow: today empty, tomorrow has the new slot only.
    let out = format!(
        "{master}{}",
        ev(
            "UID:w\r\nRECURRENCE-ID:20261214T100000Z\r\nDTSTART:20261215T150000Z\r\nDTEND:20261215T160000Z\r\nSUMMARY:Moved\r\n"
        )
    );
    assert!(today(&out).is_empty());
    let o = run(&out, "2026-12-15T00:00:00Z", "2026-12-16T00:00:00Z", "UTC");
    assert_eq!(
        (o[0].title.as_str(), o[0].start),
        ("Moved", ts("2026-12-15T15:00:00Z"))
    );
    // Next week's instance moved into today.
    let into = format!(
        "{master}{}",
        ev(
            "UID:w\r\nRECURRENCE-ID:20261221T100000Z\r\nDTSTART:20261214T180000Z\r\nDTEND:20261214T190000Z\r\nSUMMARY:Earlier\r\n"
        )
    );
    let o = today(&into);
    assert_eq!(
        o.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(),
        ["Weekly", "Earlier"]
    );
    assert!(run(&into, "2026-12-21T00:00:00Z", "2026-12-22T00:00:00Z", "UTC").is_empty());
}

#[test]
fn override_in_another_zone_and_without_master() {
    let master = ev(
        "UID:z\r\nDTSTART;TZID=Europe/Berlin:20260608T090000\r\nRRULE:FREQ=WEEKLY\r\nSUMMARY:Z\r\n",
    );
    // 09:00 Berlin (CET) on the 14th = 08:00Z; override names it in New York time.
    let body = format!(
        "{master}{}",
        ev(
            "UID:z\r\nRECURRENCE-ID;TZID=America/New_York:20261214T030000\r\nDTSTART;TZID=America/New_York:20261214T100000\r\nSUMMARY:Shifted\r\n"
        )
    );
    let o = today(&body);
    assert_eq!(o.len(), 1);
    assert_eq!(
        (o[0].title.as_str(), o[0].start),
        ("Shifted", ts("2026-12-14T15:00:00Z"))
    );
    let orphan = ev(
        "UID:o\r\nRECURRENCE-ID:20261214T100000Z\r\nDTSTART:20261214T110000Z\r\nSUMMARY:Alone\r\n",
    );
    assert_eq!(starts(&today(&orphan)), ["2026-12-14T11:00:00Z"]);
}

#[test]
fn exdate_until_count() {
    let ex =
        ev("UID:e\r\nDTSTART:20261207T100000Z\r\nRRULE:FREQ=WEEKLY\r\nEXDATE:20261214T100000Z\r\n");
    assert!(today(&ex).is_empty());
    let all = ev(
        "UID:e2\r\nDTSTART:20261214T100000Z\r\nRRULE:FREQ=DAILY;COUNT=2\r\nEXDATE:20261214T100000Z,20261215T100000Z\r\n",
    );
    assert!(today(&all).is_empty());
    let until =
        ev("UID:u\r\nDTSTART:20260601T100000Z\r\nRRULE:FREQ=WEEKLY;UNTIL=20261207T100000Z\r\n");
    assert!(today(&until).is_empty());
    let until_date =
        ev("UID:u2\r\nDTSTART;VALUE=DATE:20261201\r\nRRULE:FREQ=DAILY;UNTIL=20261214\r\n");
    assert_eq!(today(&until_date).len(), 1);
    // COUNT counts instances before the window: 4 weekly from Nov 23 = 23, 30, Dec 7, Dec 14.
    let c4 = ev("UID:c\r\nDTSTART:20261123T100000Z\r\nRRULE:FREQ=WEEKLY;COUNT=4\r\n");
    assert_eq!(today(&c4).len(), 1);
    let c3 = ev("UID:c3\r\nDTSTART:20261123T100000Z\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\n");
    assert!(today(&c3).is_empty());
    // An EXDATE'd instance still counts: COUNT=2 daily from the 13th, the 13th removed, the 14th is the last.
    let cx = ev(
        "UID:cx\r\nDTSTART:20261213T100000Z\r\nRRULE:FREQ=DAILY;COUNT=2\r\nEXDATE:20261213T100000Z\r\n",
    );
    assert_eq!(today(&cx).len(), 1);
    assert!(run(&cx, "2026-12-15T00:00:00Z", "2026-12-16T00:00:00Z", "UTC").is_empty());
}

#[test]
fn rdate_adds_instance() {
    let body = ev(
        "UID:r\r\nDTSTART:20261201T100000Z\r\nDTEND:20261201T110000Z\r\nRDATE:20261214T120000Z\r\n",
    );
    let o = today(&body);
    assert_eq!(
        (starts(&o), o[0].end),
        (
            vec!["2026-12-14T12:00:00Z".to_owned()],
            ts("2026-12-14T13:00:00Z")
        )
    );
}

#[test]
fn monthly_and_yearly_rules() {
    // Last Friday of the month: 2026-12-25.
    let fri = ev("UID:f\r\nDTSTART:20260101T100000Z\r\nRRULE:FREQ=MONTHLY;BYDAY=-1FR\r\n");
    assert_eq!(
        starts(&run(
            &fri,
            "2026-12-01T00:00:00Z",
            "2027-01-01T00:00:00Z",
            "UTC"
        )),
        ["2026-12-25T10:00:00Z"]
    );
    // Last day of the month.
    let last = ev("UID:l\r\nDTSTART:20260131T100000Z\r\nRRULE:FREQ=MONTHLY;BYMONTHDAY=-1\r\n");
    let o = run(&last, "2026-11-01T00:00:00Z", "2027-03-01T00:00:00Z", "UTC");
    assert_eq!(
        starts(&o),
        [
            "2026-11-30T10:00:00Z",
            "2026-12-31T10:00:00Z",
            "2027-01-31T10:00:00Z",
            "2027-02-28T10:00:00Z"
        ]
    );
    // Second Tuesday via BYSETPOS.
    let pos =
        ev("UID:p\r\nDTSTART:20260101T100000Z\r\nRRULE:FREQ=MONTHLY;BYDAY=TU,TH;BYSETPOS=2\r\n");
    assert_eq!(
        starts(&run(
            &pos,
            "2026-12-01T00:00:00Z",
            "2027-01-01T00:00:00Z",
            "UTC"
        )),
        ["2026-12-03T10:00:00Z"]
    );
    // Yearly on a date, years back.
    let year = ev("UID:y\r\nDTSTART;VALUE=DATE:20100214\r\nRRULE:FREQ=YEARLY\r\n");
    assert_eq!(
        run(&year, "2027-02-14T00:00:00Z", "2027-02-15T00:00:00Z", "UTC").len(),
        1
    );
    let ymd =
        ev("UID:y2\r\nDTSTART:20200101T100000Z\r\nRRULE:FREQ=YEARLY;BYMONTH=12;BYDAY=2MO\r\n");
    assert_eq!(starts(&today(&ymd)), ["2026-12-14T10:00:00Z"]);
}

#[test]
fn weekly_multi_day_interval_two() {
    // Mon+Wed every second week from the week of 2026-11-30 (starts on its Monday-less Wed Dec 2): Dec 7/9 are skipped.
    let body =
        ev("UID:b\r\nDTSTART:20261130T100000Z\r\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE\r\n");
    let o = run(&body, "2026-12-01T00:00:00Z", "2026-12-21T00:00:00Z", "UTC");
    assert_eq!(
        starts(&o),
        [
            "2026-12-02T10:00:00Z",
            "2026-12-14T10:00:00Z",
            "2026-12-16T10:00:00Z"
        ]
    );
}

#[test]
fn zones_and_dst() {
    let sp = ev("UID:s\r\nDTSTART;TZID=America/Sao_Paulo:20261214T100000\r\n");
    assert_eq!(starts(&today(&sp)), ["2026-12-14T13:00:00Z"]);
    let floating = ev("UID:f\r\nDTSTART:20261214T100000\r\n");
    assert_eq!(
        starts(&run(
            &floating,
            "2026-12-14T00:00:00Z",
            "2026-12-15T12:00:00Z",
            "America/Sao_Paulo"
        )),
        ["2026-12-14T13:00:00Z"]
    );
    // Berlin DST ends 2026-10-25: 09:00 stays 09:00 local (07:00Z before, 08:00Z after).
    let dst =
        ev("UID:d\r\nDTSTART;TZID=Europe/Berlin:20261019T090000\r\nRRULE:FREQ=WEEKLY;COUNT=2\r\n");
    let o = run(&dst, "2026-10-01T00:00:00Z", "2026-11-30T00:00:00Z", "UTC");
    assert_eq!(starts(&o), ["2026-10-19T07:00:00Z", "2026-10-26T08:00:00Z"]);
    // A time inside the spring gap does not panic.
    let gap = ev("UID:g\r\nDTSTART;TZID=Europe/Berlin:20260329T023000\r\n");
    assert_eq!(
        run(&gap, "2026-03-29T00:00:00Z", "2026-03-30T00:00:00Z", "UTC").len(),
        1
    );
}

#[test]
fn windows_tzid_from_vtimezone() {
    let tz = "BEGIN:VTIMEZONE\r\nTZID:W. Europe Standard Time\r\nBEGIN:STANDARD\r\nDTSTART:16011028T030000\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=10\r\nEND:STANDARD\r\nBEGIN:DAYLIGHT\r\nDTSTART:16010325T020000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=3\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n";
    let body = format!(
        "{tz}{}",
        ev(
            "UID:w\r\nDTSTART;TZID=W. Europe Standard Time:20260714T100000\r\nRRULE:FREQ=MONTHLY;COUNT=6\r\n"
        )
    );
    let o = run(&body, "2026-07-01T00:00:00Z", "2026-12-31T00:00:00Z", "UTC");
    assert_eq!(
        starts(&o),
        [
            "2026-07-14T08:00:00Z",
            "2026-08-14T08:00:00Z",
            "2026-09-14T08:00:00Z",
            "2026-10-14T08:00:00Z",
            "2026-11-14T09:00:00Z",
            "2026-12-14T09:00:00Z"
        ]
    );
    let unknown = ev("UID:u\r\nDTSTART;TZID=Nowhere Standard Time:20261214T100000\r\n");
    assert_eq!(starts(&today(&unknown)), ["2026-12-14T10:00:00Z"]);
}

#[test]
fn folding_and_escapes() {
    let body = ev(
        "UID:t\r\nSUMMARY:Planning\\, part\r\n  one\\nline2\\;x\\\\\r\nLOCATION:Room\r\n\t5\r\nDTSTART:20261214T090000Z\r\n",
    );
    let o = today(&body);
    assert_eq!(o[0].title, "Planning, part one\nline2;x\\");
    assert_eq!(o[0].location, "Room5");
    let lf = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:l\nDTSTART:20261214T090000Z\nBEGIN:VALARM\nTRIGGER:-PT5M\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n";
    assert_eq!(
        occurrences(
            lf,
            ts("2026-12-14T00:00:00Z"),
            ts("2026-12-15T00:00:00Z"),
            &TimeZone::UTC
        )
        .len(),
        1
    );
}

#[test]
fn non_events_cancelled_and_duration() {
    let journal = "BEGIN:VJOURNAL\r\nUID:t\r\nDTSTART:20261214T090000Z\r\nEND:VJOURNAL\r\n";
    assert!(today(journal).is_empty());
    let cancelled = ev("UID:c\r\nDTSTART:20261214T090000Z\r\nSTATUS:CANCELLED\r\n");
    assert!(today(&cancelled).is_empty());
    let dur = ev("UID:d\r\nDTSTART:20261214T090000Z\r\nDURATION:PT1H30M\r\n");
    assert_eq!(today(&dur)[0].end, ts("2026-12-14T10:30:00Z"));
    let overnight = ev("UID:n\r\nDTSTART:20261213T230000Z\r\nDTEND:20261214T010000Z\r\n");
    assert_eq!(today(&overnight).len(), 1);
}

#[test]
fn vtodo_due_all_day_completed_and_dtstart_fallback() {
    let timed = "BEGIN:VTODO\r\nUID:t1\r\nSUMMARY:Submit report\r\nDUE:20261214T170000Z\r\nEND:VTODO\r\n";
    let o = today(timed);
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].kind, EntryKind::Task);
    assert!(!o[0].all_day);
    assert_eq!(o[0].start, ts("2026-12-14T17:00:00Z"));
    assert_eq!(o[0].end, ts("2026-12-14T17:00:00Z"));

    let all_day = "BEGIN:VTODO\r\nUID:t2\r\nSUMMARY:Pay bills\r\nDUE;VALUE=DATE:20261214\r\nEND:VTODO\r\n";
    let o = today(all_day);
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].kind, EntryKind::Task);
    assert!(o[0].all_day);
    assert_eq!(o[0].start, ts("2026-12-14T00:00:00Z"));
    assert_eq!(o[0].end, ts("2026-12-15T00:00:00Z"));

    let completed = "BEGIN:VTODO\r\nUID:t3\r\nSUMMARY:Done task\r\nDUE:20261214T120000Z\r\nSTATUS:COMPLETED\r\nEND:VTODO\r\n";
    let o = today(completed);
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].kind, EntryKind::CompletedTask);

    let dtstart_only = "BEGIN:VTODO\r\nUID:t4\r\nSUMMARY:Start only\r\nDTSTART:20261214T090000Z\r\nEND:VTODO\r\n";
    let o = today(dtstart_only);
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].kind, EntryKind::Task);
    assert_eq!(o[0].start, ts("2026-12-14T09:00:00Z"));
    assert_eq!(o[0].end, ts("2026-12-14T09:00:00Z"));

    let spanned = "BEGIN:VTODO\r\nUID:t5\r\nSUMMARY:Span\r\nDTSTART:20261214T090000Z\r\nDUE:20261214T110000Z\r\nEND:VTODO\r\n";
    let o = today(spanned);
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].kind, EntryKind::Task);
    assert_eq!(o[0].start, ts("2026-12-14T09:00:00Z"));
    assert_eq!(o[0].end, ts("2026-12-14T11:00:00Z"));
}

#[test]
fn duplicates_collapse() {
    let one = ev("UID:d\r\nSUMMARY:X\r\nDTSTART:20261214T090000Z\r\n");
    assert_eq!(today(&format!("{one}{one}")).len(), 1);
}

#[test]
fn malformed_input_never_panics() {
    let cases = [
        "",
        "garbage",
        ":::;;;",
        "BEGIN:VEVENT",
        "BEGIN:VEVENT\r\nDTSTART:",
        "BEGIN:VEVENT\r\nDTSTART:20261314T990000Z\r\nEND:VEVENT",
        "BEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261214T090000Z\r\nRRULE:FREQ=WEEKLY;INTERVAL=0;BYDAY=XX,,;BYSETPOS=999999\r\nEND:VEVENT",
        "BEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261214T090000Z\r\nRRULE:BYDAY=MO\r\nEND:VEVENT",
        "BEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261214T090000Z\r\nRRULE:FREQ=MONTHLY;BYMONTHDAY=0,99,-99;BYMONTH=13\r\nEND:VEVENT",
        "BEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261214T090000Z\r\nDURATION:PXXX\r\nEND:VEVENT\r\nEND:VEVENT\r\nEND:VCALENDAR",
        "BEGIN:VEVENT\r\nUID:x\r\nDTSTART:99991231T235959Z\r\nRRULE:FREQ=YEARLY\r\nEND:VEVENT",
        "BEGIN:VEVENT\r\nUID:x\r\nDTSTART;VALUE=DATE:00010101\r\nRRULE:FREQ=DAILY;INTERVAL=1000000\r\nEND:VEVENT",
        "BEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261214T090000Z\r\nDTEND;VALUE=DATE:99991231\r\nRRULE:FREQ=DAILY;COUNT=4294967295\r\nEND:VEVENT",
        "BEGIN:VEVENT\r\nDTSTART;TZID=\"a:b\r\n\r\nüñí:ç\r\nEND:VEVENT",
    ];
    for c in cases {
        let _ = occurrences(
            c,
            ts("2026-12-14T00:00:00Z"),
            ts("2026-12-15T00:00:00Z"),
            &TimeZone::UTC,
        );
    }
}

#[test]
fn sub_daily_and_huge_series_are_bounded() {
    let secondly = ev("UID:s\r\nDTSTART:20260101T000000Z\r\nRRULE:FREQ=SECONDLY\r\n");
    assert!(today(&secondly).len() <= 1);
    let counted = ev("UID:c\r\nDTSTART:19700101T000000Z\r\nRRULE:FREQ=DAILY;COUNT=1000000\r\n");
    assert_eq!(today(&counted).len(), 1);
    let wide = run(
        &counted,
        "2026-01-01T00:00:00Z",
        "2030-01-01T00:00:00Z",
        "UTC",
    );
    assert!(wide.len() <= super::MAX_PER_SERIES);
}


#[test]
fn meeting_link_accepts_supported_hosts_only() {
    use super::meeting_link;
    assert_eq!(
        meeting_link("Join https://meet.google.com/abc-defg-hij.").as_deref(),
        Some("https://meet.google.com/abc-defg-hij")
    );
    assert_eq!(
        meeting_link("https://us02web.zoom.us/j/12345?pwd=x").as_deref(),
        Some("https://us02web.zoom.us/j/12345?pwd=x")
    );
    assert!(meeting_link("https://teams.microsoft.com/l/meetup-join/1").is_some());
    assert!(meeting_link("https://evil.example/meet.google.com").is_none());
    assert!(meeting_link("http://meet.google.com/abc").is_none());
    assert!(meeting_link("javascript:alert(1)").is_none());
    assert!(meeting_link("https://zoom.us.evil.example/j/1").is_none());
}

#[test]
fn event_with_google_conference_gets_join_url() {
    let body = ev("UID:m1\r\nSUMMARY:Call\r\nDTSTART:20261214T090000Z\r\nDTEND:20261214T093000Z\r\nX-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\r\n");
    let o = today(&body);
    assert_eq!(o.len(), 1);
    assert_eq!(
        o[0].join_url.as_deref(),
        Some("https://meet.google.com/abc-defg-hij")
    );
}

#[test]
fn event_without_meeting_link_has_none() {
    let body = ev("UID:m2\r\nSUMMARY:Call\r\nDTSTART:20261214T090000Z\r\nDTEND:20261214T093000Z\r\nDESCRIPTION:https://example.com/call\r\n");
    let o = today(&body);
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].join_url, None);
}
