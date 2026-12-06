//! The notes document: folders, notes, search and the delete/restore operations behind the Notes page.
//!
//! The whole document is one JSON file (see [`crate::json_store`]). Folder and note ids are never reused, so a
//! restored note keeps its identity. Every operation keeps the document valid: a note always belongs to an existing
//! folder, and the default folder cannot be removed.

use serde::{Deserialize, Serialize};

/// Id of the folder every note falls back to; it always exists and cannot be removed.
pub const DEFAULT_FOLDER_ID: u64 = 1;
/// Name the default folder is created with.
pub const DEFAULT_FOLDER_NAME: &str = "General";
/// Longest folder name in characters.
pub const MAX_FOLDER_CHARS: usize = 40;
/// Longest note body in characters; further typing is refused.
pub const MAX_BODY_CHARS: usize = 200_000;

/// A named group of notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    /// Stable id.
    pub id: u64,
    /// Display name, unique ignoring case.
    pub name: String,
}

/// One note. The first non-empty line is its title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    /// Stable id.
    pub id: u64,
    /// The folder the note is in.
    pub folder: u64,
    /// The text, with `\n` line breaks.
    pub body: String,
    /// Unix milliseconds of the last change.
    pub updated_ms: i64,
}

/// The notes file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NotesDoc {
    /// The next id to hand out.
    pub next_id: u64,
    /// Folders in display order.
    pub folders: Vec<Folder>,
    /// Notes in storage order.
    pub notes: Vec<Note>,
}

impl Default for NotesDoc {
    fn default() -> Self {
        Self {
            next_id: DEFAULT_FOLDER_ID + 1,
            folders: vec![Folder {
                id: DEFAULT_FOLDER_ID,
                name: DEFAULT_FOLDER_NAME.to_owned(),
            }],
            notes: Vec::new(),
        }
    }
}

