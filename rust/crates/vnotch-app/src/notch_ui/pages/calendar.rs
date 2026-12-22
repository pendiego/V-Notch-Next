//! The Calendar page on Slint: today's and the coming days' events from the iCal feeds, grouped by day. The rows are
//! cut into pages by height and the wheel turns the page (as on the Battery page); `ui/notch/pages/calendar.slint`
//! draws what this file pushes. The feed runs only while the page is the active one ([`NotchPage::shown`]).
//!
//! For the offscreen snapshot tool, `VNOTCH_CALENDAR_SAMPLE=calendar|calendarmany|calendarempty|calendarnosources`
//! shows labeled sample events or an empty state (the app never sets it).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use vnotch_core::calendar::{EntryKind, Occurrence};
use vnotch_core::platform::shell_state::NotchView;

use super::{FitHeight, NotchPage, PageCx};
use crate::calendar_feed::{
    CalendarFeed, Event, FeedState, Snapshot, config_key, JOIN_LEAD_SECS,
};
use crate::draw::{month_abbreviation, weekday_abbreviation};
use crate::notch_ui::bridge::{FrameRequest, Wake};
use crate::slint_ui::generated::{CalendarBridge, CalendarCellData, CalendarRowData};
use crate::{i18n, icon_data};

thread_local! {
    static CALENDAR_FRAMES: RefCell<Option<FrameRequest>> = const { RefCell::new(None) };
}

/// How often the highlight of the running event and the dimming of past ones are refreshed.
const POLL: Duration = Duration::from_secs(30);
const TOP: f32 = 44.0;
const BOTTOM: f32 = 208.0;
const GRID_BOTTOM: f32 = 194.0;
const FOOTER: f32 = 28.0;
const HEADER_H: f32 = 22.0;
const EVENT_H: f32 = 32.0;
const EVENT_MAX: f32 = 48.0;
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

/// The height of one event row: few events get taller rows that fill the space beside the month grid.
fn event_height(headers: usize, events: usize) -> f32 {
    if events == 0 {
        return EVENT_H;
    }
    ((GRID_BOTTOM - TOP - headers as f32 * HEADER_H) / events as f32).clamp(EVENT_H, EVENT_MAX)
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

fn countdown(start: Timestamp, now: Timestamp) -> String {
    let secs = start.as_second() - now.as_second();
    if secs > 0 && secs <= 3600 {
        format!("{}m", ((secs + 59) / 60).max(1))
    } else {
        String::new()
    }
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
    let is_task = matches!(occ.kind, EntryKind::Task | EntryKind::CompletedTask);
    let done = occ.kind == EntryKind::CompletedTask;
    let row_clock = if occ.all_day {
        String::new()
    } else {
        clock(occ.start, tz, look.h24)
    };
    let state = if done || is_past(occ, now) {
        2
    } else if !occ.all_day && occ.start <= now {
        1
    } else {
        0
    };
    let badge = if state == 1 {
        i18n::tr("calendar.now")
    } else if state == 0 && !occ.all_day {
        countdown(occ.start, now)
    } else {
        String::new()
    };
    CalendarRowData {
        kind: 1,
        y: 0.0,
        height: EVENT_H,
        title: title.into(),
        sub: SharedString::new(),
        time: time.into(),
        place: place.into(),
        all_day: occ.all_day,
        source: i32::try_from(event.source % SOURCE_COLOURS).unwrap_or(0),
        state,
        clock: row_clock.into(),
        badge: badge.into(),
        is_task,
        done,
        join: occ.join_url.is_some()
            && now.as_second() >= occ.start.as_second() - JOIN_LEAD_SECS
            && now < occ.end,
    }
}

/// What the right pane lists: the upcoming days, or one clicked day in the month grid.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Focus {
    #[default]
    Upcoming,
    Day(Date),
}

/// Interactive navigation state for the Calendar page.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct NavState {
    month: Option<(i32, i8)>,
    focus: Focus,
    page: Option<usize>,
}

