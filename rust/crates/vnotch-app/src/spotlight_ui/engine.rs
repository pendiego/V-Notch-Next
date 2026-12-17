//! The search engine on its own thread. Queries, launches and "Search in browser" run there; results come back on the
//! window's event queue and outcomes on its mailbox, both waking the window.
//!
//! [`Stale`] keeps only the newest result batch and [`Debounce`] waits for typing to pause; both are pure and tested.

#[cfg(windows)]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use std::sync::mpsc::{self, Receiver, Sender};
#[cfg(windows)]
use std::thread;

#[cfg(windows)]
use serde_json::json;
#[cfg(windows)]
use vnotch_core::spotlight::{SpotlightPreferencesState, SpotlightResultKind, SpotlightSearchItem};
#[cfg(windows)]
use vnotch_rust::events::EventQueue;
#[cfg(windows)]
use vnotch_rust::sys::m09::engine::SpotlightSearchEngine;
#[cfg(windows)]
use vnotch_rust::sys::m09::events::SpotlightEvent;
#[cfg(windows)]
use vnotch_rust::sys::m09::shell_launcher::open_web_url;

#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::mailbox::Mailbox;
#[cfg(windows)]
use crate::settings::local_dir;

/// Most results one query returns.
const RESULT_LIMIT: i32 = 40;

/// What a launch or a web search ended with, for the bar to show or act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The item opened or the page was handed to the browser.
    Done,
    /// It did not open; carries the label of what was attempted.
    Failed(String),
    /// The user declined the administrator prompt: nothing to show, the bar stays.
    Cancelled,
    /// The application of this target is now pinned or unpinned.
    Pinned {
        /// Target of the application.
        target: String,
        /// Its pin state after the change.
        pinned: bool,
    },
    /// Pinning was refused: the pin limit is reached.
    PinLimit,
}

/// A request for the engine thread.
#[cfg(windows)]
enum Job {
    /// Search for this text.
    Query(String),
    /// Open or reveal an engine item; `query` is recorded as the launch's query.
    Run {
        item: SpotlightSearchItem,
        reveal: bool,
        query: String,
        label: String,
        session: u64,
    },
    /// Start an engine item as administrator; `query` is recorded as the launch's query.
    Elevate {
        item: SpotlightSearchItem,
        query: String,
        label: String,
        session: u64,
    },
    /// Pin or unpin an application.
    Pin {
        item: SpotlightSearchItem,
        pinned: bool,
        session: u64,
    },
    /// Open this web address.
    Open {
        url: String,
        label: String,
        session: u64,
    },
}

/// The handle the window uses to talk to the engine thread.
#[cfg(windows)]
pub struct Engine {
    jobs: Sender<Job>,
    /// The bar session new jobs belong to: their outcomes carry it, so a late one is not read by a later session.
    session: AtomicU64,
}

#[cfg(windows)]
impl Engine {
    /// Starts the engine thread. Its results go to `queue` and its outcomes to `outcomes`.
    ///
    /// # Errors
    /// Returns a message when the thread cannot be started.
    pub fn start(
        queue: Arc<EventQueue<SpotlightEvent>>,
        outcomes: Mailbox<(u64, Outcome)>,
    ) -> Result<Self, String> {
        let (jobs, inbox) = mpsc::channel();
        thread::Builder::new()
            .name("spotlight-engine".to_owned())
            .spawn(move || serve(&inbox, queue, &outcomes))
            .map_err(|e| format!("spotlight engine thread: {e}"))?;
        Ok(Self {
            jobs,
            session: AtomicU64::new(0),
        })
    }

    /// Makes `session` the one the jobs sent from now on belong to.
    pub fn begin_session(&self, session: u64) {
        self.session.store(session, Ordering::Relaxed);
    }

    /// Searches for `text`; the newest query wins.
    pub fn query(&self, text: &str) {
        self.send(Job::Query(text.to_owned()));
    }

    /// Opens or, with `reveal`, shows `item` in its folder.
    pub fn run(&self, item: SpotlightSearchItem, reveal: bool, (query, label): (&str, &str)) {
        self.send(Job::Run {
            item,
            reveal,
            query: query.to_owned(),
            label: label.to_owned(),
            session: self.session.load(Ordering::Relaxed),
        });
    }

    /// Starts `item` as administrator.
    pub fn elevate(&self, item: SpotlightSearchItem, (query, label): (&str, &str)) {
        self.send(Job::Elevate {
            item,
            query: query.to_owned(),
            label: label.to_owned(),
            session: self.session.load(Ordering::Relaxed),
        });
    }

