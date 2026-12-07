//! Reminders on the notch: the Notes page's entry, the list of what is coming due, and the banner that shows each one.
//!
//! The document lives in `%LOCALAPPDATA%\V-Notch\reminders.json` and is written at once on each change. The shell polls
//! [`Reminders::poll_next`] from its timer tick, on the UI thread, so a due reminder becomes a banner and a chime without any
//! cross-thread hand-off. A reminder whose time passed while the app was closed is `Pending` in the file and fires on
//! the first poll, marked as missed.

use std::cell::RefCell;
use std::path::PathBuf;

use vnotch_core::civil::{SECONDS_PER_DAY, days_from_civil};
use vnotch_core::json_store::{self, Load};
use vnotch_core::reminders::grammar::{self, Clock, ParseError};
use vnotch_core::reminders::{RemindersDoc, State};
use crate::local_time::SYSTEMTIME;
#[cfg(windows)]
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;

use crate::banner::AppNotice;
use crate::{i18n, local_time, log, settings};

/// Minutes a snoozed reminder waits before it comes back.
pub const SNOOZE_MINUTES: i64 = 10;
/// A reminder fired this long after its due time is announced as missed.
const MISSED_AFTER_SECS: i64 = 60;

/// One reminder as the Notes page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderRow {
    /// The reminder's id.
    pub id: u64,
    /// When it is due, as shown.
    pub due: String,
    /// What to remind about.
    pub text: String,
    /// Whether it has already been shown and waits for the user to finish it.
    pub fired: bool,
}

/// The reminders and their file.
pub struct Reminders {
    path: Option<PathBuf>,
    doc: RefCell<RemindersDoc>,
    /// The file exists but could not be read, so it is never written over.
    read_only: bool,
}

impl Reminders {
    /// Loads the reminders from the app data folder. A corrupt file is moved aside and the list starts empty.
    #[must_use]
    pub fn open() -> Self {
        let path = settings::local_dir().map(|dir| dir.join("reminders.json"));
        let (doc, read_only) = match path.as_deref() {
            None => (RemindersDoc::default(), true),
            Some(path) => {
                match json_store::load::<RemindersDoc>(path, local_time::now_unix_sec()) {
                    Load::Fresh(doc) | Load::Loaded(doc) => (doc.normalized(), false),
                    Load::Recovered { value, moved_to } => {
                        log::error(
                            "REMINDERS",
                            &format!("reminders file moved to {}", moved_to.display()),
                        );
                        (value, false)
                    }
                    Load::Unreadable(reason) => {
                        log::error(
                            "REMINDERS",
                            &format!("reminders file cannot be read: {reason}"),
                        );
                        (RemindersDoc::default(), true)
                    }
                }
            }
        };
        Self {
            path,
            doc: RefCell::new(doc),
            read_only,
        }
    }

    /// Schedules the phrase typed in the entry at the current time and returns when it is due, as shown.
    ///
    /// # Errors
    /// Returns why the phrase did not make a reminder.
    pub fn add(&self, phrase: &str) -> Result<String, ParseError> {
        let now = local_time::now_unix_sec();
        let clock = clock_at(now);
        let parsed = grammar::parse(phrase, clock)?;
        self.doc.borrow_mut().add(&parsed.text, parsed.due_unix);
        self.persist();
        Ok(due_text(parsed.due_unix, now))
    }

    /// The reminders not yet dismissed, soonest first, as the Notes page lists them.
    #[must_use]
    pub fn rows(&self) -> Vec<ReminderRow> {
        let now = local_time::now_unix_sec();
        self.doc
            .borrow()
            .active()
            .into_iter()
            .map(|r| ReminderRow {
                id: r.id,
                due: due_text(r.due_unix, now),
                text: r.text.clone(),
                fired: r.state == State::Fired,
            })
            .collect()
    }

    /// Dismisses reminder `id`.
    pub fn finish(&self, id: u64) {
        if self.doc.borrow_mut().finish(id) {
            self.persist();
        }
    }

    /// Pushes reminder `id` back by [`SNOOZE_MINUTES`] from `now_unix`.
    pub fn snooze(&self, id: u64, now_unix: i64) {
        if self.doc.borrow_mut().snooze(id, now_unix, SNOOZE_MINUTES) {
            self.persist();
        }
    }

    /// Fires the earliest reminder due at `now_unix`: marks it shown and returns its banner text. One per call, so
    /// the caller asks only when a banner can really be presented and later reminders wait their turn.
    #[must_use]
    pub fn poll_next(&self, now_unix: i64) -> Option<String> {
        let mut doc = self.doc.borrow_mut();
        let id = *doc.due(now_unix).first()?;
        let item = doc.get(id)?.clone();
        doc.mark_fired(id);
        drop(doc);
        self.persist();
        Some(if now_unix - item.due_unix > MISSED_AFTER_SECS {
            i18n::tr_with("reminders.missed", &[&item.text])
        } else {
            item.text
        })
    }

