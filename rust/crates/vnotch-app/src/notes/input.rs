//! Pointer and keyboard input of the Notes page: which control a press lands on, the editor's caret and drag selection,
//! and the editing keys of the focused field or the editor.

use vnotch_core::notes::MAX_FOLDER_CHARS;
use vnotch_core::reminders::MAX_TEXT_CHARS;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};

use super::buffer::Buffer;
use super::editor;
use super::paint::{BODY_LINE_DIP, BODY_TOP, EDITOR_LEFT, PAD};
use super::{Focus, Hit, NotesPage};
use crate::reminders::Reminders;
use crate::widgets::Shell;
use crate::widgets::input::{Drag, Key};
use crate::window_kit::clipboard;

/// Longest search text in characters.
const MAX_SEARCH_CHARS: usize = 120;
/// Longest note body in characters (the core's cap).
const MAX_BODY_CHARS: usize = vnotch_core::notes::MAX_BODY_CHARS;

/// What the editing keys did to a buffer, when they were editing keys at all.
enum Edit {
    /// Handled; the text changed or not.
    Changed(bool),
    /// Not an editing key; the caller decides.
    Unhandled,
}

/// Whether Shift is held, which turns a caret move into a selection.
fn shift_down() -> bool {
    // SAFETY: a plain query with no pointers; the high bit is set while the key is down.
    unsafe { GetKeyState(i32::from(VK_SHIFT)) < 0 }
}

/// Applies the editing keys every text control shares: typing, deletes, caret moves, select-all and the clipboard.
fn edit(buffer: &mut Buffer, key: Key, multiline: bool, limit: usize) -> Edit {
    let changed = match key {
        Key::Char(c) => buffer.insert(c.encode_utf8(&mut [0; 4]), multiline, limit),
        Key::Backspace => buffer.backspace(),
        Key::Delete => buffer.delete(),
        Key::Cut => cut(buffer),
        Key::Copy => {
            copy(buffer.selected_text());
            false
        }
        Key::SelectAll => {
            buffer.select_all();
            false
        }
        Key::Left | Key::Right | Key::Home | Key::End => {
            move_caret(buffer, key, shift_down());
            false
        }
        Key::Enter | Key::Up | Key::Down | Key::Escape => return Edit::Unhandled,
    };
    Edit::Changed(changed)
}

/// Moves the caret for one of the four caret keys; `select` extends the selection from where it started.
fn move_caret(buffer: &mut Buffer, key: Key, select: bool) {
    match key {
        Key::Left => buffer.left(select),
        Key::Right => buffer.right(select),
        Key::Home => buffer.home(select),
        _ => buffer.end(select),
    }
}

/// Removes the selection and copies it. Returns whether anything was removed.
fn cut(buffer: &mut Buffer) -> bool {
    buffer.cut().is_some_and(|taken| {
        copy(&taken);
        true
    })
}

/// Puts `text` on the clipboard; an empty selection leaves the clipboard alone.
fn copy(text: &str) {
    if !text.is_empty() {
        let _ = clipboard::set_text(text);
    }
}

impl NotesPage {
    /// A press at `(x, y)` in DIPs from the notch's top-left. Returns whether a control took it.
    #[must_use]
    pub fn press(&self, x: f32, y: f32, reminders: &Reminders) -> bool {
        let Some(hit) = self.hit_at(x, y) else {
            self.set_focus(Focus::None);
            return false;
        };
        match hit {
            Hit::Search => self.set_focus(Focus::Search),
            Hit::NewFolder | Hit::FolderField => self.set_focus(Focus::NewFolder),
            Hit::Remind if self.focus.get() == Focus::Reminder => self.set_reminder(reminders),
            Hit::Remind | Hit::ReminderField => self.set_focus(Focus::Reminder),
            Hit::NewNote => self.new_note(),
            Hit::Folder(id) => {
                self.set_focus(Focus::None);
                self.folder.set(id);
            }
            Hit::Note(id) => self.select(id),
            Hit::Snooze(id) => {
                self.set_focus(Focus::None);
                reminders.snooze(id, crate::local_time::now_unix_sec());
            }
            Hit::Done(id) => reminders.finish(id),
            Hit::Editor => self.place_caret(x, y, false),
            Hit::Delete => self.delete_selected(),
            Hit::Undo => self.undo(),
        }
        true
    }