    /// Pins or unpins the application `item` and saves the preferences.
    pub fn pin(&self, item: SpotlightSearchItem, pinned: bool) {
        self.send(Job::Pin {
            item,
            pinned,
            session: self.session.load(Ordering::Relaxed),
        });
    }

    /// Opens the web address `url`.
    pub fn open(&self, url: String, label: &str) {
        self.send(Job::Open {
            url,
            label: label.to_owned(),
            session: self.session.load(Ordering::Relaxed),
        });
    }

    fn send(&self, job: Job) {
        if self.jobs.send(job).is_err() {
            log::error("SPOTLIGHT", "engine thread is not running");
        }
    }
}

#[cfg(windows)]
fn serve(
    inbox: &Receiver<Job>,
    queue: Arc<EventQueue<SpotlightEvent>>,
    outcomes: &Mailbox<(u64, Outcome)>,
) {
    // A saved file the engine cannot parse must not take the bar down: start without saved state then.
    let started = SpotlightSearchEngine::new(Arc::clone(&queue), &config_json(true)).or_else(|e| {
        log::error("SPOTLIGHT", &format!("saved search state ignored: {e}"));
        for path in saved_state_paths() {
            set_aside(&path);
        }
        SpotlightSearchEngine::new(Arc::clone(&queue), &config_json(false))
    });
    let engine = match started {
        Ok(engine) => Arc::new(engine),
        Err(e) => {
            log::error("SPOTLIGHT", &format!("engine unavailable: {e}"));
            return;
        }
    };
    engine.warmup();
    for job in inbox {
        handle(&engine, &queue, job, outcomes);
    }
}

#[cfg(windows)]
fn handle(
    engine: &Arc<SpotlightSearchEngine>,
    queue: &EventQueue<SpotlightEvent>,
    job: Job,
    outcomes: &Mailbox<(u64, Outcome)>,
) {
    match job {
        Job::Query(text) => match engine.submit_query(&text, RESULT_LIMIT) {
            // An empty query lists the pinned apps, as the batch of the same generation that follows its empty answer.
            Ok(generation) if text.trim().is_empty() => {
                let items = pinned_items(engine);
                let _ = queue.push(SpotlightEvent::SpotlightUpdate {
                    generation,
                    is_final: true,
                    items,
                });
            }
            Ok(_) => {}
            Err(e) => log::error("SPOTLIGHT", &format!("query failed: {e}")),
        },
        Job::Run {
            item,
            reveal,
            query,
            label,
            session,
        } => outcomes.post((session, launch(engine, &item, reveal, (&query, label)))),
        Job::Elevate {
            item,
            query,
            label,
            session,
        } => {
            let (engine, outcomes) = (Arc::clone(engine), outcomes.clone());
            // The administrator prompt waits on the user: keep the queries answering meanwhile.
            let spawned = thread::Builder::new()
                .name("spotlight-elevate".to_owned())
                .spawn(move || {
                    let outcome = elevate(&item.target, &label);
                    if outcome == Outcome::Done {
                        record(&engine, &item, &query);
                    }
                    outcomes.post((session, outcome));
                });
            if let Err(e) = spawned {
                log::error("SPOTLIGHT", &format!("elevate thread: {e}"));
            }
        }
        Job::Pin {
            item,
            pinned,
            session,
        } => outcomes.post((session, set_pinned(engine, &item, pinned))),
        Job::Open { url, label, session } => outcomes.post((
            session,
            match open_web_url(&url) {
                Ok(()) => Outcome::Done,
                Err(e) => {
                    log::error("SPOTLIGHT", &format!("web search failed: {e}"));
                    Outcome::Failed(label)
                }
            },
        )),
    }
}

#[cfg(windows)]
fn launch(
    engine: &SpotlightSearchEngine,
    item: &SpotlightSearchItem,
    reveal: bool,
    (query, label): (&str, String),
) -> Outcome {
    match engine.execute_target_path(&item.target, reveal) {
        Ok(_) => {
            if !reveal {
                record(engine, item, query);
            }
            Outcome::Done
        }
        Err(e) => {
            log::error("SPOTLIGHT", &format!("launch failed: {e}"));
            Outcome::Failed(label)
        }
    }
}

/// `ERROR_CANCELLED`: the user declined the administrator prompt.
#[cfg(windows)]
const ERROR_CANCELLED: u32 = 1223;

/// Starts `target` with the `runas` verb.
#[cfg(windows)]
fn elevate(target: &str, label: &str) -> Outcome {
    use std::mem::{size_of, zeroed};

    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows_sys::w;

    let wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: the structure is plain data filled below; the verb and `wide` are NUL-terminated and outlive the call.
    let (ok, error) = unsafe {
        let mut info: SHELLEXECUTEINFOW = zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.lpVerb = w!("runas");
        info.lpFile = wide.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        (ShellExecuteExW(&raw mut info) != 0, GetLastError())
    };
    if ok {
        Outcome::Done
    } else if error == ERROR_CANCELLED {
        Outcome::Cancelled
    } else {
        log::error("SPOTLIGHT", &format!("elevated launch failed: error {error}"));
        Outcome::Failed(label.to_owned())
    }
}

