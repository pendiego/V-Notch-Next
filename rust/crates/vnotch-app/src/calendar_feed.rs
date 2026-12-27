//! Calendar events read from iCal feeds (`https`/`webcal` links and local `.ics` files).
//!
//! A worker thread reads the sources named in the settings while the Calendar page is shown (or a browser call needs
//! the meeting glance, or the folded pill announces the next event), parses them with [`vnotch_core::calendar::occurrences`] and publishes the merged events and
//! their join windows. A feed link is a secret address, so it is never logged or written down: logs name the host or
//! the source's index, and the cache files are keyed by a hash.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use vnotch_core::calendar::{EntryKind, Occurrence, occurrences};
use vnotch_core::settings::model::NotchSettings;

use crate::log;

static JOIN_WINDOWS: OnceLock<Mutex<Vec<(i64, i64)>>> = OnceLock::new();

/// Replaces the join windows from the latest calendar snapshot.
pub fn set_join_windows(windows: Vec<(i64, i64)>) {
    *JOIN_WINDOWS.get_or_init(|| Mutex::new(Vec::new())).lock().unwrap_or_else(|e| e.into_inner()) =
        windows;
}

/// Whether a calendar event with a join link runs at `unix_sec` inside its join window.
#[must_use]
pub fn join_now(unix_sec: i64) -> bool {
    JOIN_WINDOWS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|&(start, end)| unix_sec >= start && unix_sec < end)
}

/// Longest a feed download or `.ics` file may be.
const MAX_BODY: u64 = 20 * 1024 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
/// How soon a refresh that left nothing to show is tried again.
const RETRY: Duration = Duration::from_secs(60);
/// How long before an event its meeting Join button becomes active.
pub const JOIN_LEAD_SECS: i64 = 600;

/// One event of one source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The occurrence.
    pub occ: Occurrence,
    /// Index of the source (in the settings order) it came from.
    pub source: usize,
}

/// The event the folded pill announces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upcoming {
    /// `UID` of the event.
    pub uid: String,
    /// Title, or "Busy" with titles hidden.
    pub title: String,
    /// Start, in Unix seconds.
    pub starts: i64,
    /// Link of the call, if the event names one.
    pub join_url: Option<String>,
}

/// What the feed can say about its events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedState {
    /// The first read has not finished.
    Loading,
    /// The settings name no source.
    NoSources,
    /// The events are current (or the last good ones).
    Ok,
    /// Every read failed and nothing is cached.
    Error,
    /// Local-only mode is on and nothing is cached.
    Offline,
}

/// The newest result of the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Events of the window, sorted by start then title.
    pub events: Vec<Event>,
    /// See [`FeedState`].
    pub state: FeedState,
}

/// Calendar events refreshed on a worker thread while the Calendar page is shown.
#[derive(Clone)]
pub struct CalendarFeed {
    snapshot: Arc<Mutex<Snapshot>>,
    wanted: Arc<Mutex<bool>>,
    viewed_month: Arc<Mutex<Option<(i32, i8)>>>,
    on_publish: Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>>,
    worker: Thread,
}

impl CalendarFeed {
    /// Starts the worker; it reads the sources only while `wanted`.
    #[must_use]
    pub fn start(wanted: bool) -> Self {
        let snapshot = Arc::new(Mutex::new(Snapshot {
            events: Vec::new(),
            state: FeedState::Loading,
        }));
        let wanted = Arc::new(Mutex::new(wanted));
        let viewed_month = Arc::new(Mutex::new(None));
        let on_publish: Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>> =
            Arc::new(Mutex::new(None));
        let (shared, want, month, on_pub) = (
            Arc::clone(&snapshot),
            Arc::clone(&wanted),
            Arc::clone(&viewed_month),
            Arc::clone(&on_publish),
        );
        let worker = thread::spawn(move || run(&shared, &want, &month, &on_pub))
            .thread()
            .clone();
        Self {
            snapshot,
            wanted,
            viewed_month,
            on_publish,
            worker,
        }
    }