    /// Starts a drag that selects text when the press lands in the editor of a selected note. Returns whether the
    /// press started one; a release without movement is then a plain click, which [`Self::press`] handles.
    #[must_use]
    pub fn begin_drag(&self, x: f32, y: f32) -> bool {
        if self.selected.get().is_none() || self.hit_at(x, y) != Some(Hit::Editor) {
            return false;
        }
        self.place_caret(x, y, false);
        true
    }

    /// Extends the editor's selection to the point `(x, y)` during a drag.
    pub fn drag_to(&self, x: f32, y: f32) {
        self.place_caret(x, y, true);
    }

    /// Delivers a key to the control that holds the keyboard. Returns whether it was taken.
    #[must_use]
    pub fn key(&self, key: Key, reminders: &Reminders) -> bool {
        match self.focus.get() {
            Focus::None => false,
            _ if key == Key::Escape => {
                self.set_focus(Focus::None);
                true
            }
            Focus::Editor => self.editor_key(key),
            Focus::Search | Focus::NewFolder | Focus::Reminder => self.field_key(key, reminders),
        }
    }

    /// Moves the editor's caret to the point `(x, y)` in DIPs, extending the selection when `select` is set.
    fn place_caret(&self, x: f32, y: f32, select: bool) {
        if self.selected.get().is_none() {
            return;
        }
        let (px, py) = self.editor_point(x, y);
        let Some(layout) = self.editor.kept() else {
            return;
        };
        let Some(units) = editor::position_at(&layout, px, py) else {
            return;
        };
        let index = self.body.borrow().index_of_utf16(units);
        self.body.borrow_mut().move_caret(index, select);
        self.set_focus(Focus::Editor);
    }

    /// A DIP point as a layout pixel point: the text's top-left, shifted by the editor's scroll.
    fn editor_point(&self, x: f32, y: f32) -> (f32, f32) {
        let s = self.scale.get();
        (
            (x - EDITOR_LEFT - PAD) * s,
            (y - BODY_TOP) * s + self.body_scroll.get() * s,
        )
    }

    /// Editing keys of the note body, including the caret's moves between wrapped lines.
    fn editor_key(&self, key: Key) -> bool {
        match key {
            Key::Up => self.vertical_move(-0.5, shift_down()),
            Key::Down => self.vertical_move(1.5, shift_down()),
            Key::Enter => {
                let changed = self.body.borrow_mut().insert("\n", true, MAX_BODY_CHARS);
                self.after_body_edit(changed);
            }
            _ => {
                let outcome = edit(&mut self.body.borrow_mut(), key, true, MAX_BODY_CHARS);
                match outcome {
                    Edit::Changed(changed) => self.after_body_edit(changed),
                    Edit::Unhandled => return false,
                }
            }
        }
        true
    }

    fn after_body_edit(&self, changed: bool) {
        if changed {
            self.edited();
        }
    }

    /// Moves the caret to the visual line `lines` line-heights from its own line's top (`-0.5` is the middle of the
    /// line above, `1.5` the middle of the line below), keeping its horizontal place.
    fn vertical_move(&self, lines: f32, select: bool) {
        let Some(layout) = self.editor.kept() else {
            return;
        };
        let line = BODY_LINE_DIP * self.scale.get();
        let caret = self.body.borrow().caret_utf16();
        let Some((x, top)) = editor::caret_at(&layout, caret) else {
            return;
        };
        let Some(units) = editor::position_at(&layout, x, top + lines * line) else {
            return;
        };
        let index = self.body.borrow().index_of_utf16(units);
        self.body.borrow_mut().move_caret(index, select);
    }

    /// Editing keys of a one-line field; Enter submits the folder or the reminder it belongs to.
    fn field_key(&self, key: Key, reminders: &Reminders) -> bool {
        let focus = self.focus.get();
        if key == Key::Enter {
            match focus {
                Focus::NewFolder => self.add_folder(),
                Focus::Reminder => self.set_reminder(reminders),
                _ => {}
            }
            return true;
        }
        let (field, limit) = match focus {
            Focus::NewFolder => (&self.new_folder, MAX_FOLDER_CHARS),
            Focus::Reminder => (&self.reminder, MAX_TEXT_CHARS),
            _ => (&self.search, MAX_SEARCH_CHARS),
        };
        let outcome = edit(&mut field.borrow_mut(), key, false, limit);
        matches!(outcome, Edit::Changed(_))
    }
}

/// A drag that selects text in the editor: the press has placed the caret, and each move extends the selection.
pub struct EditorDrag;

impl Drag for EditorDrag {
    fn update(&mut self, shell: &Shell, x: f32, y: f32) -> bool {
        shell.notes.drag_to(x, y);
        true
    }
}