/// Pins or unpins the application, keeping its alias, and saves the preferences. Refused by the engine at the pin
/// limit: the saved state then shows no pin for it.
#[cfg(windows)]
fn set_pinned(engine: &SpotlightSearchEngine, item: &SpotlightSearchItem, pinned: bool) -> Outcome {
    let state = |json: Result<String, _>| {
        json.ok()
            .and_then(|text| serde_json::from_str::<SpotlightPreferencesState>(&text).ok())
    };
    let same = |target: &str| target.eq_ignore_ascii_case(&item.target);
    let alias = state(engine.prefs_command(0, "{}"))
        .and_then(|s| s.apps.into_iter().find(|app| same(&app.target)))
        .map(|app| app.alias)
        .unwrap_or_default();
    let payload = json!({ "item": item, "pinned": pinned, "alias": alias }).to_string();
    let Some(saved) = state(engine.prefs_command(1, &payload)) else {
        log::error("SPOTLIGHT", "pin change failed");
        return Outcome::Failed(item.title.clone());
    };
    let now = saved.apps.iter().any(|app| same(&app.target) && app.pinned);
    if pinned && !now {
        return Outcome::PinLimit;
    }
    if let Err(e) = engine.prefs_command(5, "{}") {
        log::error("SPOTLIGHT", &format!("preferences not saved: {e}"));
    }
    Outcome::Pinned {
        target: item.target.clone(),
        pinned: now,
    }
}

/// Counts the launch for ranking and saves the usage file, so frequent items rank first next time.
#[cfg(windows)]
fn record(engine: &SpotlightSearchEngine, item: &SpotlightSearchItem, query: &str) {
    let launch = json!({ "item": item, "query": query }).to_string();
    if let Err(e) = engine.record_launch(&launch) {
        log::error("SPOTLIGHT", &format!("usage not recorded: {e}"));
    }
    if let Err(e) = engine.usage_command(3, true) {
        log::error("SPOTLIGHT", &format!("usage not saved: {e}"));
    }
}

/// The engine's JSON configuration: the usage file under `%LOCALAPPDATA%\V-Notch`, and the default number format.
#[cfg(windows)]
fn config_json(persisted: bool) -> String {
    let mut config = json!({ "decimalSeparator": ".", "negativeSign": "-" });
    if let Some(dir) = local_dir() {
        let usage = dir.join("spotlight-usage.json");
        let prefs = dir.join("spotlight-usage.preferences.json");
        config["usagePath"] = json!(usage.display().to_string());
        config["prefsPath"] = json!(prefs.display().to_string());
        // The engine takes saved launch history and pinned apps inline; it does not read the files itself.
        if persisted {
            for (key, path) in [("usage", &usage), ("preferences", &prefs)] {
                let Ok(text) = std::fs::read_to_string(path) else {
                    continue;
                };
                match serde_json::from_str::<serde_json::Value>(&text) {
                    Ok(saved) => config[key] = saved,
                    Err(_) => set_aside(path),
                }
            }
        }
    }
    config.to_string()
}

/// The saved usage and preferences files.
#[cfg(windows)]
fn saved_state_paths() -> Vec<std::path::PathBuf> {
    local_dir().map_or_else(Vec::new, |dir| {
        vec![
            dir.join("spotlight-usage.json"),
            dir.join("spotlight-usage.preferences.json"),
        ]
    })
}

/// Renames a saved file the engine cannot use to `.bak`, so the next save does not overwrite the history or pins in it.
#[cfg(windows)]
fn set_aside(path: &std::path::Path) {
    if !path.exists() {
        return;
    }
    let mut backup = path.as_os_str().to_owned();
    backup.push(".bak");
    match std::fs::rename(path, &backup) {
        Ok(()) => log::error("SPOTLIGHT", &format!("unusable {} kept as .bak", path.display())),
        Err(e) => log::error("SPOTLIGHT", &format!("cannot back up {}: {e}", path.display())),
    }
}