    /// Starts or pauses the refresh loop when the page is shown or hidden.
    pub fn set_wanted(&self, wanted: bool) {
        let changed = self
            .wanted
            .lock()
            .is_ok_and(|mut current| std::mem::replace(&mut *current, wanted) != wanted);
        if changed {
            self.worker.unpark();
        }
    }

    /// Sets the extra month to expand from cache (`None` for only the upcoming window).
    pub fn set_month(&self, month: Option<(i32, i8)>) {
        let changed = self
            .viewed_month
            .lock()
            .is_ok_and(|mut current| std::mem::replace(&mut *current, month) != month);
        if changed {
            self.worker.unpark();
        }
    }

    /// Registers a callback invoked on the worker thread whenever a new snapshot is published.
    pub fn set_on_publish(&self, cb: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut slot) = self.on_publish.lock() {
            *slot = Some(Box::new(cb));
        }
    }

    /// Makes the worker look at the settings again (a source or the day count changed).
    pub fn nudge(&self) {
        self.worker.unpark();
    }

    /// The newest result.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot
            .lock()
            .map_or_else(|e| e.into_inner().clone(), |s| s.clone())
    }
}

static SHARED: OnceLock<CalendarFeed> = OnceLock::new();
static PAGE_SHOWN: AtomicBool = AtomicBool::new(false);
static CALL_ACTIVE: AtomicBool = AtomicBool::new(false);
static PILL_WANTED: AtomicBool = AtomicBool::new(false);
/// Events whose Join button was pressed, by `UID` and start: the pill stops announcing them.
static DISMISSED: Mutex<Vec<(String, i64)>> = Mutex::new(Vec::new());

fn wanted_now() -> bool {
    PAGE_SHOWN.load(Ordering::Relaxed)
        || CALL_ACTIVE.load(Ordering::Relaxed)
        || PILL_WANTED.load(Ordering::Relaxed)
}

/// The process-wide feed. Paused until the Calendar page is shown, a browser call or the folded pill needs it.
#[must_use]
pub fn shared() -> CalendarFeed {
    SHARED
        .get_or_init(|| {
            let feed = CalendarFeed::start(false);
            feed.set_wanted(wanted_now());
            feed
        })
        .clone()
}

pub fn set_page_shown(shown: bool) {
    if PAGE_SHOWN.swap(shown, Ordering::Relaxed) != shown {
        update_shared();
    }
}

/// A browser is using the microphone, so meeting detection needs the feed's join windows kept fresh.
pub fn set_call_active(active: bool) {
    if CALL_ACTIVE.swap(active, Ordering::Relaxed) != active {
        update_shared();
    }
}

/// The folded pill announces the next event, so the feed stays fresh with the notch closed.
pub fn set_pill_wanted(on: bool) {
    if PILL_WANTED.swap(on, Ordering::Relaxed) != on {
        update_shared();
    }
    if on {
        // Creates the worker, and makes it read a source that was just applied.
        shared().nudge();
    }
}

fn update_shared() {
    if let Some(feed) = SHARED.get() {
        feed.set_wanted(wanted_now());
    }
}

/// The event the pill announces at `now`: from 5 minutes before it starts until 5 minutes after with a link to join,
/// one minute without, never past its end.
fn soonest<'a>(events: &'a [Event], now: i64, dismissed: &[(String, i64)]) -> Option<&'a Event> {
    events
        .iter()
        .filter(|event| {
            let occ = &event.occ;
            let start = occ.start.as_second();
            let linger = if occ.join_url.is_some() { 300 } else { 60 };
            occ.kind == EntryKind::Event
                && !occ.all_day
                && now >= start - 300
                && now < (start + linger).min(occ.end.as_second())
                && !dismissed.iter().any(|(uid, at)| *at == start && *uid == occ.uid)
        })
        .min_by_key(|event| event.occ.start)
}

