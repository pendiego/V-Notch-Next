//! The Notes page on Slint: folders, notes with search, the editor and the reminder entry (`ui/notch/pages/notes.slint`).
//!
//! The text fields are Slint `TextInput`s, so the caret, the selection, the mouse, the clipboard shortcuts and the IME are
//! Slint's. Rust keeps what the old page kept: the notes document and its debounced file ([`NotesFile`]), the character
//! limits and the dropped control characters ([`Buffer::insert`], applied to what each edit inserted), the focus, the
//! list's scroll, the undo of a delete and the footer message. Every callback reads the field's text from the bridge,
//! constrains it, and writes it back only when it changed.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use vnotch_core::notes::{
    DEFAULT_FOLDER_ID, MAX_BODY_CHARS, MAX_FOLDER_CHARS, Note, preview, title,
};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::reminders::MAX_TEXT_CHARS;

use super::{FitHeight, NotchPage, PageCx};
use crate::draw::{month_abbreviation, weekday_abbreviation};
use crate::easing::now_ms;
use crate::i18n;
use crate::local_time::{local_parts, short_time};
use crate::notch_ui::bridge::{FrameRequest, Wake};
use crate::notes::buffer::Buffer;
use crate::notes::reminder_error;
use crate::notes::store::NotesFile;
use crate::reminders::Reminders;
use crate::slint_ui::generated::{NotchWindow, NotesBridge, NotesChip, NotesNote, NotesReminder};

/// Longest search text in characters.
const MAX_SEARCH_CHARS: usize = 120;
/// How long a deleted note can be brought back.
const UNDO_MS: f64 = 6_000.0;
/// How long a message stays in the footer.
const NOTICE_MS: f64 = 4_000.0;
/// DIPs the list scrolls per wheel detent.
const WHEEL_STEP: f32 = 24.0;
/// Most reminders listed above the notes, so that a crowded list still leaves room for the notes.
const MAX_REMINDER_ROWS: usize = 2;
/// How often the reminders' due texts are refreshed while any is listed.
const REMINDER_REFRESH: Duration = Duration::from_secs(1);

/// Which text the keyboard is typing into; the numbers are `NotesBridge.focus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    None,
    Search,
    NewFolder,
    Reminder,
    Editor,
}

impl Focus {
    const fn index(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Search => 1,
            Self::NewFolder => 2,
            Self::Reminder => 3,
            Self::Editor => 4,
        }
    }

    const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Search,
            2 => Self::NewFolder,
            3 => Self::Reminder,
            4 => Self::Editor,
            _ => Self::None,
        }
    }
}

/// A deleted note waiting to be brought back.
struct Undo {
    note: Note,
    index: usize,
    until: f64,
}

/// How a note's last change is shown in its row.
#[derive(Debug, PartialEq, Eq)]
enum Stamp {
    Now,
    Time,
    Weekday,
    Date,
}