impl NotesDoc {
    /// Repairs a document read from disk: restores the default folder, moves notes out of folders that do not exist
    /// and makes sure new ids do not collide with stored ones.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        if !self.folders.iter().any(|f| f.id == DEFAULT_FOLDER_ID) {
            self.folders.insert(
                0,
                Folder {
                    id: DEFAULT_FOLDER_ID,
                    name: DEFAULT_FOLDER_NAME.to_owned(),
                },
            );
        }
        let folder_ids: Vec<u64> = self.folders.iter().map(|f| f.id).collect();
        for note in &mut self.notes {
            if !folder_ids.contains(&note.folder) {
                note.folder = DEFAULT_FOLDER_ID;
            }
        }
        let highest = self
            .folders
            .iter()
            .map(|f| f.id)
            .chain(self.notes.iter().map(|n| n.id))
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(highest + 1);
        self
    }

    /// The folder with `id`.
    #[must_use]
    pub fn folder(&self, id: u64) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Adds a folder named `name` (trimmed). Returns its id, or `None` when the name is empty, too long or already
    /// used ignoring case.
    pub fn add_folder(&mut self, name: &str) -> Option<u64> {
        let name = name.trim();
        let chars = name.chars().count();
        if chars == 0 || chars > MAX_FOLDER_CHARS {
            return None;
        }
        let lower = name.to_lowercase();
        if self.folders.iter().any(|f| f.name.to_lowercase() == lower) {
            return None;
        }
        let id = self.take_id();
        self.folders.push(Folder {
            id,
            name: name.to_owned(),
        });
        Some(id)
    }

    /// Removes folder `id`; its notes move to the default folder. The default folder stays. Returns whether a folder
    /// was removed.
    pub fn remove_folder(&mut self, id: u64) -> bool {
        if id == DEFAULT_FOLDER_ID || self.folder(id).is_none() {
            return false;
        }
        self.folders.retain(|f| f.id != id);
        for note in self.notes.iter_mut().filter(|n| n.folder == id) {
            note.folder = DEFAULT_FOLDER_ID;
        }
        true
    }

    /// Adds an empty note to `folder` (the default folder when it does not exist) and returns its id.
    pub fn add_note(&mut self, folder: u64, now_ms: i64) -> u64 {
        let folder = if self.folder(folder).is_some() {
            folder
        } else {
            DEFAULT_FOLDER_ID
        };
        let id = self.take_id();
        self.notes.push(Note {
            id,
            folder,
            body: String::new(),
            updated_ms: now_ms,
        });
        id
    }

    /// The note with `id`.
    #[must_use]
    pub fn note(&self, id: u64) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }

    /// Replaces the body of note `id`. Returns whether the text changed; bodies longer than [`MAX_BODY_CHARS`] are
    /// refused.
    pub fn set_body(&mut self, id: u64, body: String, now_ms: i64) -> bool {
        if body.chars().count() > MAX_BODY_CHARS {
            return false;
        }
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        if note.body == body {
            return false;
        }
        note.body = body;
        note.updated_ms = now_ms;
        true
    }

    /// Removes note `id`, returning it with its index so [`Self::restore_note`] can put it back where it was.
    pub fn remove_note(&mut self, id: u64) -> Option<(Note, usize)> {
        let index = self.notes.iter().position(|n| n.id == id)?;
        Some((self.notes.remove(index), index))
    }

    /// Puts a removed note back at `index` (clamped to the end of the list).
    pub fn restore_note(&mut self, note: Note, index: usize) {
        let index = index.min(self.notes.len());
        self.notes.insert(index, note);
    }

    /// The notes shown for `folder` (`None` for all folders) whose body contains `query` ignoring case, newest
    /// change first.
    #[must_use]
    pub fn listing(&self, folder: Option<u64>, query: &str) -> Vec<&Note> {
        let query = query.trim().to_lowercase();
        let mut shown: Vec<&Note> = self
            .notes
            .iter()
            .filter(|n| folder.is_none_or(|f| n.folder == f))
            .filter(|n| query.is_empty() || n.body.to_lowercase().contains(&query))
            .collect();
        shown.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then(b.id.cmp(&a.id)));
        shown
    }
}

