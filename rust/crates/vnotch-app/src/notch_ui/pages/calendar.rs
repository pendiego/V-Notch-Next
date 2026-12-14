//! The Calendar page on Slint: today's and the coming days' events from the iCal feeds, grouped by day. The rows are
//! cut into pages by height and the wheel turns the page (as on the Battery page); `ui/notch/pages/calendar.slint`
//! draws what this file pushes. The feed runs only while the page is the active one ([`NotchPage::shown`]).
//!
//! For the offscreen snapshot tool, `VNOTCH_CALENDAR_SAMPLE=calendar|calendarmany|calendarempty|calendarnosources`
//! shows labeled sample events or an empty state (the app never sets it).

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use vnotch_core::calendar::Occurrence;
use vnotch_core::platform::shell_state::NotchView;

use super::{NotchPage, PageCx};
use crate::calendar_feed::{CalendarFeed, Event, FeedState, Snapshot, config_key};
use crate::draw::{month_abbreviation, weekday_abbreviation};
use crate::notch_ui::bridge::Wake;
use crate::slint_ui::generated::{CalendarBridge, CalendarCellData, CalendarRowData};
use crate::{i18n, icon_data};

/// How often the highlight of the running event and the dimming of past ones are refreshed.
const POLL: Duration = Duration::from_secs(30);
/// Where the first row starts (under the nav row) and the bottom of the content area.
const TOP: f32 = 44.0;
const BOTTOM: f32 = 208.0;
const HEADER_H: f32 = 22.0;
const EVENT_H: f32 = 32.0;
/// Source colours repeat after this many sources.
const SOURCE_COLOURS: usize = 4;

/// One line of a page: a day header (`day`, `None`) or an event (`day`, its index in the day).
type Line = (usize, Option<usize>);

/// Cuts days of `sizes[day]` events into pages of [`BOTTOM`] - [`TOP`] height. A day that continues on the next page
/// gets its header again, and a header is never the last line of a page.
fn paginate(sizes: &[usize]) -> Vec<Vec<Line>> {
    let mut pages: Vec<Vec<Line>> = vec![Vec::new()];
    let mut used = 0.0;
    for (day, &count) in sizes.iter().enumerate() {
        let mut need_head = true;
        for k in 0..count {
            let need = EVENT_H + if need_head { HEADER_H } else { 0.0 };
            if used + need > BOTTOM - TOP && used > 0.0 {
                pages.push(Vec::new());
                used = 0.0;
                need_head = true;
            }
            if let Some(page) = pages.last_mut() {
                if need_head {
                    page.push((day, None));
                    used += HEADER_H;
                    need_head = false;
                }
                page.push((day, Some(k)));
                used += EVENT_H;
            }
        }
    }
    pages
}

/// "09:30" or "9:30 AM".
fn clock(at: Timestamp, tz: &TimeZone, h24: bool) -> String {
    let z = at.to_zoned(tz.clone());
    let (hour, minute) = (z.hour(), z.minute());
    if h24 {
        format!("{hour:02}:{minute:02}")
    } else {
        let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
        format!("{h12}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" })
    }
}

/// "Mon 14 Dec", in the language of the app.
fn date_text(date: Date) -> String {
    let culture = i18n::culture();
    format!(
        "{} {} {}",
        weekday_abbreviation(&culture, i32::from(date.weekday().to_sunday_zero_offset())),
        date.day(),
        month_abbreviation(&culture, i32::from(date.month()))
    )
}

/// The day an event is listed under: its first day, or today when it began earlier and still runs.
fn day_of(event: &Event, today: Date, tz: &TimeZone) -> Date {
    event.occ.start.to_zoned(tz.clone()).date().max(today)
}

/// Every local day an occurrence touches; `end` is exclusive, so an all-day event of one day stays on that day.
fn local_days(occ: &Occurrence, tz: &TimeZone) -> Vec<Date> {
    let first = occ.start.to_zoned(tz.clone()).date();
    let end = occ.end.to_zoned(tz.clone());
    let last = if occ.end > occ.start && end.time() == jiff::civil::Time::midnight() {
        end.date().yesterday().unwrap_or(first)
    } else {
        end.date()
    };
    let mut days = Vec::new();
    let mut day = first;
    while day <= last.max(first) {
        days.push(day);
        match day.tomorrow() {
            Ok(next) => day = next,
            Err(_) => break,
        }
    }
    days
}