/// The event to announce at `now`, if the feed runs and has one; `hide_titles` shows it as "Busy".
#[must_use]
pub fn upcoming(now: i64, hide_titles: bool) -> Option<Upcoming> {
    let feed = SHARED.get()?;
    let snapshot = feed.snapshot.lock().unwrap_or_else(|e| e.into_inner());
    let dismissed = DISMISSED.lock().unwrap_or_else(|e| e.into_inner());
    soonest(&snapshot.events, now, &dismissed).map(|event| Upcoming {
        uid: event.occ.uid.clone(),
        title: if hide_titles {
            crate::i18n::tr("calendar.busy")
        } else {
            event.occ.title.clone()
        },
        starts: event.occ.start.as_second(),
        join_url: event.occ.join_url.clone(),
    })
}

/// Stops announcing `event`.
pub fn dismiss_upcoming(event: &Upcoming) {
    DISMISSED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((event.uid.clone(), event.starts));
}

fn join_windows(events: &[Event]) -> Vec<(i64, i64)> {
    events
        .iter()
        .filter(|event| event.occ.join_url.is_some())
        .map(|event| {
            (
                event.occ.start.as_second() - JOIN_LEAD_SECS,
                event.occ.end.as_second(),
            )
        })
        .collect()
}

/// Where one source's events are read from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    Http(String),
    File(PathBuf),
}

/// The sources of the settings text: one per line or `;`. A line of several links (no path) splits on spaces too, so
/// a pasted row of links works while a path with spaces stays whole. Duplicates are dropped.
fn parse_sources(raw: &str) -> Vec<Source> {
    let mut out: Vec<Source> = Vec::new();
    for piece in raw.split(['\n', ';']) {
        let piece = piece.trim();
        let parts: Vec<&str> = if piece.contains("://") {
            piece.split_whitespace().collect()
        } else {
            vec![piece]
        };
        for part in parts {
            let part = part.trim().trim_matches('"');
            if part.is_empty() {
                continue;
            }
            let source = normalize(part);
            if !out.contains(&source) {
                out.push(source);
            }
        }
    }
    out
}

/// `webcal(s)://` is `https://`; `http(s)://` is a download; anything else is a path.
fn normalize(text: &str) -> Source {
    let lower = text.to_ascii_lowercase();
    for (scheme, to) in [("webcals://", "https://"), ("webcal://", "https://")] {
        if lower.starts_with(scheme) {
            return Source::Http(format!("{to}{}", &text[scheme.len()..]));
        }
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Source::Http(text.to_owned())
    } else {
        Source::File(PathBuf::from(text))
    }
}

/// The host of a link, the only part of it that is safe to log.
fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.rsplit('@').next().unwrap_or_default()
}

/// How a source is named in logs.
fn label(index: usize, source: &Source) -> String {
    match source {
        Source::Http(url) => format!("#{index} {}", host_of(url)),
        Source::File(_) => format!("#{index} file"),
    }
}

/// The window to list: local midnight today up to `days` calendar days later.
pub(crate) fn window(now: Timestamp, days: i32, tz: &TimeZone) -> (Timestamp, Timestamp) {
    let days = days.clamp(1, 14);
    let start = now.to_zoned(tz.clone()).start_of_day().ok();
    let end = start
        .as_ref()
        .and_then(|s| s.checked_add(Span::new().days(i64::from(days))).ok());
    match (start, end) {
        (Some(s), Some(e)) => (s.timestamp(), e.timestamp()),
        _ => (
            now,
            now + Duration::from_secs(u64::from(days.unsigned_abs()) * 86_400),
        ),
    }
}

/// `[first_of_month_midnight, first_of_next_month_midnight)` in `tz`.
fn month_window(year: i32, month: i8, tz: &TimeZone) -> Option<(Timestamp, Timestamp)> {
    let first = jiff::civil::Date::new(i16::try_from(year).ok()?, month, 1).ok()?;
    let next = first.checked_add(Span::new().months(1)).ok()?;
    let start = first.to_zoned(tz.clone()).ok()?.timestamp();
    let end = next.to_zoned(tz.clone()).ok()?.timestamp();
    Some((start, end))
}