/// The title of a note body: its first non-blank line, trimmed. Empty for an empty note.
#[must_use]
pub fn title(body: &str) -> &str {
    body.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

/// The line after the title, trimmed; empty when the note has only one line.
#[must_use]
pub fn preview(body: &str) -> &str {
    body.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .nth(1)
        .unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> NotesDoc {
        NotesDoc::default()
    }

    #[test]
    fn a_new_document_has_the_default_folder() {
        let d = doc();
        assert_eq!(d.folders.len(), 1);
        assert_eq!(
            d.folder(DEFAULT_FOLDER_ID).unwrap().name,
            DEFAULT_FOLDER_NAME
        );
        assert!(d.next_id > DEFAULT_FOLDER_ID);
    }

    #[test]
    fn folder_names_are_trimmed_unique_ignoring_case_and_bounded() {
        let mut d = doc();
        let work = d.add_folder("  Work ").unwrap();
        assert_eq!(d.folder(work).unwrap().name, "Work");
        assert!(d.add_folder("WORK").is_none());
        assert!(d.add_folder("   ").is_none());
        assert!(d.add_folder(&"x".repeat(MAX_FOLDER_CHARS + 1)).is_none());
        assert!(d.add_folder(&"x".repeat(MAX_FOLDER_CHARS)).is_some());
    }

    #[test]
    fn removing_a_folder_moves_its_notes_home_but_never_the_default() {
        let mut d = doc();
        let work = d.add_folder("Work").unwrap();
        let note = d.add_note(work, 10);
        assert!(d.remove_folder(work));
        assert!(!d.remove_folder(work));
        assert!(!d.remove_folder(DEFAULT_FOLDER_ID));
        assert_eq!(d.note(note).unwrap().folder, DEFAULT_FOLDER_ID);
    }

    #[test]
    fn a_note_added_to_a_missing_folder_lands_in_the_default_one() {
        let mut d = doc();
        let id = d.add_note(999, 5);
        assert_eq!(d.note(id).unwrap().folder, DEFAULT_FOLDER_ID);
    }

    #[test]
    fn delete_then_restore_keeps_identity_and_position() {
        let mut d = doc();
        let a = d.add_note(DEFAULT_FOLDER_ID, 1);
        let b = d.add_note(DEFAULT_FOLDER_ID, 2);
        let c = d.add_note(DEFAULT_FOLDER_ID, 3);
        let (removed, index) = d.remove_note(b).unwrap();
        assert_eq!(index, 1);
        assert!(d.note(b).is_none());
        d.restore_note(removed, index);
        let order: Vec<u64> = d.notes.iter().map(|n| n.id).collect();
        assert_eq!(order, vec![a, b, c]);
    }

    #[test]
    fn set_body_reports_real_changes_only() {
        let mut d = doc();
        let id = d.add_note(DEFAULT_FOLDER_ID, 1);
        assert!(d.set_body(id, "hello".to_owned(), 2));
        assert!(!d.set_body(id, "hello".to_owned(), 3));
        assert_eq!(d.note(id).unwrap().updated_ms, 2);
        assert!(!d.set_body(id, "x".repeat(MAX_BODY_CHARS + 1), 4));
        assert!(!d.set_body(12_345, "nope".to_owned(), 4));
    }

    #[test]
    fn listing_filters_by_folder_and_query_newest_first() {
        let mut d = doc();
        let work = d.add_folder("Work").unwrap();
        let old = d.add_note(DEFAULT_FOLDER_ID, 1);
        let new = d.add_note(work, 9);
        d.set_body(old, "Groceries: milk".to_owned(), 2);
        d.set_body(new, "Sprint review\nMILK price check".to_owned(), 9);
        let all: Vec<u64> = d.listing(None, "").iter().map(|n| n.id).collect();
        assert_eq!(all, vec![new, old]);
        let in_work: Vec<u64> = d.listing(Some(work), "").iter().map(|n| n.id).collect();
        assert_eq!(in_work, vec![new]);
        let searched: Vec<u64> = d.listing(None, " milk ").iter().map(|n| n.id).collect();
        assert_eq!(searched, vec![new, old]);
        assert_eq!(d.listing(Some(work), "groceries").len(), 0);
    }

    #[test]
    fn title_and_preview_skip_blank_lines() {
        assert_eq!(title("\n  \n First  \nsecond"), "First");
        assert_eq!(preview("\n  \n First  \n\n second line"), "second line");
        assert_eq!(title(""), "");
        assert_eq!(preview("only one"), "");
    }

    #[test]
    fn normalization_repairs_a_hand_edited_document() {
        let raw = NotesDoc {
            next_id: 0,
            folders: vec![Folder {
                id: 7,
                name: "Mine".to_owned(),
            }],
            notes: vec![Note {
                id: 9,
                folder: 42,
                body: "orphan".to_owned(),
                updated_ms: 0,
            }],
        };
        let fixed = raw.normalized();
        assert!(fixed.folder(DEFAULT_FOLDER_ID).is_some());
        assert_eq!(fixed.notes[0].folder, DEFAULT_FOLDER_ID);
        assert!(fixed.next_id > 9);
    }

    #[test]
    fn json_uses_camel_case_and_round_trips() {
        let mut d = doc();
        let id = d.add_note(DEFAULT_FOLDER_ID, 77);
        d.set_body(id, "a\nb".to_owned(), 78);
        let json = serde_json::to_string(&d).unwrap();
        assert!(json.contains("\"nextId\""));
        assert!(json.contains("\"updatedMs\":78"));
        let back: NotesDoc = serde_json::from_str(&json).unwrap();
        assert_eq!(back, d);
    }
}