fn is_past(occ: &Occurrence, now: Timestamp) -> bool {
    !occ.all_day && occ.end <= now
}

/// The title and place a row shows: with `hide` set, "Busy" and nothing, whatever the event says.
fn shown_text(occ: &Occurrence, hide: bool) -> (String, String) {
    if hide {
        (i18n::tr("calendar.busy"), String::new())
    } else {
        (occ.title.clone(), occ.location.clone())
    }
}

/// How rows are drawn: 24 h clock, and titles replaced by "Busy".
#[derive(Clone, Copy)]
struct Look {
    h24: bool,
    hide_titles: bool,
}

fn row_data(event: &Event, now: Timestamp, tz: &TimeZone, look: Look) -> CalendarRowData {
    let occ = &event.occ;
    let time = if occ.all_day {
        String::new()
    } else if occ.end > occ.start {
        format!(
            "{} \u{2013} {}",
            clock(occ.start, tz, look.h24),
            clock(occ.end, tz, look.h24)
        )
    } else {
        clock(occ.start, tz, look.h24)
    };
    let (title, place) = shown_text(occ, look.hide_titles);
    CalendarRowData {
        kind: 1,
        y: 0.0,
        title: title.into(),
        sub: SharedString::new(),
        time: time.into(),
        place: place.into(),
        all_day: occ.all_day,
        source: i32::try_from(event.source % SOURCE_COLOURS).unwrap_or(0),
        state: if is_past(occ, now) {
            2
        } else {
            i32::from(!occ.all_day && occ.start <= now)
        },
    }
}

/// The month of `today` as 42 cells (six Sunday-first weeks), a dot on each day that has an event.
fn month_cells(today: Date, busy: &[Date]) -> Vec<CalendarCellData> {
    let first = today.first_of_month();
    let lead = usize::try_from(first.weekday().to_sunday_zero_offset()).unwrap_or(0);
    let days = usize::try_from(today.days_in_month()).unwrap_or(30);
    (0..42usize)
        .map(|i| {
            let day = i.checked_sub(lead).filter(|d| *d < days).map_or(0, |d| d + 1);
            let date = u8::try_from(day).ok().filter(|d| *d > 0).and_then(|d| {
                Date::new(today.year(), today.month(), i8::try_from(d).ok()?).ok()
            });
            CalendarCellData {
                day: i32::try_from(day).unwrap_or(0),
                today: date == Some(today),
                past: date.is_some_and(|d| d < today),
                dot: date.is_some_and(|d| busy.contains(&d)),
            }
        })
        .collect()
}

/// What the page shows: its rows, which page of how many, and why the rows may be empty.
#[derive(Clone, PartialEq)]
struct View {
    rows: Vec<CalendarRowData>,
    cells: Vec<CalendarCellData>,
    month_title: String,
    weekdays: Vec<String>,
    mark: String,
    message: &'static str,
    loading: bool,
}