/// The upcoming window plus an optional viewed month, merged when they overlap or touch.
fn windows(
    now: Timestamp,
    days: i32,
    month: Option<(i32, i8)>,
    tz: &TimeZone,
) -> Vec<(Timestamp, Timestamp)> {
    let base = window(now, days, tz);
    let Some((y, m)) = month else {
        return vec![base];
    };
    let Some(extra) = month_window(y, m, tz) else {
        return vec![base];
    };
    if base.0 <= extra.1 && extra.0 <= base.1 {
        vec![(base.0.min(extra.0), base.1.max(extra.1))]
    } else {
        vec![base, extra]
    }
}

/// The occurrences of every source, in one list sorted by start, title and source.
fn merge(per_source: Vec<Vec<Occurrence>>) -> Vec<Event> {
    let mut events: Vec<Event> = per_source
        .into_iter()
        .enumerate()
        .flat_map(|(source, list)| list.into_iter().map(move |occ| Event { occ, source }))
        .collect();
    events.sort_by(|a, b| {
        (a.occ.start, &a.occ.title, a.source).cmp(&(b.occ.start, &b.occ.title, b.source))
    });
    events
}

/// What identifies the settings the feed read; a change means a read is due now.
pub fn config_key(cfg: &NotchSettings) -> String {
    format!(
        "{}\u{1}{}\u{1}{}",
        cfg.calendar_sources.as_deref().unwrap_or_default(),
        cfg.calendar_days,
        cfg.enable_local_only_mode
    )
}