/// The stamp for a change `age_secs` ago that happened `day_gap` calendar days before today.
const fn stamp(age_secs: i64, day_gap: i64) -> Stamp {
    if age_secs < 60 {
        Stamp::Now
    } else if day_gap <= 0 {
        Stamp::Time
    } else if day_gap <= 6 {
        Stamp::Weekday
    } else {
        Stamp::Date
    }
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn day_number(year: u16, month: u16, day: u16) -> i64 {
    let (y, m, d) = (i64::from(year), i64::from(month), i64::from(day));
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The stamp text of a note changed at `updated_ms`, seen at `now_ms`; empty when the local time is unavailable.
fn row_time(updated_ms: i64, now_ms: i64) -> String {
    let (then, now) = (updated_ms / 1000, now_ms / 1000);
    let (Some(t), Some(n)) = (local_parts(then), local_parts(now)) else {
        return String::new();
    };
    let gap = day_number(n.wYear, n.wMonth, n.wDay) - day_number(t.wYear, t.wMonth, t.wDay);
    let culture = i18n::culture();
    match stamp(now - then, gap) {
        Stamp::Now => i18n::tr("notes.now"),
        Stamp::Time => short_time(then, &culture),
        Stamp::Weekday => weekday_abbreviation(&culture, i32::from(t.wDayOfWeek)),
        Stamp::Date => format!(
            "{} {}",
            t.wDay,
            month_abbreviation(&culture, i32::from(t.wMonth))
        ),
    }
}

/// What a field accepts: newlines only in the editor, and at most `limit` characters.
#[derive(Clone, Copy)]
struct Rules {
    multiline: bool,
    limit: usize,
}

impl Rules {
    const SEARCH: Self = Self::line(MAX_SEARCH_CHARS);
    const FOLDER: Self = Self::line(MAX_FOLDER_CHARS);
    const REMINDER: Self = Self::line(MAX_TEXT_CHARS);
    const BODY: Self = Self {
        multiline: true,
        limit: MAX_BODY_CHARS,
    };

    const fn line(limit: usize) -> Self {
        Self {
            multiline: false,
            limit,
        }
    }
}

/// One text field's text on the Rust side and what Slint was last told.
#[derive(Default)]
struct Field {
    /// The accepted text.
    text: String,
    /// The text the Slint field holds, as far as Rust knows.
    pushed: String,
    /// A caret (byte offset) Rust wants the field to take with its next push.
    caret: Option<usize>,
    /// Counts the pushes, so Slint moves its caret when Rust pushes one.
    rev: i32,
}

impl Field {
    /// The user edited the field: `typed` is what it holds now with the caret at `caret`. Applies the limits to what
    /// was inserted. Returns whether the accepted text changed.
    fn typed(&mut self, typed: &str, caret: usize, rules: Rules) -> bool {
        let (text, at) = constrain(&self.text, typed, caret, rules);
        typed.clone_into(&mut self.pushed);
        if text != typed {
            self.caret = Some(at);
        }
        let changed = text != self.text;
        self.text = text;
        changed
    }

    /// Replaces the text; the caret goes to its end.
    fn set(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        self.caret = Some(text.len());
    }

    /// What to push to the field, if it differs from what it holds: the text, the caret as a byte offset, and the push
    /// counter.
    fn plan(&mut self) -> Option<(String, i32, i32)> {
        if self.text == self.pushed && self.caret.is_none() {
            return None;
        }
        self.pushed.clone_from(&self.text);
        let caret = self.caret.take().unwrap_or(self.text.len());
        self.rev = self.rev.wrapping_add(1);
        Some((
            self.text.clone(),
            i32::try_from(caret).unwrap_or(i32::MAX),
            self.rev,
        ))
    }
}

/// The text after an edit from `old` to `new` with the caret at `caret` in `new`: what the edit inserted is cut the way
/// [`Buffer::insert`] cuts it (control characters dropped, newlines only when `multiline`, nothing past `limit`
/// characters). Returns the text and the caret.
fn constrain(old: &str, new: &str, caret: usize, rules: Rules) -> (String, usize) {
    // The inserted run lies between the longest common prefix (up to the caret) and the longest common suffix.
    let mut prefix = 0;
    for ((i, a), b) in old.char_indices().zip(new.chars()) {
        if a != b || i + a.len_utf8() > caret {
            break;
        }
        prefix = i + a.len_utf8();
    }
    let mut suffix = 0;
    for (a, b) in old[prefix..].chars().rev().zip(new[prefix..].chars().rev()) {
        if a != b {
            break;
        }
        suffix += a.len_utf8();
    }
    let inserted = &new[prefix..new.len() - suffix];
    let mut kept = Buffer::default();
    kept.set_text(&format!("{}{}", &old[..prefix], &old[old.len() - suffix..]));
    kept.move_caret(prefix, false);
    kept.insert(inserted, rules.multiline, rules.limit);
    if kept.text() == new {
        return (new.to_owned(), caret.min(new.len()));
    }
    (kept.text().to_owned(), kept.caret())
}

/// The translated labels the page shows.
#[derive(Clone, PartialEq, Eq)]
struct Labels(Vec<String>);

impl Labels {
    fn now() -> Self {
        let keys = [
            "notes.search",
            "notes.folderName",
            "notes.reminderHint",
            "notes.bodyHint",
            "notes.noSelection",
            "notes.empty",
            "notes.reminders",
            "notes.untitled",
            "notes.done",
            "notes.snooze",
            "notes.remind",
            "notes.set",
            "notes.deleted",
            "notes.undo",
            "notes.delete",
        ];
        Self(keys.iter().map(|k| i18n::tr(k)).collect())
    }
}

/// Everything the page shows apart from the field texts; pushed to Slint only when it changed.
#[derive(Clone, PartialEq)]
struct View {
    focus: i32,
    has_note: bool,
    has_undo: bool,
    notice: String,
    list_scroll: u32,
    /// The first line of the open note.
    note_title: String,
    chips: Vec<(String, bool)>,
    notes: Vec<NoteRow>,
    reminders: Vec<(String, bool)>,
    labels: Labels,
}

/// One row of the note list.
#[derive(Clone, PartialEq, Eq)]
struct NoteRow {
    title: String,
    preview: String,
    /// The last change as a short stamp.
    time: String,
    selected: bool,
}

/// What one sync pushes, built under the model's borrow and applied after it is released.
struct Plan {
    view: Option<View>,
    texts: [Option<(String, i32, i32)>; 4],
    reset_scroll: bool,
    wake: Wake,
}

/// The page's state.
struct Model {
    file: NotesFile,
    /// Shared with the overlay, which shows a due reminder as a banner.
    reminders: Rc<Reminders>,
    folder: Option<u64>,
    focus: Focus,
    search: Field,
    new_folder: Field,
    reminder: Field,
    body: Field,
    selected: Option<u64>,
    list_scroll: f32,
    reset_scroll: bool,
    undo: Option<Undo>,
    notice: Option<(String, f64)>,
    /// The ids behind the rows last pushed: chips, notes and reminders, so a click's index finds its row.
    chip_ids: Vec<Option<u64>>,
    note_ids: Vec<u64>,
    reminder_ids: Vec<u64>,
    shown: Option<View>,
}

impl Model {
    fn open() -> Self {
        Self {
            file: NotesFile::open(),
            reminders: Rc::new(Reminders::open()),
            folder: None,
            focus: Focus::None,
            search: Field::default(),
            new_folder: Field::default(),
            reminder: Field::default(),
            body: Field::default(),
            selected: None,
            list_scroll: 0.0,
            reset_scroll: false,
            undo: None,
            notice: None,
            chip_ids: Vec::new(),
            note_ids: Vec::new(),
            reminder_ids: Vec::new(),
            shown: None,
        }
    }

    /// Moves the focus; leaving the new-folder field empties it.
    fn set_focus(&mut self, focus: Focus) {
        let before = std::mem::replace(&mut self.focus, focus);
        if before == Focus::NewFolder && focus != Focus::NewFolder {
            self.new_folder.set("");
        }
    }

    /// Ends any typing and writes pending changes. The page was left or the notch collapsed.
    fn leave(&mut self) {
        self.set_focus(Focus::None);
        self.new_folder.set("");
        self.file.save_if_due(now_ms(), true);
    }

    fn unix_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    fn notify(&mut self, text: &str) {
        self.notice = Some((text.to_owned(), now_ms() + NOTICE_MS));
    }

    /// Shows the note `id` in the editor and focuses the editor.
    fn select(&mut self, id: u64) {
        let Some(body) = self.file.doc.note(id).map(|n| n.body.clone()) else {
            return;
        };
        self.selected = Some(id);
        self.body.set(&body);
        self.reset_scroll = true;
        self.set_focus(Focus::Editor);
    }

    /// Creates an empty note in the folder shown (the default folder for All) and opens it.
    fn new_note(&mut self) {
        let folder = self.folder.unwrap_or(DEFAULT_FOLDER_ID);
        let id = self.file.doc.add_note(folder, Self::unix_ms());
        self.file.changed(now_ms());
        self.select(id);
    }

    /// The body field changed: writes the note it belongs to and schedules the save.
    fn body_typed(&mut self, typed: &str, caret: usize) {
        if !self.body.typed(typed, caret, Rules::BODY) {
            return;
        }
        let Some(id) = self.selected else {
            return;
        };
        let text = self.body.text.clone();
        if self.file.doc.set_body(id, text, Self::unix_ms()) {
            self.file.changed(now_ms());
        }
    }

    /// Removes the selected note and keeps it for [`UNDO_MS`].
    fn delete_selected(&mut self) {
        let Some(id) = self.selected.take() else {
            return;
        };
        let Some((note, index)) = self.file.doc.remove_note(id) else {
            return;
        };
        self.file.changed(now_ms());
        self.undo = Some(Undo {
            note,
            index,
            until: now_ms() + UNDO_MS,
        });
        self.body.set("");
        self.set_focus(Focus::None);
    }

    /// Brings back the deleted note at its old place and opens it.
    fn undo(&mut self) {
        let Some(undo) = self.undo.take() else {
            return;
        };
        let id = undo.note.id;
        self.file.doc.restore_note(undo.note, undo.index);
        self.file.changed(now_ms());
        self.select(id);
    }

    /// Sets the reminder for the phrase in the entry, or explains why it could not.
    fn set_reminder(&mut self) {
        let phrase = self.reminder.text.clone();
        if phrase.trim().is_empty() {
            return;
        }
        match self.reminders.add(&phrase) {
            Ok(due) => {
                self.reminder.set("");
                self.set_focus(Focus::None);
                self.notify(&i18n::tr_with("notes.reminderSet", &[&due]));
            }
            Err(error) => self.notify(&reminder_error(error)),
        }
    }

    /// Creates the folder typed in the folder field.
    fn add_folder(&mut self) {
        let name = self.new_folder.text.clone();
        match self.file.doc.add_folder(&name) {
            Some(id) => {
                self.file.changed(now_ms());
                self.folder = Some(id);
                self.new_folder.set("");
                self.set_focus(Focus::None);
            }
            None => self.notify(&i18n::tr("notes.folderInvalid")),
        }
    }

    /// Scrolls the list by `detents` wheel detents (positive up).
    fn list_wheel(&mut self, detents: f32, max: f32) {
        self.list_scroll = (self.list_scroll - detents * WHEEL_STEP).clamp(0.0, max.max(0.0));
    }

    /// A click on the chip row `index` selects that folder and ends any typing.
    fn folder_clicked(&mut self, index: usize) {
        if let Some(id) = self.chip_ids.get(index).copied() {
            self.set_focus(Focus::None);
            self.folder = id;
        }
    }

    /// Periodic work: writes changes once they have been quiet, and expires the undo and the footer message.
    fn tick(&mut self, now: f64) {
        self.file.save_if_due(now, false);
        if self.undo.as_ref().is_some_and(|u| u.until <= now) {
            self.undo = None;
        }
        if self.notice.as_ref().is_some_and(|(_, until)| *until <= now) {
            self.notice = None;
        }
    }

    /// The soonest of the save, the undo and the footer message coming due.
    fn wake(&self, now: f64, reminders: bool) -> Wake {
        let due = [
            self.file.next_save_in(now),
            self.undo.as_ref().map(|u| u.until - now),
            self.notice.as_ref().map(|(_, until)| until - now),
        ]
        .into_iter()
        .flatten()
        .fold(f64::INFINITY, f64::min);
        let timed = if due.is_finite() {
            Wake::After(Duration::from_secs_f64(due.max(1.0) / 1000.0))
        } else {
            Wake::Idle
        };
        if reminders {
            timed.min(Wake::After(REMINDER_REFRESH))
        } else {
            timed
        }
    }

    /// The folder chips, the listed notes and the reminder rows; records the ids behind them for clicks.
    #[allow(
        clippy::type_complexity,
        clippy::too_many_lines,
        reason = "three plain row lists built together from one borrow of the document"
    )]
    fn rows(&mut self) -> (Vec<(String, bool)>, Vec<NoteRow>, Vec<(String, bool)>) {
        let file = &self.file;
        let mut chips = vec![(None, i18n::tr("notes.allFolders"))];
        chips.extend(
            file.doc
                .folders
                .iter()
                .map(|f| (Some(f.id), f.name.clone())),
        );
        let listing = file.doc.listing(self.folder, &self.search.text);
        let reminders = self.reminders.rows();
        self.chip_ids = chips.iter().map(|(id, _)| *id).collect();
        self.note_ids = listing.iter().map(|n| n.id).collect();
        self.reminder_ids = reminders
            .iter()
            .take(MAX_REMINDER_ROWS)
            .map(|r| r.id)
            .collect();
        let chips = chips
            .into_iter()
            .map(|(id, label)| (label, self.folder == id))
            .collect();
        let notes = listing
            .iter()
            .map(|n| NoteRow {
                title: title(&n.body).to_owned(),
                preview: preview(&n.body).to_owned(),
                time: row_time(n.updated_ms, Self::unix_ms()),
                selected: self.selected == Some(n.id),
            })
            .collect();
        let reminders = reminders
            .iter()
            .take(MAX_REMINDER_ROWS)
            .map(|r| (format!("{}  {}", r.due, r.text), r.fired))
            .collect();
        (chips, notes, reminders)
    }

    fn view(&mut self) -> View {
        let (chips, notes, reminders) = self.rows();
        View {
            focus: self.focus.index(),
            has_note: self.selected.is_some(),
            has_undo: self.undo.is_some(),
            notice: self
                .notice
                .as_ref()
                .map_or_else(String::new, |(t, _)| t.clone()),
            list_scroll: self.list_scroll.to_bits(),
            note_title: self
                .selected
                .map_or_else(String::new, |_| title(&self.body.text).to_owned()),
            chips,
            notes,
            reminders,
            labels: Labels::now(),
        }
    }

    fn plan(&mut self) -> Plan {
        let now = now_ms();
        self.tick(now);
        let view = self.view();
        let listed = !view.reminders.is_empty();
        let changed = self.shown.as_ref() != Some(&view);
        if changed {
            self.shown = Some(view.clone());
        }
        Plan {
            view: changed.then_some(view),
            texts: [
                self.search.plan(),
                self.new_folder.plan(),
                self.reminder.plan(),
                self.body.plan(),
            ],
            reset_scroll: std::mem::take(&mut self.reset_scroll),
            wake: self.wake(now, listed),
        }
    }
}