#[allow(
    clippy::too_many_lines,
    reason = "one pass: group by day, paginate, lay out the shown page"
)]
/// Cuts the snapshot into pages and returns page `want` (or the first page that still has something to come).
fn build(snap: &Snapshot, want: Option<usize>, now: Timestamp, look: Look) -> (View, usize, usize) {
    let tz = TimeZone::system();
    let today = now.to_zoned(tz.clone()).date();
    let tomorrow = today.checked_add(Span::new().days(1)).unwrap_or(today);
    let midnight = now
        .to_zoned(tz.clone())
        .start_of_day()
        .map_or(now, |z| z.timestamp());
    let events: Vec<&Event> = snap
        .events
        .iter()
        .filter(|e| e.occ.end > midnight)
        .collect();

    let mut days: Vec<(Date, Vec<&Event>)> = Vec::new();
    for event in events {
        let date = day_of(event, today, &tz);
        match days.last_mut() {
            Some((day, list)) if *day == date => list.push(event),
            _ => days.push((date, vec![event])),
        }
    }
    let busy: Vec<Date> = snap
        .events
        .iter()
        .flat_map(|e| local_days(&e.occ, &tz))
        .collect();
    let culture = i18n::culture();
    let weekdays = (0..7)
        .map(|d| {
            weekday_abbreviation(&culture, d)
                .chars()
                .next()
                .map(|c| c.to_uppercase().collect())
                .unwrap_or_default()
        })
        .collect();
    let month_title = format!(
        "{} {}",
        month_abbreviation(&culture, i32::from(today.month())),
        today.year()
    );
    let sizes: Vec<usize> = days.iter().map(|(_, list)| list.len()).collect();
    let pages = paginate(&sizes);
    let live = pages
        .iter()
        .position(|page| {
            page.iter().any(|&(d, k)| {
                k.and_then(|k| days.get(d)?.1.get(k))
                    .is_some_and(|e| !is_past(&e.occ, now))
            })
        })
        .unwrap_or(0);
    let current = want.unwrap_or(live).min(pages.len() - 1);

    let mut y = TOP;
    let mut rows = Vec::new();
    for &(day, k) in &pages[current] {
        let Some((date, list)) = days.get(day) else {
            continue;
        };
        let mut row = match k {
            None => {
                let (title, sub) = if *date == today {
                    (i18n::tr("calendar.today"), date_text(*date))
                } else if *date == tomorrow {
                    (i18n::tr("calendar.tomorrow"), date_text(*date))
                } else {
                    (date_text(*date), String::new())
                };
                y += HEADER_H;
                CalendarRowData {
                    kind: 0,
                    y: y - HEADER_H,
                    title: title.into(),
                    sub: sub.into(),
                    time: SharedString::new(),
                    place: SharedString::new(),
                    all_day: false,
                    source: 0,
                    state: 0,
                }
            }
            Some(k) => {
                let Some(event) = list.get(k) else { continue };
                y += EVENT_H;
                let mut row = row_data(event, now, &tz, look);
                row.y = y - EVENT_H;
                row
            }
        };
        if row.kind == 1 && row.all_day {
            row.time = i18n::tr("calendar.allDay").into();
        }
        rows.push(row);
    }
    let message = match snap.state {
        FeedState::NoSources => "calendar.noSources",
        FeedState::Error => "calendar.error",
        FeedState::Ok if days.is_empty() => "calendar.empty",
        _ => "",
    };
    let view = View {
        rows,
        cells: month_cells(today, &busy),
        month_title,
        weekdays,
        mark: if pages.len() > 1 {
            format!("{}/{}", current + 1, pages.len())
        } else {
            String::new()
        },
        message,
        loading: snap.state == FeedState::Loading,
    };
    (view, current, pages.len())
}

/// Labeled sample events for the snapshot tool, anchored on today.
#[allow(clippy::too_many_lines, reason = "a table of sample events")]
fn sample(kind: &str) -> Option<Snapshot> {
    let tz = TimeZone::system();
    let now = Timestamp::now();
    let midnight = now.to_zoned(tz.clone()).start_of_day().ok()?;
    let at = |day: i64, minutes: i64| -> Option<Timestamp> {
        let span = Span::new().days(day).minutes(minutes);
        Some(midnight.checked_add(span).ok()?.timestamp())
    };
    let timed = |day: i64, from: i64, len: i64, title: &str, place: &str, source: usize| {
        Some(Event {
            occ: Occurrence {
                uid: title.to_owned(),
                title: format!("Sample: {title}"),
                location: place.to_owned(),
                start: at(day, from)?,
                end: at(day, from + len)?,
                all_day: false,
            },
            source,
        })
    };
    let all_day = |day: i64, title: &str, source: usize| {
        Some(Event {
            occ: Occurrence {
                uid: title.to_owned(),
                title: format!("Sample: {title}"),
                location: String::new(),
                start: at(day, 0)?,
                end: at(day + 1, 0)?,
                all_day: true,
            },
            source,
        })
    };
    let state = |state| Snapshot {
        events: Vec::new(),
        state,
    };
    let events: Vec<Option<Event>> = match kind {
        "calendarempty" => return Some(state(FeedState::Ok)),
        "calendarnosources" => return Some(state(FeedState::NoSources)),
        "calendar" => {
            // The running event is anchored on the clock so the highlight always shows.
            let minutes = (now.as_second() - midnight.timestamp().as_second()) / 60;
            vec![
                timed(0, 0, 1, "Early call", "", 1),
                timed(
                    0,
                    minutes - 20,
                    60,
                    "Design review",
                    "Room 4, second floor",
                    0,
                ),
                timed(0, minutes + 90, 45, "Lunch with Ana", "Cafe Central", 2),
                all_day(0, "Public holiday", 1),
                timed(1, 9 * 60, 30, "Standup", "", 0),
                timed(
                    3,
                    14 * 60,
                    90,
                    "Dentist appointment with a rather long name",
                    "Av. Bento Goncalves 1200",
                    2,
                ),
            ]
        }
        _ => (0..3)
            .flat_map(|day| (0..6).map(move |n| (day, n)))
            .map(|(day, n)| {
                timed(
                    day,
                    8 * 60 + n * 90,
                    60,
                    &format!("Meeting {}", n + 1),
                    if n % 2 == 0 { "Room 2" } else { "" },
                    usize::try_from(n % 3).unwrap_or(0),
                )
            })
            .collect(),
    };
    Some(Snapshot {
        events: events.into_iter().flatten().collect(),
        state: FeedState::Ok,
    })
}