    fn persist(&self) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        if self.read_only {
            return;
        }
        if let Err(err) = json_store::save(path, &*self.doc.borrow()) {
            log::error("REMINDERS", &err.to_string());
        }
    }
}

/// Plays the reminder chime (the same system sound the timer uses).
#[cfg(windows)]
pub fn chime() {
    // SAFETY: MessageBeep takes only a sound id; it has no other preconditions.
    unsafe {
        MessageBeep(MB_ICONASTERISK);
    }
}

/// Linux: there is no system chime, so the reminder is silent.
#[cfg(not(windows))]
pub fn chime() {}

/// The banner card a fired reminder shows. It has no sending app, so clicking it activates nothing.
pub fn notice(text: String) -> AppNotice {
    AppNotice {
        app_id: String::new(),
        app_name: i18n::tr("reminders.app"),
        title: i18n::tr("reminders.title"),
        body: text,
        logo: None,
        action: None,
    }
}

/// The clock a phrase is read at: `now_unix` and the local offset from UTC at that moment.
fn clock_at(now_unix: i64) -> Clock {
    Clock {
        now_unix,
        offset_secs: local_offset(now_unix),
    }
}

/// Local time minus UTC at `now_unix`, from the OS's local wall-clock parts. Zero when the OS cannot convert.
fn local_offset(now_unix: i64) -> i64 {
    local_time::local_parts(now_unix).map_or(0, |t| local_seconds(&t) - now_unix)
}

/// Seconds since the Unix epoch of the wall-clock fields in `t`, read as if they were UTC.
fn local_seconds(t: &SYSTEMTIME) -> i64 {
    let days = days_from_civil(i64::from(t.wYear), i64::from(t.wMonth), i64::from(t.wDay));
    days * SECONDS_PER_DAY
        + i64::from(t.wHour) * 3_600
        + i64::from(t.wMinute) * 60
        + i64::from(t.wSecond)
}

/// The due time as the list and the entry show it: the clock time, with the day when it is not today.
fn due_text(due_unix: i64, now_unix: i64) -> String {
    let time = local_time::short_time(due_unix, &i18n::culture());
    let (Some(due), Some(now)) = (
        local_time::local_parts(due_unix),
        local_time::local_parts(now_unix),
    ) else {
        return time;
    };
    if due.wYear == now.wYear && due.wMonth == now.wMonth && due.wDay == now.wDay {
        time
    } else {
        format!("{:02}/{:02} {time}", due.wDay, due.wMonth)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reminder store that is not written to disk.
    fn memory() -> Reminders {
        Reminders {
            path: None,
            doc: RefCell::new(RemindersDoc::default()),
            read_only: true,
        }
    }

    #[test]
    fn a_due_reminder_fires_once_and_stays_listed_until_finished() {
        let store = memory();
        store.doc.borrow_mut().add("call mom", 1_000);
        assert!(store.poll_next(999).is_none(), "not due yet");
        assert_eq!(store.poll_next(1_000), Some("call mom".to_owned()));
        assert!(store.poll_next(2_000).is_none(), "shown once");
        let rows = store.doc.borrow().active().len();
        assert_eq!(rows, 1, "still listed until finished");
        store.finish(1);
        assert_eq!(store.doc.borrow().active().len(), 0);
    }

    #[test]
    fn a_reminder_that_came_due_long_ago_is_announced_as_missed() {
        let store = memory();
        store.doc.borrow_mut().add("water plants", 1_000);
        let text = store
            .poll_next(1_000 + MISSED_AFTER_SECS + 1)
            .expect("announced");
        assert_ne!(text, "water plants");
    }

    #[test]
    fn a_snoozed_reminder_comes_back_after_the_snooze_time() {
        let store = memory();
        store.doc.borrow_mut().add("stretch", 500);
        assert_eq!(store.poll_next(500).as_deref(), Some("stretch"));
        store.snooze(1, 500);
        let back_at = 500 + SNOOZE_MINUTES * 60;
        assert!(store.poll_next(back_at - 1).is_none());
        assert_eq!(store.poll_next(back_at), Some("stretch".to_owned()));
    }

    #[test]
    fn simultaneous_reminders_are_handed_out_one_per_call_earliest_first() {
        let store = memory();
        store.doc.borrow_mut().add("second", 1_010);
        store.doc.borrow_mut().add("first", 1_000);
        assert_eq!(store.poll_next(1_020).as_deref(), Some("first"));
        assert_eq!(store.poll_next(1_020).as_deref(), Some("second"));
        assert!(store.poll_next(1_020).is_none());
    }

    #[test]
    fn a_reminder_not_asked_for_stays_unfired_until_the_next_call() {
        let store = memory();
        store.doc.borrow_mut().add("wait for the notch", 1_000);
        // The shell does not call while the notch is expanded; nothing is marked shown meanwhile.
        assert_eq!(store.doc.borrow().due(1_005).len(), 1);
        assert_eq!(
            store.poll_next(1_005).as_deref(),
            Some("wait for the notch")
        );
    }
}