/// Steps `(year, month)` by `delta` months, wrapping across year boundaries.
fn step_month_ym(year: i32, month: i8, delta: i32) -> (i32, i8) {
    let total = year * 12 + i32::from(month - 1) + delta;
    let y = total.div_euclid(12);
    let m = i8::try_from(total.rem_euclid(12) + 1).unwrap_or(1);
    (y, m)
}

/// The month of `month_first` as 42 cells (six Sunday-first weeks), a dot on each day that has an event.
fn month_cells(
    month_first: Date,
    today: Date,
    selected: Option<Date>,
    busy: &[Date],
) -> Vec<CalendarCellData> {
    let first = month_first.first_of_month();
    let lead = usize::try_from(first.weekday().to_sunday_zero_offset()).unwrap_or(0);
    let days = usize::try_from(first.days_in_month()).unwrap_or(30);
    (0..42usize)
        .map(|i| {
            let day = i.checked_sub(lead).filter(|d| *d < days).map_or(0, |d| d + 1);
            let date = u8::try_from(day).ok().filter(|d| *d > 0).and_then(|d| {
                Date::new(first.year(), first.month(), i8::try_from(d).ok()?).ok()
            });
            CalendarCellData {
                day: i32::try_from(day).unwrap_or(0),
                today: date == Some(today),
                past: date.is_some_and(|d| d < today),
                selected: selected.is_some() && date == selected,
                dot: date.is_some_and(|d| busy.contains(&d)),
            }
        })
        .collect()
}

/// What the page shows: its rows, which page of how many, and why the rows may be empty.
#[derive(Clone, PartialEq)]
struct View {
    rows: Vec<CalendarRowData>,
    join_urls: Vec<String>,
    cells: Vec<CalendarCellData>,
    month_title: String,
    can_go_today: bool,
    weekdays: Vec<String>,
    mark: String,
    message: &'static str,
    loading: bool,
    /// The end of the last shown row, or [`TOP`] when there are none.
    bottom: f32,
}