/// Hands a Slint callback the model, the bridge and the frame request.
#[derive(Clone)]
struct Link {
    model: Rc<RefCell<Model>>,
    ui: slint::Weak<NotchWindow>,
    frames: FrameRequest,
}

impl Link {
    /// Runs `f` on the model with the bridge, then asks for a tick to push what it changed.
    fn run(&self, f: impl FnOnce(&mut Model, &NotesBridge<'_>)) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Ok(mut model) = self.model.try_borrow_mut() {
            f(&mut model, &ui.global::<NotesBridge<'_>>());
        }
        self.frames.request();
    }
}

/// The Notes page.
pub(crate) struct Notes {
    model: Rc<RefCell<Model>>,
    fit: FitHeight,
}

impl Default for Notes {
    fn default() -> Self {
        Self {
            model: Rc::new(RefCell::new(Model::open())),
            fit: FitHeight::new(324.0),
        }
    }
}

/// A field's text and caret as the bridge holds them.
fn caret(raw: i32) -> usize {
    usize::try_from(raw).unwrap_or(0)
}

impl NotchPage for Notes {
    fn id(&self) -> &'static str {
        "notes"
    }

    fn view(&self) -> NotchView {
        NotchView::Notes
    }

    fn size(&self, island: bool) -> (f64, f64) {
        let (width, _) = crate::widgets::notch_chrome::page_size(NotchView::Notes, island);
        (width, self.fit.get())
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one line per bridge callback; splitting them would only add indirection"
    )]
    fn bind(&mut self, cx: &PageCx<'_>) {
        // The overlay's banner shows a due reminder from this page's store; a snapshot must not mark one shown.
        if !cx.ui.get_snapshot() {
            let reminders = Rc::clone(&self.model.borrow().reminders);
            crate::notch_ui::overlay::set_reminder_source(move |now| reminders.poll_next(now));
        }
        let link = Link {
            model: Rc::clone(&self.model),
            ui: cx.ui.as_weak(),
            frames: cx.frames.clone(),
        };
        let b = cx.ui.global::<NotesBridge<'_>>();
        let l = link.clone();
        b.on_search_edited(move || {
            l.run(|m, b| {
                m.search.typed(
                    b.get_search().as_str(),
                    caret(b.get_search_caret()),
                    Rules::SEARCH,
                );
            });
        });
        let l = link.clone();
        b.on_folder_edited(move || {
            l.run(|m, b| {
                m.new_folder.typed(
                    b.get_folder_name().as_str(),
                    caret(b.get_folder_caret()),
                    Rules::FOLDER,
                );
            });
        });
        let l = link.clone();
        b.on_reminder_edited(move || {
            l.run(|m, b| {
                m.reminder.typed(
                    b.get_reminder().as_str(),
                    caret(b.get_reminder_caret()),
                    Rules::REMINDER,
                );
            });
        });
        let l = link.clone();
        b.on_body_edited(move || {
            l.run(|m, b| m.body_typed(b.get_body().as_str(), caret(b.get_body_caret())));
        });
        let l = link.clone();
        b.on_folder_accepted(move || l.run(|m, _| m.add_folder()));
        let l = link.clone();
        b.on_reminder_accepted(move || l.run(|m, _| m.set_reminder()));
        let l = link.clone();
        b.on_focus_gained(move |k| l.run(|m, _| m.set_focus(Focus::from_index(k))));
        let l = link.clone();
        b.on_focus_lost(move |k| {
            l.run(|m, _| {
                if m.focus == Focus::from_index(k) {
                    m.set_focus(Focus::None);
                }
            });
        });
        let l = link.clone();
        b.on_escape(move || l.run(|m, _| m.set_focus(Focus::None)));
        let l = link.clone();
        b.on_new_note(move || l.run(|m, _| m.new_note()));
        let l = link.clone();
        b.on_new_folder(move || l.run(|m, _| m.set_focus(Focus::NewFolder)));
        let l = link.clone();
        b.on_folder_clicked(move |i| l.run(|m, _| m.folder_clicked(caret(i))));
        let l = link.clone();
        b.on_note_clicked(move |i| {
            l.run(|m, _| {
                if let Some(id) = m.note_ids.get(caret(i)).copied() {
                    m.select(id);
                }
            });
        });
        let l = link.clone();
        b.on_remind_clicked(move || {
            l.run(|m, _| {
                if m.focus == Focus::Reminder {
                    m.set_reminder();
                } else {
                    m.set_focus(Focus::Reminder);
                }
            });
        });
        let l = link.clone();
        b.on_reminder_done(move |i| {
            l.run(|m, _| {
                if let Some(id) = m.reminder_ids.get(caret(i)).copied() {
                    m.reminders.finish(id);
                }
            });
        });
        let l = link.clone();
        b.on_reminder_snooze(move |i| {
            l.run(|m, _| {
                if let Some(id) = m.reminder_ids.get(caret(i)).copied() {
                    m.set_focus(Focus::None);
                    m.reminders.snooze(id, crate::local_time::now_unix_sec());
                }
            });
        });
        let l = link.clone();
        b.on_delete_clicked(move || l.run(|m, _| m.delete_selected()));
        let l = link.clone();
        b.on_undo_clicked(move || l.run(|m, _| m.undo()));
        b.on_list_wheel(move |d, max| link.run(|m, _| m.list_wheel(d, max)));
    }

    fn sync(&mut self, cx: &PageCx<'_>, _now: Instant) -> Wake {
        let plan = self.model.borrow_mut().plan();
        let b = cx.ui.global::<NotesBridge<'_>>();
        if let Some(v) = &plan.view {
            push_view(&b, v);
        }
        let [search, folder, reminder, body] = &plan.texts;
        if let Some((text, at, rev)) = search {
            b.set_search(text.as_str().into());
            b.set_search_caret(*at);
            b.set_search_anchor(*at);
            b.set_search_rev(*rev);
        }
        if let Some((text, at, rev)) = folder {
            b.set_folder_name(text.as_str().into());
            b.set_folder_caret(*at);
            b.set_folder_anchor(*at);
            b.set_folder_rev(*rev);
        }
        if let Some((text, at, rev)) = reminder {
            b.set_reminder(text.as_str().into());
            b.set_reminder_caret(*at);
            b.set_reminder_anchor(*at);
            b.set_reminder_rev(*rev);
        }
        if let Some((text, at, rev)) = body {
            b.set_body(text.as_str().into());
            b.set_body_caret(*at);
            b.set_body_anchor(*at);
            b.set_body_rev(*rev);
        }
        if plan.reset_scroll {
            b.set_body_scroll(0.0);
        }
        self.fit.want(f64::from(b.get_page_height()));
        plan.wake
    }

    fn wants_keys(&self) -> bool {
        self.model
            .try_borrow()
            .is_ok_and(|m| m.focus != Focus::None)
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        self.fit.release();
        if !shown {
            self.model.borrow_mut().leave();
        }
    }
}

