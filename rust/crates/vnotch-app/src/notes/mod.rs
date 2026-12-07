//! The Notes page: folders, notes with search, an editor, and the entry for reminders.
//!
//! Layout is in DIPs from the notch's top-left corner. The left column holds the search field, the folder chips and
//! the list (reminders first, then notes); the right column holds the editor and the reminder entry, with the footer
//! below for messages, the undo of a delete and the delete button. Text fields and the editor take keys only while
//! they hold the focus, and the page asks the notch for keyboard focus then.

pub(crate) mod buffer;
#[cfg(windows)]
mod editor;
#[cfg(windows)]
mod input;
#[cfg(windows)]
mod paint;
pub(crate) mod store;

#[cfg(windows)]
pub use input::EditorDrag;

use vnotch_core::reminders::grammar::ParseError;

use crate::i18n;

/// The message for a phrase that did not make a reminder.
#[must_use]
pub fn reminder_error(error: ParseError) -> String {
    let key = match error {
        ParseError::NoTime => "notes.reminderNoTime",
        ParseError::NoText => "notes.reminderNoText",
        ParseError::Past => "notes.reminderPast",
    };
    i18n::tr(key)
}

#[cfg(windows)]
use std::cell::{Cell, RefCell};
#[cfg(windows)]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use vnotch_core::notes::{DEFAULT_FOLDER_ID, Note};

#[cfg(windows)]
use crate::easing::now_ms;
#[cfg(windows)]
use crate::reminders::Reminders;
#[cfg(windows)]
use crate::widgets::input::KeyboardRequest;
#[cfg(windows)]
use buffer::Buffer;
#[cfg(windows)]
use editor::Editor;
#[cfg(windows)]
use store::NotesFile;

/// A rectangle in DIPs: left, top, width, height.
#[cfg(windows)]
type Rect = (f32, f32, f32, f32);

/// How long a deleted note can be brought back.
#[cfg(windows)]
const UNDO_MS: f64 = 6_000.0;
/// How long a message stays in the footer.
#[cfg(windows)]
const NOTICE_MS: f64 = 4_000.0;

/// What a pointer press can land on. Rectangles are recorded by the last paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(windows)]
enum Hit {
    Search,
    NewNote,
    NewFolder,
    FolderField,
    Folder(Option<u64>),
    Note(u64),
    Snooze(u64),
    Done(u64),
    Remind,
    ReminderField,
    Editor,
    Delete,
    Undo,
}

/// Which text the keyboard is typing into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(windows)]
enum Focus {
    None,
    Search,
    NewFolder,
    Reminder,
    Editor,
}

/// A deleted note waiting to be brought back.
#[cfg(windows)]
struct Undo {
    note: Note,
    index: usize,
    until: f64,
}

/// The Notes page and its state.
#[cfg(windows)]
pub struct NotesPage {
    file: RefCell<NotesFile>,
    folder: Cell<Option<u64>>,
    focus: Cell<Focus>,
    search: RefCell<Buffer>,
    new_folder: RefCell<Buffer>,
    reminder: RefCell<Buffer>,
    body: RefCell<Buffer>,
    selected: Cell<Option<u64>>,
    generation: Cell<u64>,
    editor: Editor,
    list_scroll: Cell<f32>,
    body_scroll: Cell<f32>,
    undo: RefCell<Option<Undo>>,
    notice: RefCell<Option<(String, f64)>>,
    hits: RefCell<Vec<(Hit, Rect)>>,
    keyboard: Cell<Option<KeyboardRequest>>,
    /// Pixels per DIP at the last paint, for the editor's pointer mapping.
    scale: Cell<f32>,
}

#[cfg(windows)]
impl Default for NotesPage {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
impl NotesPage {
    /// Opens the notes file. Nothing is focused and no note is selected.
    #[must_use]
    pub fn new() -> Self {
        Self {
            file: RefCell::new(NotesFile::open()),
            folder: Cell::new(None),
            focus: Cell::new(Focus::None),
            search: RefCell::new(Buffer::default()),
            new_folder: RefCell::new(Buffer::default()),
            reminder: RefCell::new(Buffer::default()),
            body: RefCell::new(Buffer::default()),
            selected: Cell::new(None),
            generation: Cell::new(0),
            editor: Editor::default(),
            list_scroll: Cell::new(0.0),
            body_scroll: Cell::new(0.0),
            undo: RefCell::new(None),
            notice: RefCell::new(None),
            hits: RefCell::new(Vec::new()),
            keyboard: Cell::new(None),
            scale: Cell::new(1.0),
        }
    }

    /// Takes the keyboard change the page asked for since the last call.
    #[must_use]
    pub fn take_keyboard(&self) -> Option<KeyboardRequest> {
        self.keyboard.take()
    }

    /// Moves the focus, asking the notch for keyboard input when a field takes it and releasing it when none does.
    fn set_focus(&self, focus: Focus) {
        let before = self.focus.replace(focus);
        if before == Focus::NewFolder && focus != Focus::NewFolder {
            self.new_folder.borrow_mut().clear();
        }
        match (before, focus) {
            (Focus::None, Focus::None) => {}
            (_, Focus::None) => self.keyboard.set(Some(KeyboardRequest::Release)),
            (Focus::None, _) => self.keyboard.set(Some(KeyboardRequest::Acquire)),
            _ => {}
        }
    }