/// The pinned apps of the saved preferences, shown while the query is empty.
#[cfg(windows)]
fn pinned_items(engine: &SpotlightSearchEngine) -> Vec<SpotlightSearchItem> {
    let Ok(state) = engine.prefs_command(0, "{}") else {
        return Vec::new();
    };
    let Ok(state) = serde_json::from_str::<SpotlightPreferencesState>(&state) else {
        return Vec::new();
    };
    state
        .apps
        .into_iter()
        .filter(|app| app.pinned && !app.target.trim().is_empty())
        .take(usize::try_from(RESULT_LIMIT).unwrap_or_default())
        .map(|app| {
            let id = if app.id.is_empty() {
                format!("app:{}", app.target)
            } else {
                app.id
            };
            let mut item =
                SpotlightSearchItem::new(id, SpotlightResultKind::Application, app.title, app.target);
            item.icon_path = app.icon_path;
            item.is_pinned = true;
            item
        })
        .collect()
}

/// The Linux stand-in for the Windows search engine, which is not ported: it never starts.
#[cfg(not(windows))]
pub struct Engine;

#[cfg(not(windows))]
impl Engine {
    /// Starts nothing on this platform.
    ///
    /// # Errors
    /// Always: the search engine is unavailable on this platform.
    pub fn start(_outcomes: crate::mailbox::Mailbox<(u64, Outcome)>) -> Result<Self, String> {
        Err("the spotlight engine is unavailable on this platform".to_owned())
    }

    /// Sets the session of later jobs; no job runs on this platform.
    pub fn begin_session(&self, _session: u64) {}

    /// Searches for `text`; nothing is searched on this platform.
    pub fn query(&self, _text: &str) {}

    /// Opens or reveals `item`; nothing is opened on this platform.
    pub fn run(
        &self,
        _item: vnotch_core::spotlight::SpotlightSearchItem,
        _reveal: bool,
        _query: (&str, &str),
    ) {
    }

    /// Starts `item` as administrator; nothing starts on this platform.
    pub fn elevate(&self, _item: vnotch_core::spotlight::SpotlightSearchItem, _query: (&str, &str)) {}

    /// Pins or unpins `item`; nothing changes on this platform.
    pub fn pin(&self, _item: vnotch_core::spotlight::SpotlightSearchItem, _pinned: bool) {}

    /// Opens the web address `url`; nothing is opened on this platform.
    pub fn open(&self, _url: String, _label: &str) {}
}

/// Latest-wins filter for result batches: a batch is kept only when its generation is not older than the newest one
/// kept, so a slow search can never replace the results of a newer query.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stale {
    newest: u64,
}

impl Stale {
    /// Whether a batch of `generation` is kept; keeping it makes it the newest.
    pub fn accept(&mut self, generation: u64) -> bool {
        if generation < self.newest {
            return false;
        }
        self.newest = generation;
        true
    }
}

/// Trailing debounce on a millisecond clock: [`Debounce::poll`] reports once `quiet_ms` passed since the last
/// [`Debounce::touch`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Debounce {
    quiet_ms: f64,
    last: Option<f64>,
}

impl Debounce {
    /// A debounce that fires after `quiet_ms` without a new touch.
    #[must_use]
    pub const fn new(quiet_ms: f64) -> Self {
        Self {
            quiet_ms,
            last: None,
        }
    }

    /// Restarts the quiet period at `now_ms`.
    pub fn touch(&mut self, now_ms: f64) {
        self.last = Some(now_ms);
    }

    /// Drops a pending firing.
    pub fn cancel(&mut self) {
        self.last = None;
    }

    /// Returns `true` once, when the quiet period has passed; the firing is then consumed.
    pub fn poll(&mut self, now_ms: f64) -> bool {
        match self.last {
            Some(last) if now_ms - last >= self.quiet_ms => {
                self.last = None;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_batches_never_replace_a_newer_one() {
        let mut stale = Stale::default();
        assert!(stale.accept(1));
        assert!(stale.accept(3));
        assert!(!stale.accept(2), "an older batch arriving late is dropped");
        assert!(stale.accept(3), "another batch of the newest query is kept");
    }

    #[test]
    fn debounce_fires_once_after_the_quiet_period() {
        let mut debounce = Debounce::new(60.0);
        assert!(!debounce.poll(0.0));
        debounce.touch(100.0);
        assert!(!debounce.poll(150.0));
        assert!(debounce.poll(160.0));
        assert!(!debounce.poll(400.0), "a firing is consumed");
    }

    #[test]
    fn typing_restarts_the_quiet_period() {
        let mut debounce = Debounce::new(60.0);
        debounce.touch(0.0);
        debounce.touch(50.0);
        assert!(!debounce.poll(80.0));
        assert!(debounce.poll(110.0));
    }

    #[test]
    fn cancelled_debounce_never_fires() {
        let mut debounce = Debounce::new(60.0);
        debounce.touch(0.0);
        debounce.cancel();
        assert!(!debounce.poll(1000.0));
    }
}