#[allow(
    clippy::too_many_lines,
    reason = "one pass: group by day, paginate, lay out the shown page"
)]
/// Cuts the snapshot into pages and returns page `nav.page` (or the first page that still has something to come).
fn build(
    snap: &Snapshot,
    nav: NavState,
    now: Timestamp,
    days: i32,
    look: Look,
) -> (View, usize, usize) {
    let tz = TimeZone::system();
    let today = now.to_zoned(tz.clone()).date();
    let (_, window_end) = crate::calendar_feed::window(now, days, &tz);
    let tomorrow = today.checked_add(Span::new().days(1)).unwrap_or(today);
    let viewed_first = nav
        .month
        .and_then(|(y, m)| i16::try_from(y).ok().and_then(|y| Date::new(y, m, 1).ok()))
        .unwrap_or_else(|| today.first_of_month());
    let selected = match nav.focus {
        Focus::Day(d) => Some(d),
        Focus::Upcoming => None,
    };
    let can_go_today =
        viewed_first != today.first_of_month() || nav.focus != Focus::Upcoming;

    let days: Vec<(Date, Vec<&Event>)> = match nav.focus {
        Focus::Upcoming => {
            let midnight = now
                .to_zoned(tz.clone())
                .start_of_day()
                .map_or(now, |z| z.timestamp());
            let mut days: Vec<(Date, Vec<&Event>)> = Vec::new();
            for event in snap
                .events
                .iter()
                .filter(|e| e.occ.end > midnight && e.occ.start < window_end)
            {
                let date = day_of(event, today, &tz);
                match days.last_mut() {
                    Some((day, list)) if *day == date => list.push(event),
                    _ => days.push((date, vec![event])),
                }
            }
            days
        }
        Focus::Day(day) => {
            let list: Vec<&Event> = snap
                .events
                .iter()
                .filter(|e| local_days(&e.occ, &tz).contains(&day))
                .collect();
            if list.is_empty() {
                Vec::new()
            } else {
                vec![(day, list)]
            }
        }
    };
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
        month_abbreviation(&culture, i32::from(viewed_first.month())),
        viewed_first.year()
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
    let current = nav.page.unwrap_or(live).min(pages.len() - 1);

    let headers = pages[current].iter().filter(|l| l.1.is_none()).count();
    let events = pages[current].len() - headers;
    let event_h = event_height(headers, events);
    let mut y = TOP;
    let mut rows = Vec::new();
    let mut join_urls = Vec::new();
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
                    height: HEADER_H,
                    title: title.into(),
                    sub: sub.into(),
                    time: SharedString::new(),
                    place: SharedString::new(),
                    all_day: false,
                    source: 0,
                    state: 0,
                    clock: SharedString::new(),
                    badge: SharedString::new(),
                    is_task: false,
                    done: false,
                    join: false,
                }
            }
            Some(k) => {
                let Some(event) = list.get(k) else { continue };
                y += event_h;
                let mut row = row_data(event, now, &tz, look);
                row.y = y - event_h;
                row.height = event_h;
                join_urls.push(
                    event
                        .occ
                        .join_url
                        .clone()
                        .filter(|_| row.join)
                        .unwrap_or_default(),
                );
                row
            }
        };
        if row.kind == 1 && row.all_day {
            row.time = i18n::tr("calendar.allDay").into();
        }
        if row.kind == 0 {
            join_urls.push(String::new());
        }
        rows.push(row);
    }
    let message = match snap.state {
        FeedState::NoSources => "calendar.noSources",
        FeedState::Error => "calendar.error",
        FeedState::Offline => "calendar.offline",
        FeedState::Ok if days.is_empty() => "calendar.empty",
        _ => "",
    };
    let view = View {
        rows,
        join_urls,
        cells: month_cells(viewed_first, today, selected, &busy),
        month_title,
        can_go_today,
        weekdays,
        mark: if pages.len() > 1 {
            format!("{}/{}", current + 1, pages.len())
        } else {
            String::new()
        },
        message,
        loading: snap.state == FeedState::Loading,
        bottom: y,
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
                kind: EntryKind::Event,
                join_url: None,
            },
            source,
        })
    };
    let task = |day: i64, at_min: i64, title: &str, source: usize| {
        let ts = at(day, at_min)?;
        Some(Event {
            occ: Occurrence {
                uid: title.to_owned(),
                title: format!("Sample: {title}"),
                location: String::new(),
                start: ts,
                end: ts,
                all_day: false,
                kind: EntryKind::Task,
                join_url: None,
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
                kind: EntryKind::Event,
                join_url: None,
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
                task(0, minutes + 35, "Send review notes", 0),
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

/// The Calendar page's model: the feed, the navigation state and what the page last got.
pub(crate) struct Calendar {
    feed: CalendarFeed,
    key: String,
    nav: Rc<Cell<NavState>>,
    /// The page shown and the page count, for the wheel callback.
    current: Rc<Cell<usize>>,
    count: Rc<Cell<usize>>,
    shown: Option<View>,
    sample: Option<Snapshot>,
    /// Join links of the shown rows, by row index.
    join_urls: Rc<RefCell<Vec<String>>>,
    fit: FitHeight,
}

impl Default for Calendar {
    fn default() -> Self {
        let sample = std::env::var("VNOTCH_CALENDAR_SAMPLE")
            .ok()
            .and_then(|kind| sample(&kind));
        Self {
            feed: crate::calendar_feed::shared(),
            key: String::new(),
            nav: Rc::new(Cell::new(NavState::default())),
            current: Rc::new(Cell::new(0)),
            count: Rc::new(Cell::new(1)),
            shown: None,
            sample,
            join_urls: Rc::new(RefCell::new(Vec::new())),
            fit: FitHeight::new(f64::from(GRID_BOTTOM + FOOTER)),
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

    fn size(&self, island: bool) -> (f64, f64) {
        let (width, _) = crate::widgets::notch_chrome::page_size(NotchView::Calendar, island);
        (width, self.fit.get())
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        CALENDAR_FRAMES.with(|slot| *slot.borrow_mut() = Some(cx.frames.clone()));
        self.feed.set_on_publish(|| {
            crate::slint_ui::runtime::post(|| {
                CALENDAR_FRAMES.with(|slot| {
                    if let Some(frames) = slot.borrow().as_ref() {
                        frames.request();
                    }
                });
            });
        });

        let bridge = cx.ui.global::<CalendarBridge<'_>>();
        let (nav, current, count, frames) = (
            Rc::clone(&self.nav),
            Rc::clone(&self.current),
            Rc::clone(&self.count),
            cx.frames.clone(),
        );
        bridge.on_wheel(move |delta| {
            let at = current.get();
            let next = if delta > 0.0 {
                at.saturating_sub(1)
            } else if delta < 0.0 {
                (at + 1).min(count.get().saturating_sub(1))
            } else {
                at
            };
            if next != at {
                let mut state = nav.get();
                state.page = Some(next);
                nav.set(state);
                frames.request();
            }
        });

        let (nav, frames, feed) = (
            Rc::clone(&self.nav),
            cx.frames.clone(),
            self.feed.clone(),
        );
        bridge.on_step_month(move |delta| {
            let mut state = nav.get();
            let (y, m) = state.month.unwrap_or_else(|| {
                let today = Timestamp::now().to_zoned(TimeZone::system()).date();
                (i32::from(today.year()), today.month())
            });
            let next = step_month_ym(y, m, delta);
            state.month = Some(next);
            nav.set(state);
            feed.set_month(Some(next));
            frames.request();
        });

        let (nav, frames) = (Rc::clone(&self.nav), cx.frames.clone());
        bridge.on_select_day(move |day| {
            let Ok(day) = i8::try_from(day) else {
                return;
            };
            let mut state = nav.get();
            let (y, m) = state.month.unwrap_or_else(|| {
                let today = Timestamp::now().to_zoned(TimeZone::system()).date();
                (i32::from(today.year()), today.month())
            });
            let Ok(y16) = i16::try_from(y) else {
                return;
            };
            let Ok(date) = Date::new(y16, m, day) else {
                return;
            };
            state.focus = if state.focus == Focus::Day(date) {
                Focus::Upcoming
            } else {
                Focus::Day(date)
            };
            state.page = None;
            nav.set(state);
            frames.request();
        });

        let (nav, frames, feed) = (
            Rc::clone(&self.nav),
            cx.frames.clone(),
            self.feed.clone(),
        );
        bridge.on_go_today(move || {
            nav.set(NavState::default());
            feed.set_month(None);
            frames.request();
        });
        let urls = Rc::clone(&self.join_urls);
        bridge.on_join_clicked(move |index| {
            let url = usize::try_from(index)
                .ok()
                .and_then(|i| urls.borrow().get(i).cloned())
                .unwrap_or_default();
            if !url.is_empty() {
                crate::settings_ui::open_url(&url);
            }
        });
        bridge.set_join_label(i18n::tr("calendar.join").into());
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        self.fit.release();
        crate::calendar_feed::set_page_shown(shown && self.sample.is_none());
        if shown {
            self.nav.set(NavState::default());
        }
        self.feed.set_month(None);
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
            self.nav.get(),
            Timestamp::now(),
            cfg.calendar_days,
            Look {
                h24: cfg.pill_clock_24h,
                hide_titles: cfg.calendar_hide_titles,
            },
        );
        self.current.set(current);
        self.count.set(count);
        self.fit
            .want(f64::from(GRID_BOTTOM.max(view.bottom) + FOOTER));
        if self.shown.as_ref() != Some(&view) {
            *self.join_urls.borrow_mut() = view.join_urls.clone();
            let bridge = cx.ui.global::<CalendarBridge<'_>>();
            bridge.set_rows(ModelRc::new(VecModel::from(view.rows.clone())));
            bridge.set_cells(ModelRc::new(VecModel::from(view.cells.clone())));
            bridge.set_month_title(view.month_title.as_str().into());
            bridge.set_can_go_today(view.can_go_today);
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
                super::svg::commands(if view.message == "calendar.error" {
                    icon_data::BAT_WARNING
                } else {
                    icon_data::NAV_CALENDAR
                })
                .into(),
            );
            bridge.set_now_text(i18n::tr("calendar.now").into());
            bridge.set_today_label(i18n::tr("calendar.today").into());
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
                kind: EntryKind::Event,
                join_url: None,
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
        let cells = month_cells(
            today.first_of_month(),
            today,
            None,
            &[Date::new(2026, 12, 20).unwrap()],
        );
        assert_eq!(cells.len(), 42);
        assert_eq!(cells[1].day, 0);
        assert_eq!(cells[2].day, 1);
        assert_eq!(cells[2 + 30].day, 31);
        assert_eq!(cells[2 + 31].day, 0);
        assert!(cells[2 + 13].today && !cells[2 + 12].today && cells[2 + 12].past);
        assert!(cells[2 + 19].dot && !cells[2 + 18].dot);
        assert!(!cells[2 + 13].selected);
    }

    #[test]
    fn month_stepping_wraps_across_year_boundaries() {
        assert_eq!(step_month_ym(2026, 12, 1), (2027, 1));
        assert_eq!(step_month_ym(2027, 1, -1), (2026, 12));
        assert_eq!(step_month_ym(2026, 6, 1), (2026, 7));
        assert_eq!(step_month_ym(2026, 6, -1), (2026, 5));
    }

    #[test]
    fn month_cells_support_non_today_months_and_selection() {
        let today = Date::new(2026, 12, 14).unwrap();
        let jan_first = Date::new(2027, 1, 1).unwrap();
        let selected = Date::new(2027, 1, 5).unwrap();
        // 2027-01-01 is a Friday: 5 blanks (Sun..Thu) lead the grid.
        let cells = month_cells(jan_first, today, Some(selected), &[selected]);
        assert_eq!(cells[4].day, 0);
        assert_eq!(cells[5].day, 1);
        assert_eq!(cells[5 + 4].day, 5);
        assert!(cells[5 + 4].selected);
        assert!(cells[5 + 4].dot);
        assert!(!cells[5 + 4].today);
        assert!(!cells[5 + 4].past);
    }

    #[test]
    fn build_with_day_focus_filters_to_day_and_handles_empty_day() {
        let now: Timestamp = "2026-12-14T10:00:00Z".parse().unwrap();
        let trip = Event {
            occ: Occurrence {
                uid: "trip".into(),
                title: "Trip".into(),
                location: String::new(),
                start: "2026-12-14T00:00:00Z".parse().unwrap(),
                end: "2026-12-17T00:00:00Z".parse().unwrap(),
                all_day: true,
                kind: EntryKind::Event,
                join_url: None,
            },
            source: 0,
        };
        let other = Event {
            occ: Occurrence {
                uid: "other".into(),
                title: "Other".into(),
                location: String::new(),
                start: "2026-12-18T09:00:00Z".parse().unwrap(),
                end: "2026-12-18T10:00:00Z".parse().unwrap(),
                all_day: false,
                kind: EntryKind::Event,
                join_url: None,
            },
            source: 0,
        };
        let snap = Snapshot {
            events: vec![trip, other],
            state: FeedState::Ok,
        };
        let look = Look {
            h24: true,
            hide_titles: false,
        };

        // Day 15 is in the middle of the multi-day trip.
        let day15 = Date::new(2026, 12, 15).unwrap();
        let (view, _, _) = build(
            &snap,
            NavState {
                month: None,
                focus: Focus::Day(day15),
                page: None,
            },
            now,
            7,
            look,
        );
        assert!(view.can_go_today);
        assert!(view.message.is_empty());
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.rows[0].kind, 0);
        assert_eq!(view.rows[1].title.as_str(), "Trip");

        // Day 20 has no events.
        let day20 = Date::new(2026, 12, 20).unwrap();
        let (empty_view, _, _) = build(
            &snap,
            NavState {
                month: None,
                focus: Focus::Day(day20),
                page: None,
            },
            now,
            7,
            look,
        );
        assert!(empty_view.can_go_today);
        assert!(empty_view.rows.is_empty());
        assert_eq!(empty_view.message, "calendar.empty");
    }

    #[test]
    fn upcoming_list_stops_at_the_day_window() {
        let tz = TimeZone::system();
        let now = Timestamp::now();
        let (_, window_end) = crate::calendar_feed::window(now, 1, &tz);
        let event = |title: &str, start: Timestamp, end: Timestamp| Event {
            occ: Occurrence {
                uid: title.into(),
                title: title.into(),
                location: String::new(),
                start,
                end,
                all_day: false,
                kind: EntryKind::Event,
                join_url: None,
            },
            source: 0,
        };
        let snap = Snapshot {
            events: vec![
                event(
                    "Inside",
                    now,
                    Timestamp::from_second(now.as_second() + 3600).unwrap(),
                ),
                event(
                    "Browsed month",
                    Timestamp::from_second(window_end.as_second() + 3600).unwrap(),
                    Timestamp::from_second(window_end.as_second() + 7200).unwrap(),
                ),
            ],
            state: FeedState::Ok,
        };
        let (view, _, _) = build(
            &snap,
            NavState::default(),
            now,
            1,
            Look {
                h24: true,
                hide_titles: false,
            },
        );
        let titles: Vec<&str> = view.rows.iter().map(|row| row.title.as_str()).collect();
        assert!(titles.contains(&"Inside"));
        assert!(!titles.contains(&"Browsed month"));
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
            kind: EntryKind::Event,
                join_url: None,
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
    fn event_height_fills_the_grid_and_caps() {
        assert_eq!(event_height(1, 1), EVENT_MAX);
        assert!((event_height(1, 3) - 128.0 / 3.0).abs() < 0.01);
        assert_eq!(event_height(1, 4), EVENT_H);
        assert_eq!(event_height(3, 3), EVENT_H);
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

    #[test]
    fn row_data_populates_clock_countdown_and_task_flags() {
        let tz = TimeZone::UTC;
        let look = Look {
            h24: true,
            hide_titles: false,
        };
        let now: Timestamp = "2026-12-14T09:00:00Z".parse().unwrap();

        let soon = Event {
            occ: Occurrence {
                uid: "soon".into(),
                title: "Standup".into(),
                location: String::new(),
                start: "2026-12-14T09:15:00Z".parse().unwrap(),
                end: "2026-12-14T09:45:00Z".parse().unwrap(),
                all_day: false,
                kind: EntryKind::Event,
                join_url: None,
            },
            source: 0,
        };
        let row = row_data(&soon, now, &tz, look);
        assert_eq!(row.clock.as_str(), "09:15");
        assert_eq!(row.badge.as_str(), "15m");
        assert_eq!(row.state, 0);
        assert!(!row.is_task);
        assert!(!row.done);

        let later = Event {
            occ: Occurrence {
                uid: "later".into(),
                title: "Later".into(),
                location: String::new(),
                start: "2026-12-14T11:30:00Z".parse().unwrap(),
                end: "2026-12-14T12:30:00Z".parse().unwrap(),
                all_day: false,
                kind: EntryKind::Event,
                join_url: None,
            },
            source: 0,
        };
        let later_row = row_data(&later, now, &tz, look);
        assert_eq!(later_row.clock.as_str(), "11:30");
        assert!(later_row.badge.is_empty());

        let open_task = Event {
            occ: Occurrence {
                uid: "t1".into(),
                title: "Open task".into(),
                location: String::new(),
                start: "2026-12-14T09:30:00Z".parse().unwrap(),
                end: "2026-12-14T09:30:00Z".parse().unwrap(),
                all_day: false,
                kind: EntryKind::Task,
                join_url: None,
            },
            source: 1,
        };
        let task_row = row_data(&open_task, now, &tz, look);
        assert!(task_row.is_task);
        assert!(!task_row.done);
        assert_eq!(task_row.state, 0);
        assert_eq!(task_row.clock.as_str(), "09:30");
        assert_eq!(task_row.badge.as_str(), "30m");

        let done_task = Event {
            occ: Occurrence {
                uid: "t2".into(),
                title: "Done task".into(),
                location: String::new(),
                start: "2026-12-14T09:30:00Z".parse().unwrap(),
                end: "2026-12-14T09:30:00Z".parse().unwrap(),
                all_day: false,
                kind: EntryKind::CompletedTask,
                join_url: None,
            },
            source: 1,
        };
        let done_row = row_data(&done_task, now, &tz, look);
        assert!(done_row.is_task);
        assert!(done_row.done);
        assert_eq!(done_row.state, 2);
        assert!(done_row.badge.is_empty());
    }
}