    /// Ends any typing and writes pending changes. Called when the page is left or the notch loses focus.
    pub fn leave(&self) {
        self.set_focus(Focus::None);
        self.new_folder.borrow_mut().clear();
        self.file.borrow_mut().save_if_due(now_ms(), true);
    }

    /// The notch lost focus: the same as leaving the page.
    pub fn focus_lost(&self) {
        self.leave();
    }

    /// Periodic work: writes changes once they have been quiet, and expires the undo and the footer message.
    pub fn tick(&self) {
        let now = now_ms();
        self.file.borrow_mut().save_if_due(now, false);
        if self.undo.borrow().as_ref().is_some_and(|u| u.until <= now) {
            self.undo.borrow_mut().take();
        }
        if self
            .notice
            .borrow()
            .as_ref()
            .is_some_and(|(_, until)| *until <= now)
        {
            self.notice.borrow_mut().take();
        }
    }

    /// Scrolls the list when the wheel turns over it, or the editor over the text.
    pub fn wheel(&self, x: f32, y: f32, detents: f32) -> bool {
        const STEP: f32 = 24.0;
        match self.hit_at(x, y) {
            Some(Hit::Editor) => {
                self.body_scroll
                    .set((self.body_scroll.get() - detents * STEP).max(0.0));
                true
            }
            Some(Hit::Note(_) | Hit::Folder(_)) | None
                if (14.0..292.0).contains(&y) && x < 218.0 =>
            {
                self.list_scroll
                    .set((self.list_scroll.get() - detents * STEP).max(0.0));
                true
            }
            _ => false,
        }
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits
            .borrow()
            .iter()
            .find(|(_, (l, t, w, h))| (*l..l + w).contains(&x) && (*t..t + h).contains(&y))
            .map(|(hit, _)| *hit)
    }

    /// The milliseconds since the Unix epoch, for the notes' change times.
    fn unix_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    fn notify(&self, text: &str) {
        *self.notice.borrow_mut() = Some((text.to_owned(), now_ms() + NOTICE_MS));
    }

    /// Shows the note `id` in the editor and focuses the editor.
    fn select(&self, id: u64) {
        let body = {
            let file = self.file.borrow();
            match file.doc.note(id) {
                Some(note) => note.body.clone(),
                None => return,
            }
        };
        self.selected.set(Some(id));
        self.body.borrow_mut().set_text(&body);
        self.generation.set(self.generation.get() + 1);
        self.body_scroll.set(0.0);
        self.set_focus(Focus::Editor);
    }

    /// Creates an empty note in the folder shown (the default folder for All) and opens it.
    fn new_note(&self) {
        let folder = self.folder.get().unwrap_or(DEFAULT_FOLDER_ID);
        let id = self.file.borrow_mut().doc.add_note(folder, Self::unix_ms());
        self.file.borrow_mut().changed(now_ms());
        self.select(id);
    }

    /// Writes the editor's text into the note it belongs to, and schedules the save.
    fn edited(&self) {
        let Some(id) = self.selected.get() else {
            return;
        };
        let text = self.body.borrow().text().to_owned();
        let mut file = self.file.borrow_mut();
        if file.doc.set_body(id, text, Self::unix_ms()) {
            file.changed(now_ms());
        }
        drop(file);
        self.generation.set(self.generation.get() + 1);
    }

    /// Removes the selected note and keeps it for [`UNDO_MS`].
    fn delete_selected(&self) {
        let Some(id) = self.selected.take() else {
            return;
        };
        let removed = self.file.borrow_mut().doc.remove_note(id);
        let Some((note, index)) = removed else {
            return;
        };
        self.file.borrow_mut().changed(now_ms());
        *self.undo.borrow_mut() = Some(Undo {
            note,
            index,
            until: now_ms() + UNDO_MS,
        });
        self.body.borrow_mut().clear();
        self.generation.set(self.generation.get() + 1);
        self.set_focus(Focus::None);
    }

    /// Brings back the deleted note at its old place and opens it.
    fn undo(&self) {
        let Some(undo) = self.undo.borrow_mut().take() else {
            return;
        };
        let id = undo.note.id;
        self.file
            .borrow_mut()
            .doc
            .restore_note(undo.note, undo.index);
        self.file.borrow_mut().changed(now_ms());
        self.select(id);
    }

    /// Sets the reminder for the phrase in the entry, or explains why it could not.
    fn set_reminder(&self, reminders: &Reminders) {
        let phrase = self.reminder.borrow().text().to_owned();
        if phrase.trim().is_empty() {
            return;
        }
        match reminders.add(&phrase) {
            Ok(due) => {
                self.reminder.borrow_mut().clear();
                self.set_focus(Focus::None);
                self.notify(&crate::i18n::tr_with("notes.reminderSet", &[&due]));
            }
            Err(error) => self.notify(&reminder_error(error)),
        }
    }

    /// Creates the folder typed in the folder field.
    fn add_folder(&self) {
        let name = self.new_folder.borrow().text().to_owned();
        let added = self.file.borrow_mut().doc.add_folder(&name);
        match added {
            Some(id) => {
                self.file.borrow_mut().changed(now_ms());
                self.folder.set(Some(id));
                self.new_folder.borrow_mut().clear();
                self.set_focus(Focus::None);
            }
            None => self.notify(&crate::i18n::tr("notes.folderInvalid")),
        }
    }
}
