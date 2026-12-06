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