/// The Calendar page's model: the feed, the current page (turned by the wheel) and what the page last got.
pub(crate) struct Calendar {
    feed: CalendarFeed,
    key: String,
    /// The page the wheel chose; `None` shows the first page that still has something to come.
    page: Rc<Cell<Option<usize>>>,
    /// The page shown and the page count, for the wheel callback.
    current: Rc<Cell<usize>>,
    count: Rc<Cell<usize>>,
    shown: Option<View>,
    sample: Option<Snapshot>,
}

impl Default for Calendar {
    fn default() -> Self {
        let sample = std::env::var("VNOTCH_CALENDAR_SAMPLE")
            .ok()
            .and_then(|kind| sample(&kind));
        Self {
            feed: CalendarFeed::start(false),
            key: String::new(),
            page: Rc::new(Cell::new(None)),
            current: Rc::new(Cell::new(0)),
            count: Rc::new(Cell::new(1)),
            shown: None,
            sample,
        }
    }
}

impl NotchPage for Calendar {
    fn id(&self) -> &'static str {
        "calendar"
    }

    fn view(&self) -> NotchView {
        NotchView::Calendar
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        let (page, current, count) = (
            Rc::clone(&self.page),
            Rc::clone(&self.current),
            Rc::clone(&self.count),
        );
        let frames = cx.frames.clone();
        cx.ui.global::<CalendarBridge<'_>>().on_wheel(move |delta| {
            let at = current.get();
            let next = if delta > 0.0 {
                at.saturating_sub(1)
            } else if delta < 0.0 {
                (at + 1).min(count.get().saturating_sub(1))
            } else {
                at
            };
            if next != at {
                page.set(Some(next));
                frames.request();
            }
        });
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        self.feed.set_wanted(shown && self.sample.is_none());
        if shown {
            self.page.set(None);
        }
    }

    #[allow(clippy::too_many_lines, reason = "one push of every bridge property")]
    fn sync(&mut self, cx: &PageCx<'_>, _now: Instant) -> Wake {
        let cfg = crate::settings_ui::live::current();
        let key = config_key(&crate::settings_ui::live::baseline());
        if self.key != key {
            self.key = key;
            self.feed.nudge();
        }
        let snap = self.sample.clone().unwrap_or_else(|| self.feed.snapshot());
        let (view, current, count) = build(
            &snap,
            self.page.get(),
            Timestamp::now(),
            Look {
                h24: cfg.pill_clock_24h,
                hide_titles: cfg.calendar_hide_titles,
            },
        );
        self.current.set(current);
        self.count.set(count);
        if self.shown.as_ref() != Some(&view) {
            let bridge = cx.ui.global::<CalendarBridge<'_>>();
            bridge.set_rows(ModelRc::new(VecModel::from(view.rows.clone())));
            bridge.set_cells(ModelRc::new(VecModel::from(view.cells.clone())));
            bridge.set_month_title(view.month_title.as_str().into());
            bridge.set_weekdays(ModelRc::new(VecModel::from(
                view.weekdays
                    .iter()
                    .map(|w| SharedString::from(w.as_str()))
                    .collect::<Vec<_>>(),
            )));
            bridge.set_loading(view.loading);
            bridge.set_mark(view.mark.as_str().into());
            bridge.set_message(if view.message.is_empty() {
                SharedString::new()
            } else {
                i18n::tr(view.message).into()
            });
            bridge.set_message_icon(
                if view.message == "calendar.error" {
                    icon_data::BAT_WARNING
                } else {
                    icon_data::NAV_CALENDAR
                }
                .into(),
            );
            bridge.set_now_text(i18n::tr("calendar.now").into());
            self.shown = Some(view);
        }
        if self.shown.as_ref().is_some_and(|v| v.loading) {
            Wake::Frame
        } else {
            Wake::After(POLL)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::too_many_lines, reason = "one fixture event and the shown and hidden assertions")]
    fn hiding_titles_shows_busy_and_drops_the_place() {
        let at = Timestamp::from_second(1_700_000_000).unwrap_or(Timestamp::UNIX_EPOCH);
        let event = Event {
            occ: Occurrence {
                uid: "u".into(),
                title: "Secret merger".into(),
                location: "Room 9".into(),
                start: at,
                end: at,
                all_day: false,
            },
            source: 0,
        };
        let tz = TimeZone::UTC;
        let shown = row_data(
            &event,
            at,
            &tz,
            Look {
                h24: true,
                hide_titles: false,
            },
        );
        assert_eq!(
            (shown.title.as_str(), shown.place.as_str()),
            ("Secret merger", "Room 9")
        );
        let hidden = row_data(
            &event,
            at,
            &tz,
            Look {
                h24: true,
                hide_titles: true,
            },
        );
        assert_eq!(hidden.title.as_str(), i18n::tr("calendar.busy"));
        assert_ne!(hidden.title.as_str(), "Secret merger");
        assert!(hidden.place.is_empty());
    }

    #[test]
    fn pages_repeat_the_day_header_and_never_end_on_one() {
        // Budget 164: a header (22) and four events (128) fit, a fifth event (32) does not.
        let pages = paginate(&[6, 1]);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].len(), 5);
        assert_eq!(pages[1][0], (0, None));
        assert_eq!(pages[1].len(), 1 + 2 + 1 + 1);
        for page in &pages {
            assert_ne!(page.last().map(|l| l.1), Some(None));
        }
    }

    #[test]
    fn a_day_header_moves_with_its_first_event() {
        // 4 events + header = 150; the next day's header (22) + event (32) would overflow: both start page two.
        let pages = paginate(&[4, 1]);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[1], [(1, None), (1, Some(0))]);
    }

    #[test]
    fn month_grid_starts_on_the_right_weekday_and_marks_today() {
        // 2026-12-01 is a Tuesday: two blanks (Sun, Mon) lead the grid.
        let today = Date::new(2026, 12, 14).unwrap();
        let cells = month_cells(today, &[Date::new(2026, 12, 20).unwrap()]);
        assert_eq!(cells.len(), 42);
        assert_eq!(cells[1].day, 0);
        assert_eq!(cells[2].day, 1);
        assert_eq!(cells[2 + 30].day, 31);
        assert_eq!(cells[2 + 31].day, 0);
        assert!(cells[2 + 13].today && !cells[2 + 12].today && cells[2 + 12].past);
        assert!(cells[2 + 19].dot && !cells[2 + 18].dot);
    }

    #[test]
    fn a_multi_day_event_touches_every_day_and_not_its_exclusive_end() {
        let tz = TimeZone::UTC;
        let occ = Occurrence {
            uid: "u".into(),
            title: "Trip".into(),
            location: String::new(),
            start: "2026-12-14T00:00:00Z".parse().unwrap(),
            end: "2026-12-17T00:00:00Z".parse().unwrap(),
            all_day: true,
        };
        let days = local_days(&occ, &tz);
        assert_eq!(
            days,
            [
                Date::new(2026, 12, 14).unwrap(),
                Date::new(2026, 12, 15).unwrap(),
                Date::new(2026, 12, 16).unwrap()
            ]
        );
    }

    #[test]
    fn no_events_is_one_empty_page() {
        assert_eq!(paginate(&[]), [Vec::<Line>::new()]);
    }

    #[test]
    fn clock_follows_the_hour_format() {
        let tz = TimeZone::UTC;
        let at: Timestamp = "2026-12-13T00:05:00Z".parse().unwrap();
        assert_eq!(clock(at, &tz, true), "00:05");
        assert_eq!(clock(at, &tz, false), "12:05 AM");
        let at: Timestamp = "2026-12-13T15:30:00Z".parse().unwrap();
        assert_eq!(clock(at, &tz, false), "3:30 PM");
    }
}
