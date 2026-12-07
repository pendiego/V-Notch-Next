//! The notes file: where it lives, how it is loaded, and when a change reaches the disk.
//!
//! The file is `%LOCALAPPDATA%\V-Notch\notes.json`. Changes are kept in memory at once and written after a short
//! pause, and at the latest after [`MAX_WAIT_MS`] of continuous typing. A file that cannot be read is never written
//! over.

use std::path::PathBuf;

use vnotch_core::json_store::{self, Load};
use vnotch_core::notes::NotesDoc;

use crate::{local_time, log, settings};

/// Quiet time after the last change before the notes are written.
const QUIET_MS: f64 = 800.0;
/// Longest a change may wait unwritten while typing continues.
const MAX_WAIT_MS: f64 = 5_000.0;

/// The notes document and its file.
pub struct NotesFile {
    path: Option<PathBuf>,
    /// The notes as they are shown and edited.
    pub doc: NotesDoc,
    /// The file exists but could not be read, so it is not written.
    read_only: bool,
    /// When the first unsaved change was made, and when the latest one was, on the app clock in milliseconds.
    dirty: Option<(f64, f64)>,
}

impl NotesFile {
    /// Loads the notes from the app data folder. A corrupt file is moved aside and the notes start empty.
    #[must_use]
    pub fn open() -> Self {
        let path = settings::local_dir().map(|dir| dir.join("notes.json"));
        let (doc, read_only) = match path.as_deref() {
            None => (NotesDoc::default(), true),
            Some(path) => match json_store::load::<NotesDoc>(path, local_time::now_unix_sec()) {
                Load::Fresh(doc) | Load::Loaded(doc) => (doc.normalized(), false),
                Load::Recovered { value, moved_to } => {
                    log::error(
                        "NOTES",
                        &format!(
                            "notes file was unreadable and moved to {}",
                            moved_to.display()
                        ),
                    );
                    (value, false)
                }
                Load::Unreadable(reason) => {
                    log::error("NOTES", &format!("notes file cannot be read: {reason}"));
                    (NotesDoc::default(), true)
                }
            },
        };
        Self {
            path,
            doc,
            read_only,
            dirty: None,
        }
    }

    /// Records a change made at `now_ms`; it is written once the notes have been quiet for a moment.
    pub fn changed(&mut self, now_ms: f64) {
        let since = self.dirty.map_or(now_ms, |(since, _)| since);
        self.dirty = Some((since, now_ms));
    }

    /// Writes the notes when a change is waiting and the quiet time has passed, or at once when `force` is set.
    pub fn save_if_due(&mut self, now_ms: f64, force: bool) {
        let Some((since, last)) = self.dirty else {
            return;
        };
        let due = now_ms - last >= QUIET_MS || now_ms - since >= MAX_WAIT_MS;
        if !(force || due) {
            return;
        }
        self.dirty = None;
        self.write();
    }

    /// Milliseconds from `now_ms` until a waiting change is due to be written; `None` when nothing waits.
    #[must_use]
    pub fn next_save_in(&self, now_ms: f64) -> Option<f64> {
        let (since, last) = self.dirty?;
        Some(((last + QUIET_MS).min(since + MAX_WAIT_MS) - now_ms).max(0.0))
    }

    fn write(&self) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        if self.read_only {
            return;
        }
        if let Err(err) = json_store::save(path, &self.doc) {
            log::error("NOTES", &err.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> NotesFile {
        NotesFile {
            path: None,
            doc: NotesDoc::default(),
            read_only: true,
            dirty: None,
        }
    }

    #[test]
    fn the_next_save_waits_for_quiet_but_not_past_the_longest_wait() {
        let mut f = file();
        assert_eq!(f.next_save_in(0.0), None);
        f.changed(1_000.0);
        assert_eq!(f.next_save_in(1_200.0), Some(600.0));
        f.changed(5_500.0);
        f.changed(5_900.0);
        // Quiet would be due at 6700, but the first change at 1000 must be written by 6000.
        assert_eq!(f.next_save_in(5_950.0), Some(50.0));
        assert_eq!(f.next_save_in(9_000.0), Some(0.0));
    }
}
