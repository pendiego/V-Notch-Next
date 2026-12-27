//! GitHub checks for the folded pill: a worker asks `gh` about them while the source is on, counts the ones running
//! and posts a card when one ends.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, Thread};
use std::time::Duration;

use vnotch_core::pill_status::ci::{self, CiRun, CiState};

use crate::banner::CardAction;
use crate::capture::notice::{self, Toast};
use crate::{gh, i18n, log};

/// Wait between reads with nothing running.
const IDLE_EVERY: Duration = Duration::from_secs(60);
/// Wait between reads while a run is in progress.
const BUSY_EVERY: Duration = Duration::from_secs(20);
/// Wait after a failed read.
const RETRY_EVERY: Duration = Duration::from_secs(300);
/// Longest one `gh api graphql` run may take.
const RUN_LIMIT: Duration = Duration::from_secs(20);

static ON: AtomicBool = AtomicBool::new(false);
static CHANGED: AtomicBool = AtomicBool::new(false);
/// The last answer; kept when a read fails.
static RUNS: Mutex<Vec<CiRun>> = Mutex::new(Vec::new());
static WORKER: OnceLock<Option<Thread>> = OnceLock::new();

fn runs() -> MutexGuard<'static, Vec<CiRun>> {
    RUNS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn count(runs: &[CiRun]) -> u32 {
    let n = runs.iter().filter(|r| r.state == CiState::Running).count();
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Turns the source on or off; off forgets everything read.
pub fn configure(on: bool) {
    if ON.swap(on, Ordering::AcqRel) == on {
        return;
    }
    if !on {
        runs().clear();
        CHANGED.store(true, Ordering::Release);
    }
    let worker = WORKER.get_or_init(|| {
        thread::Builder::new()
            .name("pill-ci".to_owned())
            .spawn(run)
            .inspect_err(|err| log::error("CI", &format!("pill-ci thread not started: {err}")))
            .ok()
            .map(|handle| handle.thread().clone())
    });
    if let Some(worker) = worker {
        worker.unpark();
    }
}

/// How many runs are in progress.
pub fn running() -> u32 {
    count(&runs())
}

/// Whether the count changed since the last call.
pub fn take_changed() -> bool {
    CHANGED.swap(false, Ordering::AcqRel)
}

fn run() {
    let query = format!("query={}", ci::QUERY);
    let mut failing = false;
    loop {
        if !ON.load(Ordering::Acquire) {
            failing = false;
            thread::park();
            continue;
        }
        let wait = poll(&query, &mut failing);
        thread::park_timeout(wait);
    }
}

/// Reads the checks once and returns how long to wait for the next read.
fn poll(query: &str, failing: &mut bool) -> Duration {
    if crate::settings_ui::live::baseline().pause_refresh_on_battery_saver
        && crate::power::battery_now().is_battery_saver
    {
        return IDLE_EVERY;
    }
    let found = gh::run(&["api", "graphql", "-f", query], RUN_LIMIT)
        .map_err(|err| format!("{err:?}"))
        .and_then(|json| ci::parse(&json).ok_or_else(|| "unreadable answer".to_owned()));
    match found {
        Ok(found) => {
            *failing = false;
            if publish(found) {
                BUSY_EVERY
            } else {
                IDLE_EVERY
            }
        }
        Err(why) => {
            if !*failing {
                log::error("CI", &format!("GitHub checks not read: {why}"));
            }
            *failing = true;
            RETRY_EVERY
        }
    }
}

/// Stores `found`, posts a card for each run that ended and returns whether any is still running.
fn publish(found: Vec<CiRun>) -> bool {
    let mut held = runs();
    // Switched off while `gh` ran: the answer is dropped.
    if !ON.load(Ordering::Acquire) {
        return false;
    }
    let ended = ci::finished(&held, &found);
    let (before, now) = (count(&held), count(&found));
    *held = found;
    drop(held);
    if before != now {
        CHANGED.store(true, Ordering::Release);
        crate::notch::wake();
    }
    for run in ended {
        let title = if run.state == CiState::Passed {
            "ci.passed"
        } else {
            "ci.failed"
        };
        notice::post(
            Toast::new(i18n::tr(title), format!("{} · {}", run.repo, run.label))
                .with_action(CardAction::OpenLink(run.url)),
        );
    }
    now > 0
}