/// Cache key of a link. shortcut: `DefaultHasher` is not stable across Rust versions, so an upgrade only costs one
/// cold download; upgrade to a real digest if the cache ever has to outlive the binary.
fn cache_name(url: &str) -> String {
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn cache_dir() -> Option<PathBuf> {
    crate::settings::local_dir().map(|dir| dir.join("calendar"))
}

/// `ETag` and `Last-Modified` of the cached body.
#[derive(Default, Serialize, Deserialize)]
struct Validators {
    etag: Option<String>,
    modified: Option<String>,
}

/// Reads at most [`MAX_BODY`] bytes; a longer input is an error.
fn read_capped(reader: impl Read) -> Result<String, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_BODY + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BODY {
        return Err("feed is too large".to_owned());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The `.ics` texts of a local source: the file, or every `*.ics` file of a folder.
fn read_local(path: &Path) -> Result<Vec<String>, String> {
    if path.is_dir() {
        let mut files: Vec<PathBuf> = fs::read_dir(path)
            .map_err(|e| e.to_string())?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ics")))
            .collect();
        files.sort();
        // One bad file does not hide the others.
        return Ok(files
            .iter()
            .filter_map(|p| read_capped(fs::File::open(p).ok()?).ok())
            .collect());
    }
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    Ok(vec![read_capped(file)?])
}

/// The cached body of a link, if any.
fn read_cached(dir: &Path, name: &str) -> Option<String> {
    fs::read_to_string(dir.join(format!("{name}.ics"))).ok()
}

#[allow(clippy::too_many_lines, reason = "validators, request, cache write")]
/// Downloads `url` unless the server says the cached body is current; the body is cached on success.
fn read_http(client: &Client, url: &str) -> Result<String, String> {
    let dir = cache_dir();
    let name = cache_name(url);
    let cached = dir.as_deref().and_then(|d| read_cached(d, &name));
    let meta_path = dir.as_ref().map(|d| d.join(format!("{name}.json")));
    let validators: Validators = cached
        .as_ref()
        .and(meta_path.as_ref())
        .and_then(|p| fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();

    let mut request = client.get(url);
    if let Some(etag) = &validators.etag {
        request = request.header("If-None-Match", etag);
    }
    if let Some(modified) = &validators.modified {
        request = request.header("If-Modified-Since", modified);
    }
    // `without_url`: the error text must not carry the secret address.
    let response = request.send().map_err(|e| e.without_url().to_string())?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_MODIFIED
        && let Some(body) = cached
    {
        return Ok(body);
    }
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let validators = Validators {
        etag: header("etag"),
        modified: header("last-modified"),
    };
    let body = read_capped(response)?;
    if let (Some(dir), Some(meta)) = (&dir, &meta_path)
        && fs::create_dir_all(dir).is_ok()
    {
        // Cache is best effort: a failed write only costs the offline copy.
        let _ = fs::write(dir.join(format!("{name}.ics")), &body);
        if let Ok(json) = serde_json::to_vec(&validators) {
            let _ = fs::write(meta, json);
        }
    }
    Ok(body)
}

/// What one pass over the sources found.
struct Pass {
    events: Vec<Event>,
    /// Some source gave events or an empty calendar.
    loaded: bool,
    failed: usize,
}

/// Reads every source once. `fetch` false reads only what is cached (local files are always read).
#[allow(clippy::too_many_lines, reason = "one match per source kind")]
fn pass(
    client: Option<&Client>,
    sources: &[Source],
    windows: &[(Timestamp, Timestamp)],
    fetch: bool,
) -> Pass {
    let tz = TimeZone::system();
    let mut per_source = Vec::new();
    let (mut loaded, mut failed) = (false, 0);
    for (index, source) in sources.iter().enumerate() {
        let bodies = match source {
            Source::File(path) => read_local(path),
            Source::Http(url) if fetch => match client {
                Some(client) => read_http(client, url).or_else(|e| {
                    // The last good copy still shows; the error is only reported when there is none.
                    cache_dir()
                        .and_then(|d| read_cached(&d, &cache_name(url)))
                        .ok_or(e)
                }),
                None => Err("no HTTP client".to_owned()),
            }
            .map(|b| vec![b]),
            Source::Http(url) => cache_dir()
                .and_then(|d| read_cached(&d, &cache_name(url)))
                .map(|b| vec![b])
                .ok_or_else(String::new),
        };
        match bodies {
            Ok(bodies) => {
                loaded = true;
                let mut list: Vec<Occurrence> = bodies
                    .iter()
                    .flat_map(|b| {
                        windows
                            .iter()
                            .flat_map(|&(from, to)| occurrences(b, from, to, &tz))
                    })
                    .collect();
                if windows.len() > 1 {
                    list.sort_by(|a, b| (&a.uid, a.start, a.end).cmp(&(&b.uid, b.start, b.end)));
                    list.dedup_by(|a, b| a.uid == b.uid && a.start == b.start && a.end == b.end);
                }
                per_source.push(list);
            }
            Err(message) => {
                per_source.push(Vec::new());
                if fetch {
                    failed += 1;
                    log::error("CALENDAR", &format!("{}: {message}", label(index, source)));
                }
            }
        }
    }
    Pass {
        events: merge(per_source),
        loaded,
        failed,
    }
}

fn publish(
    shared: &Mutex<Snapshot>,
    on_publish: &Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    events: Vec<Event>,
    state: FeedState,
) {
    let windows = join_windows(&events);
    let next = Snapshot { events, state };
    let updated = if let Ok(mut current) = shared.lock()
        && *current != next
    {
        *current = next;
        true
    } else {
        false
    };
    if updated {
        set_join_windows(windows);
    }
    if updated
        && let Ok(slot) = on_publish.lock()
        && let Some(cb) = slot.as_ref()
    {
        cb();
    }
}

#[allow(clippy::too_many_lines, reason = "the worker loop")]
fn run(
    shared: &Mutex<Snapshot>,
    wanted: &Mutex<bool>,
    viewed_month: &Mutex<Option<(i32, i8)>>,
    on_publish: &Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
) {
    // Made on the first pass over real sources: with no calendar there is no TLS setup and no client thread.
    let client = std::cell::LazyCell::new(|| Client::builder().timeout(HTTP_TIMEOUT).build().ok());
    let mut last_key: Option<String> = None;
    let mut last_month: Option<(i32, i8)> = None;
    let mut next_at = Instant::now();
    loop {
        if !wanted.lock().is_ok_and(|w| *w) {
            thread::park();
            continue;
        }
        // The committed settings: a link typed in the open settings window must not be fetched or cached before Apply.
        let cfg = crate::settings_ui::live::baseline();
        let key = config_key(&cfg);
        let month = viewed_month.lock().ok().and_then(|m| *m);
        let changed = last_key.as_deref() != Some(key.as_str());
        let month_changed = month != last_month;
        let now = Instant::now();
        if !changed && !month_changed && now < next_at {
            thread::park_timeout(next_at - now);
            continue;
        }
        let sources = parse_sources(cfg.calendar_sources.as_deref().unwrap_or_default());
        if sources.is_empty() {
            publish(shared, on_publish, Vec::new(), FeedState::NoSources);
            last_key = Some(key);
            last_month = month;
            next_at = Instant::now() + Duration::from_secs(3600);
            continue;
        }
        let spans = windows(
            Timestamp::now(),
            // At least two days: the pill announces an event just after midnight; the page filters by its own days.
            cfg.calendar_days.max(2),
            month,
            &TimeZone::system(),
        );
        if cfg.enable_local_only_mode {
            let cached = pass(client.as_ref(), &sources, &spans, false);
            let state = if cached.loaded {
                FeedState::Ok
            } else {
                FeedState::Offline
            };
            publish(shared, on_publish, cached.events, state);
            last_key = Some(key);
            last_month = month;
            next_at = Instant::now() + Duration::from_secs(3600);
            continue;
        }
        if !changed && month_changed && now < next_at {
            let cached = pass(client.as_ref(), &sources, &spans, false);
            if cached.loaded {
                publish(shared, on_publish, cached.events, FeedState::Ok);
            }
            last_month = month;
            let after = Instant::now();
            if after < next_at {
                thread::park_timeout(next_at - after);
            }
            continue;
        }
        if changed {
            // Cached copies first, so the page opens at once and works offline.
            let cached = pass(client.as_ref(), &sources, &spans, false);
            if cached.loaded {
                publish(shared, on_publish, cached.events, FeedState::Ok);
            } else {
                publish(shared, on_publish, Vec::new(), FeedState::Loading);
            }
        }
        let every = Duration::from_secs(
            u64::try_from(cfg.calendar_refresh_minutes.clamp(5, 240)).unwrap_or(900) * 60,
        );
        if !changed
            && cfg.pause_refresh_on_battery_saver
            && crate::power::battery_now().is_battery_saver
        {
            last_month = month;
            next_at = Instant::now() + every;
            continue;
        }
        let fresh = pass(client.as_ref(), &sources, &spans, true);
        let state = if fresh.events.is_empty() && fresh.failed > 0 {
            FeedState::Error
        } else {
            FeedState::Ok
        };
        publish(shared, on_publish, fresh.events, state);
        last_key = Some(key);
        last_month = month;
        next_at = Instant::now()
            + if fresh.failed > 0 {
                every.min(RETRY)
            } else {
                every
            };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn occ(title: &str, start: i64) -> Occurrence {
        let at = Timestamp::from_second(start).unwrap();
        Occurrence {
            uid: title.to_owned(),
            title: title.to_owned(),
            location: String::new(),
            start: at,
            end: at,
            all_day: false,
            kind: vnotch_core::calendar::EntryKind::Event,
            join_url: None,
        }
    }

    #[test]
    fn sources_split_on_lines_semicolons_and_spaced_links() {
        let raw = "webcal://a.example/x.ics; https://b.example/y.ics https://c.example/z\n\n  \"C:\\My Cal\\a.ics\"\nwebcal://a.example/x.ics";
        assert_eq!(
            parse_sources(raw),
            [
                Source::Http("https://a.example/x.ics".into()),
                Source::Http("https://b.example/y.ics".into()),
                Source::Http("https://c.example/z".into()),
                Source::File(PathBuf::from("C:\\My Cal\\a.ics")),
            ]
        );
        assert_eq!(parse_sources(" \n ; "), Vec::new());
    }

    #[test]
    fn webcal_maps_to_https_keeping_the_rest() {
        assert_eq!(
            normalize("WEBCALS://h.example/p?x=1"),
            Source::Http("https://h.example/p?x=1".into())
        );
        assert_eq!(normalize("HTTP://h/p"), Source::Http("HTTP://h/p".into()));
        assert_eq!(
            normalize("d:\\a.ics"),
            Source::File(PathBuf::from("d:\\a.ics"))
        );
    }

    #[test]
    fn logs_only_see_the_host() {
        assert_eq!(
            host_of("https://user:pw@calendar.google.com/ical/SECRET/basic.ics"),
            "calendar.google.com"
        );
        assert_eq!(
            label(2, &Source::Http("https://h.example/s?k=1".into())),
            "#2 h.example"
        );
    }

    #[test]
    fn window_is_local_midnight_for_whole_days() {
        let tz = TimeZone::get("America/Sao_Paulo").unwrap();
        let now: Timestamp = "2026-12-13T15:30:00-03:00".parse().unwrap();
        let (from, to) = window(now, 7, &tz);
        assert_eq!(
            from,
            "2026-12-13T00:00:00-03:00".parse::<Timestamp>().unwrap()
        );
        assert_eq!(
            to,
            "2026-12-20T00:00:00-03:00".parse::<Timestamp>().unwrap()
        );
        // Out-of-range day counts are clamped.
        assert_eq!(
            window(now, 99, &tz).1,
            "2026-12-27T00:00:00-03:00".parse::<Timestamp>().unwrap()
        );
    }

    #[test]
    fn merge_sorts_by_start_title_then_source() {
        let events = merge(vec![
            vec![occ("b", 10), occ("a", 20)],
            vec![occ("a", 10), occ("b", 10)],
        ]);
        let order: Vec<_> = events
            .iter()
            .map(|e| (e.occ.title.as_str(), e.source))
            .collect();
        assert_eq!(order, [("a", 1), ("b", 0), ("b", 1), ("a", 0)]);
    }

    #[test]
    fn a_local_ics_goes_through_the_parser_into_sorted_events() {
        let day = Timestamp::now()
            .to_zoned(TimeZone::system())
            .strftime("%Y%m%d")
            .to_string();
        let ics = format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Timed\r\nDTSTART:{day}T100000\r\nDTEND:{day}T110000\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:b\r\nSUMMARY:Whole day\r\nDTSTART;VALUE=DATE:{day}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let path = std::env::temp_dir().join(format!("vnotch-cal-e2e-{}.ics", std::process::id()));
        fs::write(&path, ics).unwrap();
        let span = window(Timestamp::now(), 1, &TimeZone::system());
        let got = pass(None, &[Source::File(path.clone())], &[span], false);
        fs::remove_file(&path).unwrap();
        let titles: Vec<_> = got.events.iter().map(|e| e.occ.title.as_str()).collect();
        assert_eq!(titles, ["Whole day", "Timed"]);
        assert!(got.loaded && got.failed == 0);
    }

    #[test]
    fn local_file_and_folder_sources_are_read() {
        let dir = std::env::temp_dir().join(format!("vnotch-cal-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.ICS"), "A").unwrap();
        fs::write(dir.join("b.ics"), "B").unwrap();
        fs::write(dir.join("c.txt"), "C").unwrap();
        assert_eq!(read_local(&dir).unwrap(), ["A", "B"]);
        assert_eq!(read_local(&dir.join("b.ics")).unwrap(), ["B"]);
        assert!(read_local(&dir.join("missing.ics")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn join_windows_start_at_the_lead_time_of_linked_events() {
        let mut linked = occ("call", 10_000);
        linked.join_url = Some("https://meet.example/abc".into());
        let plain = occ("plain", 10_000);
        let events = vec![
            Event {
                occ: linked,
                source: 0,
            },
            Event {
                occ: plain,
                source: 0,
            },
        ];
        assert_eq!(join_windows(&events), [(10_000 - JOIN_LEAD_SECS, 10_000)]);
    }

    #[test]
    fn soonest_announces_timed_events_around_their_start() {
        const START: i64 = 10_000;
        let event = |title: &str, join: bool| {
            let mut occ = occ(title, START);
            occ.end = Timestamp::from_second(START + 3600).unwrap();
            occ.join_url = join.then(|| "https://meet.example/abc".to_owned());
            Event { occ, source: 0 }
        };
        let at = |events: &[Event], now| soonest(events, now, &[]).is_some();

        let linked = [event("call", true)];
        assert!(!at(&linked, START - 301));
        assert!(at(&linked, START - 300));
        assert!(at(&linked, START + 299));
        assert!(!at(&linked, START + 300));
        assert!(!at(&[event("plain", false)], START + 60));

        let mut all_day = event("all day", false);
        all_day.occ.all_day = true;
        let mut task = event("task", false);
        task.occ.kind = EntryKind::Task;
        assert!(!at(&[all_day, task], START));

        assert!(soonest(&linked, START, &[("call".to_owned(), START)]).is_none());
    }

    #[test]
    fn month_window_spans_local_month_across_year_boundary() {
        let tz = TimeZone::get("America/Sao_Paulo").unwrap();
        let (from, to) = month_window(2026, 12, &tz).unwrap();
        assert_eq!(
            from,
            "2026-12-01T00:00:00-03:00".parse::<Timestamp>().unwrap()
        );
        assert_eq!(
            to,
            "2027-01-01T00:00:00-03:00".parse::<Timestamp>().unwrap()
        );
    }

    #[test]
    fn windows_merge_overlapping_or_touching_and_keep_disjoint() {
        let tz = TimeZone::get("America/Sao_Paulo").unwrap();
        let now: Timestamp = "2026-12-13T15:30:00-03:00".parse().unwrap();

        // Overlapping: Dec 2026 includes Dec 13..20.
        assert_eq!(
            windows(now, 7, Some((2026, 12)), &tz),
            [(
                "2026-12-01T00:00:00-03:00".parse::<Timestamp>().unwrap(),
                "2027-01-01T00:00:00-03:00".parse::<Timestamp>().unwrap(),
            )]
        );

        // Touching: Dec 25 + 7 days ends 2027-01-01, which touches Jan 2027.
        let late: Timestamp = "2026-12-25T10:00:00-03:00".parse().unwrap();
        assert_eq!(
            windows(late, 7, Some((2027, 1)), &tz),
            [(
                "2026-12-25T00:00:00-03:00".parse::<Timestamp>().unwrap(),
                "2027-02-01T00:00:00-03:00".parse::<Timestamp>().unwrap(),
            )]
        );

        // Disjoint: Dec 13..20 and Feb 2027 stay separate.
        assert_eq!(
            windows(now, 7, Some((2027, 2)), &tz),
            [
                (
                    "2026-12-13T00:00:00-03:00".parse::<Timestamp>().unwrap(),
                    "2026-12-20T00:00:00-03:00".parse::<Timestamp>().unwrap(),
                ),
                (
                    "2027-02-01T00:00:00-03:00".parse::<Timestamp>().unwrap(),
                    "2027-03-01T00:00:00-03:00".parse::<Timestamp>().unwrap(),
                ),
            ]
        );
    }
}