/// Pushes the page's view to the bridge.
fn push_view(b: &NotesBridge<'_>, v: &View) {
    b.set_focus(v.focus);
    b.set_has_note(v.has_note);
    b.set_has_undo(v.has_undo);
    b.set_notice(v.notice.as_str().into());
    b.set_note_title(v.note_title.as_str().into());
    b.set_list_scroll(f32::from_bits(v.list_scroll));
    push_lists(b, v);
    push_labels(b, &v.labels);
}

/// Pushes the folder chips, the note list and the reminder rows.
fn push_lists(b: &NotesBridge<'_>, v: &View) {
    b.set_chips(ModelRc::new(VecModel::from(
        v.chips
            .iter()
            .map(|(label, selected)| NotesChip {
                label: label.as_str().into(),
                selected: *selected,
            })
            .collect::<Vec<_>>(),
    )));
    b.set_notes(ModelRc::new(VecModel::from(
        v.notes
            .iter()
            .map(|row| NotesNote {
                title: row.title.as_str().into(),
                preview: row.preview.as_str().into(),
                time: row.time.as_str().into(),
                selected: row.selected,
            })
            .collect::<Vec<_>>(),
    )));
    b.set_reminders(ModelRc::new(VecModel::from(
        v.reminders
            .iter()
            .map(|(label, fired)| NotesReminder {
                label: label.as_str().into(),
                fired: *fired,
            })
            .collect::<Vec<_>>(),
    )));
}

