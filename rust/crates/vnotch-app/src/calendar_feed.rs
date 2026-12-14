//! Calendar events read from iCal feeds (`https`/`webcal` links and local `.ics` files).
//!
//! A worker thread reads the sources named in the settings while the Calendar page is shown, parses them with
//! [`vnotch_core::calendar::occurrences`] and publishes the merged events. A feed link is a secret address, so it is
//! never logged or written down: logs name the host or the source's index, and the cache files are keyed by a hash.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use vnotch_core::calendar::{Occurrence, occurrences};
use vnotch_core::settings::model::NotchSettings;

use crate::log;

/// Longest a feed download or `.ics` file may be.
const MAX_BODY: u64 = 20 * 1024 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
/// How soon a refresh that left nothing to show is tried again.
const RETRY: Duration = Duration::from_secs(60);

/// One event of one source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The occurrence.
    pub occ: Occurrence,
    /// Index of the source (in the settings order) it came from.
    pub source: usize,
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
pub struct CalendarFeed {
    snapshot: Arc<Mutex<Snapshot>>,
    wanted: Arc<Mutex<bool>>,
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
        let (shared, want) = (Arc::clone(&snapshot), Arc::clone(&wanted));
        let worker = thread::spawn(move || run(&shared, &want)).thread().clone();
        Self {
            snapshot,
            wanted,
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
fn window(now: Timestamp, days: i32, tz: &TimeZone) -> (Timestamp, Timestamp) {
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
        "{}\u{1}{}",
        cfg.calendar_sources.as_deref().unwrap_or_default(),
        cfg.calendar_days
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
    (from, to): (Timestamp, Timestamp),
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
                per_source.push(
                    bodies
                        .iter()
                        .flat_map(|b| occurrences(b, from, to, &tz))
                        .collect(),
                );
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

fn publish(shared: &Mutex<Snapshot>, events: Vec<Event>, state: FeedState) {
    let next = Snapshot { events, state };
    if let Ok(mut current) = shared.lock()
        && *current != next
    {
        *current = next;
    }
}

#[allow(clippy::too_many_lines, reason = "the worker loop")]
fn run(shared: &Mutex<Snapshot>, wanted: &Mutex<bool>) {
    let client = Client::builder().timeout(HTTP_TIMEOUT).build().ok();
    let mut last_key: Option<String> = None;
    let mut next_at = Instant::now();
    loop {
        if !wanted.lock().is_ok_and(|w| *w) {
            thread::park();
            continue;
        }
        // The committed settings: a link typed in the open settings window must not be fetched or cached before Apply.
        let cfg = crate::settings_ui::live::baseline();
        let key = config_key(&cfg);
        let changed = last_key.as_deref() != Some(key.as_str());
        let now = Instant::now();
        if !changed && now < next_at {
            thread::park_timeout(next_at - now);
            continue;
        }
        let sources = parse_sources(cfg.calendar_sources.as_deref().unwrap_or_default());
        if sources.is_empty() {
            publish(shared, Vec::new(), FeedState::NoSources);
            last_key = Some(key);
            next_at = Instant::now() + Duration::from_secs(3600);
            continue;
        }
        let span = window(Timestamp::now(), cfg.calendar_days, &TimeZone::system());
        if changed {
            // Cached copies first, so the page opens at once and works offline.
            let cached = pass(client.as_ref(), &sources, span, false);
            if cached.loaded {
                publish(shared, cached.events, FeedState::Ok);
            } else {
                publish(shared, Vec::new(), FeedState::Loading);
            }
        }
        let fresh = pass(client.as_ref(), &sources, span, true);
        let state = if fresh.events.is_empty() && fresh.failed > 0 {
            FeedState::Error
        } else {
            FeedState::Ok
        };
        publish(shared, fresh.events, state);
        last_key = Some(key);
        let every = Duration::from_secs(
            u64::try_from(cfg.calendar_refresh_minutes.clamp(5, 240)).unwrap_or(900) * 60,
        );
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
        let got = pass(None, &[Source::File(path.clone())], span, false);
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
}