/// Pushes the translated labels.
fn push_labels(b: &NotesBridge<'_>, labels: &Labels) {
    let t = |i: usize| -> SharedString {
        labels
            .0
            .get(i)
            .map_or_else(SharedString::new, |s| s.as_str().into())
    };
    b.set_t_search(t(0));
    b.set_t_folder_name(t(1));
    b.set_t_reminder_hint(t(2));
    b.set_t_body_hint(t(3));
    b.set_t_no_selection(t(4));
    b.set_t_empty(t(5));
    b.set_t_reminders(t(6));
    b.set_t_untitled(t(7));
    b.set_t_done(t(8));
    b.set_t_snooze(t(9));
    b.set_t_remind(t(10));
    b.set_t_set(t(11));
    b.set_t_deleted(t(12));
    b.set_t_undo(t(13));
    b.set_t_delete(t(14));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_inserts_and_keeps_the_text_the_user_sees() {
        let (text, at) = constrain("ac", "abc", 2, Rules::line(10));
        assert_eq!((text.as_str(), at), ("abc", 2));
    }

    #[test]
    fn typing_at_the_limit_drops_the_new_character() {
        let (text, at) = constrain("abc", "abXc", 3, Rules::line(3));
        assert_eq!((text.as_str(), at), ("abc", 2));
    }

    #[test]
    fn a_paste_is_cut_at_the_limit() {
        let (text, at) = constrain("", "xyz", 3, Rules::line(2));
        assert_eq!((text.as_str(), at), ("xy", 2));
    }

    #[test]
    fn replacing_a_selection_frees_room_for_the_new_text() {
        let (text, _) = constrain("abcd", "aXd", 2, Rules::line(4));
        assert_eq!(text, "aXd");
    }

    #[test]
    fn control_characters_are_dropped_and_newlines_only_in_the_editor() {
        assert_eq!(constrain("ab", "a\tb", 2, Rules::line(10)).0, "ab");
        assert_eq!(constrain("ab", "a\nb", 2, Rules::line(10)).0, "ab");
        assert_eq!(
            constrain(
                "ab",
                "a\nb",
                2,
                Rules {
                    multiline: true,
                    limit: 10
                }
            )
            .0,
            "a\nb"
        );
    }

    #[test]
    fn deleting_never_adds_text_back() {
        assert_eq!(constrain("abc", "ac", 1, Rules::line(1)).0, "ac");
    }

    #[test]
    fn multibyte_text_is_cut_on_character_boundaries() {
        let (text, at) = constrain("é", "éaé", 3, Rules::line(2));
        assert_eq!((text.as_str(), at), ("éa", 3));
    }

    #[test]
    fn a_constrained_field_asks_for_the_text_and_caret_back() {
        let mut f = Field::default();
        f.typed("ab", 2, Rules::line(1));
        assert_eq!(f.plan(), Some(("a".to_owned(), 1, 1)));
        assert_eq!(f.plan(), None);
        f.typed("ab", 2, Rules::line(5));
        assert_eq!(f.plan(), None, "an accepted edit is not pushed back");
    }

    #[test]
    fn set_text_puts_the_caret_at_the_end() {
        let mut f = Field::default();
        f.set("héllo");
        assert_eq!(f.plan(), Some(("héllo".to_owned(), 6, 1)));
    }

    #[test]
    fn a_row_stamp_follows_age_and_calendar_days() {
        assert_eq!(stamp(30, 0), Stamp::Now);
        assert_eq!(stamp(-5, 0), Stamp::Now);
        assert_eq!(stamp(3_600, 0), Stamp::Time);
        assert_eq!(stamp(3 * 86_400, 3), Stamp::Weekday);
        assert_eq!(stamp(20 * 86_400, 20), Stamp::Date);
        // 23:50 yesterday is not "today" even though it is only minutes old.
        assert_eq!(stamp(600, 1), Stamp::Weekday);
    }

    #[test]
    fn calendar_days_are_counted_across_month_and_year_ends() {
        assert_eq!(day_number(1970, 1, 1), 0);
        assert_eq!(day_number(2024, 3, 1) - day_number(2024, 2, 28), 2);
        assert_eq!(day_number(2027, 1, 1) - day_number(2026, 12, 31), 1);
    }

    #[test]
    fn the_page_fits_its_list_and_opens_a_note_at_full_height() {
        use super::super::test::with_window;
        use super::super::{NotchPage, PageCx};
        use crate::notch_ui::bridge::FrameRequest;

        with_window(|ui| {
            let frames = FrameRequest::new(|| {});
            let cx = PageCx { ui, frames: &frames };
            let mut page = Notes::default();
            page.model.borrow_mut().file.doc = vnotch_core::notes::NotesDoc::default();
            page.sync(&cx, Instant::now());
            assert_eq!(page.size(false).1, 204.0);
            let id = {
                let mut m = page.model.borrow_mut();
                let mut id = 0;
                for i in 0..4 {
                    id = m.file.doc.add_note(DEFAULT_FOLDER_ID, i);
                }
                id
            };
            page.sync(&cx, Instant::now());
            assert_eq!(page.size(false).1, 302.0);
            page.model.borrow_mut().select(id);
            page.sync(&cx, Instant::now());
            assert_eq!(page.size(false).1, 324.0);
        });
    }

    #[test]
    fn list_wheel_stops_at_the_maximum_scroll() {
        let mut m = Model::open();
        m.list_scroll = 0.0;
        m.list_wheel(-3.0, 50.0);
        assert_eq!(m.list_scroll, 50.0);
        m.list_wheel(1.0, 50.0);
        assert_eq!(m.list_scroll, 26.0);
        m.list_wheel(10.0, 50.0);
        assert_eq!(m.list_scroll, 0.0);
        m.list_wheel(-2.0, -5.0);
        assert_eq!(m.list_scroll, 0.0);
    }

    #[test]
    fn focus_indexes_round_trip() {
        for focus in [
            Focus::None,
            Focus::Search,
            Focus::NewFolder,
            Focus::Reminder,
            Focus::Editor,
        ] {
            assert_eq!(Focus::from_index(focus.index()), focus);
        }
    }
}
