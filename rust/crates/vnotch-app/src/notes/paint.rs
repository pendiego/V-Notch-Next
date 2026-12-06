//! Drawing of the Notes page. Positions are DIPs from the notch's top-left corner; [`Canvas`] turns them into pixels
//! and records the rectangles the pointer can hit, so that a press and what was drawn agree.

use std::cell::RefCell;

use vnotch_core::notes::{preview, title};
use vnotch_core::reminders::grammar::ParseError;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;
use windows::core::Result;

use super::buffer::Buffer;
use super::editor;
use super::{Focus, Hit, NotesPage, Rect};
use crate::draw::{Anchor, Color, DrawCx, FitText, Stroke, TextOptions, Weight};
use crate::reminders::ReminderRow;
use crate::{i18n, theme};

const SIDE_LEFT: f32 = 16.0;
const SIDE_WIDTH: f32 = 198.0;
const SIDE_RIGHT: f32 = SIDE_LEFT + SIDE_WIDTH;
pub(super) const EDITOR_LEFT: f32 = 232.0;
const EDITOR_RIGHT: f32 = 604.0;
const ROW_TOP: f32 = 34.0;
const FIELD_H: f32 = 24.0;
const CHIP_TOP: f32 = 64.0;
const CHIP_H: f32 = 20.0;
const LIST_TOP: f32 = 92.0;
const LIST_BOTTOM: f32 = 292.0;
pub(super) const BODY_TOP: f32 = 62.0;
const BODY_BOTTOM: f32 = 262.0;
const FOOTER_TOP: f32 = 268.0;
const FOOTER_H: f32 = 24.0;
const NOTE_H: f32 = 36.0;
const REMINDER_H: f32 = 28.0;
const HEADING_H: f32 = 16.0;
/// Most reminders listed above the notes, so that a crowded list still leaves room for the notes.
const MAX_REMINDER_ROWS: usize = 2;
pub(super) const PAD: f32 = 8.0;
const BODY_DIP: f32 = 12.5;
pub(super) const BODY_LINE_DIP: f32 = 16.0;
const FIELD_FILL: Color = theme::FIELD;
const SELECTED_FILL: Color = theme::TAB_ACTIVE;
const REMINDER_FILL: Color = Color(0x8E, 0xA2, 0xFF, 0x33);
const INK: Color = theme::INK;
const DIM: Color = theme::INK_DIM;
const FAINT: Color = theme::INK_FAINT;
const CARET: Color = Color(255, 255, 255, 0xE6);
/// The vertical band the list shows in; rows scrolled past it are not hit.
const LIST_BAND: (f32, f32) = (LIST_TOP, LIST_BOTTOM);

/// One note as the list shows it.
pub(super) struct NoteRow {
    pub id: u64,
    pub title: String,
    pub preview: String,
    pub selected: bool,
}

/// A run of text: what it says, its size in DIPs, its weight and ink, and the width it may take.
#[derive(Clone, Copy)]
struct Run<'t> {
    text: &'t str,
    size: f32,
    weight: Weight,
    color: Color,
    max_width: f32,
}

impl<'t> Run<'t> {
    const fn new(text: &'t str, size: f32, weight: Weight, color: Color) -> Self {
        Self {
            text,
            size,
            weight,
            color,
            max_width: f32::INFINITY,
        }
    }

    const fn within(self, max_width: f32) -> Self {
        Self { max_width, ..self }
    }
}

/// A one-line field: where it is, whether it has the keyboard, and what it says when empty.
#[derive(Clone, Copy)]
struct FieldSpec<'h> {
    rect: Rect,
    focused: bool,
    hint: &'h str,
}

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

/// Drawing context of the page: pixels from DIPs, and where the hits are recorded.
pub(super) struct Canvas<'a, 'b> {
    pub cx: &'a DrawCx<'b>,
    pub origin: (f32, f32),
    pub hits: &'a RefCell<Vec<(Hit, Rect)>>,
}

impl Canvas<'_, '_> {
    fn px(&self, x: f32, y: f32) -> (f32, f32) {
        let s = self.cx.scale;
        (self.origin.0 + x * s, self.origin.1 + y * s)
    }

    fn px_rect(&self, r: Rect) -> (f32, f32, f32, f32) {
        let (left, top) = self.px(r.0, r.1);
        (left, top, r.2 * self.cx.scale, r.3 * self.cx.scale)
    }

    fn clip_rect(&self, r: Rect) -> D2D_RECT_F {
        let (left, top, w, h) = self.px_rect(r);
        D2D_RECT_F {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    fn fill(&self, r: Rect, radius: f32, color: Color) -> Result<()> {
        self.cx
            .rounded_rect(self.px_rect(r), radius * self.cx.scale, color)
    }

    fn block<'t>(&self, run: &Run<'t>) -> FitText<'t> {
        FitText {
            text: run.text,
            size: run.size * self.cx.scale,
            line_height: run.size * 1.3 * self.cx.scale,
            weight: run.weight,
            color: run.color,
            centered: false,
        }
    }

    fn width(&self, run: &Run<'_>) -> Result<f32> {
        Ok(self.cx.text_width(&self.block(run))? / self.cx.scale)
    }

    /// Draws `run` with its vertical centre at `at.1`, anchored horizontally and cut beyond its width.
    fn text(&self, run: &Run<'_>, at: (f32, f32), anchor: Anchor) -> Result<()> {
        let options = TextOptions {
            anchor,
            italic: false,
            max_width: run
                .max_width
                .is_finite()
                .then_some(run.max_width * self.cx.scale),
        };
        self.cx
            .text_with(&self.block(run), self.px(at.0, at.1), options)
            .map(|_| ())
    }

    /// Draws `run` centred in `rect`.
    fn label(&self, run: &Run<'_>, rect: Rect) -> Result<()> {
        let (x, y, w, h) = rect;
        self.text(&run.within(w), (x + w / 2.0, y + h / 2.0), Anchor::Center)
    }

    fn line(&self, from: (f32, f32), to: (f32, f32), color: Color) -> Result<()> {
        let (a, b) = (self.px(from.0, from.1), self.px(to.0, to.1));
        self.cx.line(
            a,
            b,
            Stroke {
                width: self.cx.scale.max(1.0),
                color,
            },
        )
    }

    /// Records a press target for `rect`.
    fn hit(&self, hit: Hit, rect: Rect) {
        self.hits.borrow_mut().push((hit, rect));
    }

    /// Records a press target for `rect` cut to the list's band; nothing is recorded when it is scrolled out.
    fn list_hit(&self, hit: Hit, rect: Rect) {
        let (top, bottom) = (rect.1.max(LIST_BAND.0), (rect.1 + rect.3).min(LIST_BAND.1));
        if bottom > top {
            self.hits
                .borrow_mut()
                .push((hit, (rect.0, top, rect.2, bottom - top)));
        }
    }
}

/// Draws a one-line field: its text or hint, and the caret when it has the keyboard.
fn field(c: &Canvas<'_, '_>, spec: FieldSpec<'_>, buffer: &Buffer) -> Result<()> {
    let (left, top, width, height) = spec.rect;
    c.fill(spec.rect, height / 2.0, FIELD_FILL)?;
    let mid = top + height / 2.0;
    let inner = width - 2.0 * PAD;
    if buffer.is_empty() && !spec.focused {
        let run = Run::new(spec.hint, 11.5, Weight::Regular, FAINT).within(inner);
        return c.text(&run, (left + PAD, mid), Anchor::Left);
    }
    let run = Run::new(buffer.text(), 11.5, Weight::Regular, INK).within(inner);
    c.text(&run, (left + PAD, mid), Anchor::Left)?;
    if spec.focused {
        let caret = c.width(&Run::new(
            &buffer.text()[..buffer.caret()],
            11.5,
            Weight::Regular,
            INK,
        ))?;
        let at = left + PAD + caret.min(inner);
        c.line((at, mid - 6.0), (at, mid + 6.0), CARET)?;
    }
    Ok(())
}

/// Scroll state of the editor for one frame, in pixels: the caret, the line and the viewport, and the whole text.
#[derive(Clone, Copy)]
struct Viewport {
    caret_top: f32,
    line: f32,
    height: f32,
    total: f32,
}

impl NotesPage {
    /// Draws the page into the notch at `origin` (its top-left corner in pixels) and records its hit targets.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub fn draw(
        &self,
        cx: &DrawCx<'_>,
        origin: (f32, f32),
        reminders: &[ReminderRow],
    ) -> Result<()> {
        self.hits.borrow_mut().clear();
        self.scale.set(cx.scale);
        let c = Canvas {
            cx,
            origin,
            hits: &self.hits,
        };
        self.draw_search_row(&c)?;
        self.draw_folder_row(&c)?;
        self.draw_list(&c, reminders)?;
        self.draw_reminder_entry(&c)?;
        self.draw_body(&c)?;
        self.draw_footer(&c)
    }

    fn draw_search_row(&self, c: &Canvas<'_, '_>) -> Result<()> {
        let rect = (SIDE_LEFT, ROW_TOP, SIDE_WIDTH - 26.0, FIELD_H);
        let spec = FieldSpec {
            rect,
            focused: self.focus.get() == Focus::Search,
            hint: &i18n::tr("notes.search"),
        };
        field(c, spec, &self.search.borrow())?;
        c.hit(Hit::Search, rect);
        let plus = (SIDE_RIGHT - 22.0, ROW_TOP, 22.0, FIELD_H);
        c.fill(plus, FIELD_H / 2.0, FIELD_FILL)?;
        c.label(&Run::new("+", 15.0, Weight::Bold, INK), plus)?;
        c.hit(Hit::NewNote, plus);
        Ok(())
    }

    fn draw_folder_row(&self, c: &Canvas<'_, '_>) -> Result<()> {
        if self.focus.get() == Focus::NewFolder {
            let spec = FieldSpec {
                rect: (SIDE_LEFT, CHIP_TOP, SIDE_WIDTH, CHIP_H),
                focused: true,
                hint: &i18n::tr("notes.folderName"),
            };
            c.hit(Hit::FolderField, spec.rect);
            return field(c, spec, &self.new_folder.borrow());
        }
        let mut chips: Vec<(Option<u64>, String)> = vec![(None, i18n::tr("notes.allFolders"))];
        chips.extend(
            self.file
                .borrow()
                .doc
                .folders
                .iter()
                .map(|f| (Some(f.id), f.name.clone())),
        );
        self.draw_folder_chips(c, chips)?;
        let plus = (SIDE_RIGHT - 22.0, CHIP_TOP, 22.0, CHIP_H);
        c.fill(plus, CHIP_H / 2.0, FIELD_FILL)?;
        c.label(&Run::new("+", 13.0, Weight::Bold, INK), plus)?;
        c.hit(Hit::NewFolder, plus);
        Ok(())
    }

    fn draw_folder_chips(
        &self,
        c: &Canvas<'_, '_>,
        chips: Vec<(Option<u64>, String)>,
    ) -> Result<()> {
        let mut x = SIDE_LEFT;
        for (id, label) in chips {
            let run = Run::new(&label, 10.5, Weight::Bold, INK);
            let w = c.width(&run)? + 16.0;
            if x + w > SIDE_RIGHT - 26.0 {
                break;
            }
            let rect = (x, CHIP_TOP, w, CHIP_H);
            let fill = if self.folder.get() == id {
                SELECTED_FILL
            } else {
                FIELD_FILL
            };
            c.fill(rect, CHIP_H / 2.0, fill)?;
            c.label(&run, rect)?;
            c.hit(Hit::Folder(id), rect);
            x += w + 4.0;
        }
        Ok(())
    }

    /// The notes the list shows now: the folder's, filtered by the search.
    fn note_rows(&self) -> Vec<NoteRow> {
        let file = self.file.borrow();
        let search = self.search.borrow();
        let selected = self.selected.get();
        file.doc
            .listing(self.folder.get(), search.text())
            .into_iter()
            .map(|note| NoteRow {
                id: note.id,
                title: title(&note.body).to_owned(),
                preview: preview(&note.body).to_owned(),
                selected: selected == Some(note.id),
            })
            .collect()
    }

    fn draw_list(&self, c: &Canvas<'_, '_>, reminders: &[ReminderRow]) -> Result<()> {
        let notes = self.note_rows();
        let clip = (
            SIDE_LEFT - 4.0,
            LIST_TOP,
            SIDE_WIDTH + 8.0,
            LIST_BOTTOM - LIST_TOP,
        );
        c.cx.clipped(c.clip_rect(clip), || {
            self.draw_list_content(c, reminders, &notes)
        })
    }

    fn draw_list_content(
        &self,
        c: &Canvas<'_, '_>,
        reminders: &[ReminderRow],
        notes: &[NoteRow],
    ) -> Result<()> {
        let mut y = LIST_TOP - self.list_scroll.get();
        if !reminders.is_empty() {
            y = Self::draw_reminder_rows(c, reminders, y)?;
        }
        if notes.is_empty() && reminders.is_empty() {
            let text = i18n::tr("notes.empty");
            c.label(
                &Run::new(&text, 11.0, Weight::Regular, FAINT),
                (SIDE_LEFT, LIST_TOP, SIDE_WIDTH, 40.0),
            )?;
        }
        for note in notes {
            Self::draw_note_row(c, note, y)?;
            y += NOTE_H;
        }
        Ok(())
    }

    fn draw_reminder_rows(c: &Canvas<'_, '_>, rows: &[ReminderRow], mut y: f32) -> Result<f32> {
        let text = i18n::tr("notes.reminders");
        let heading = Run::new(&text, 10.0, Weight::Bold, FAINT).within(SIDE_WIDTH);
        c.text(
            &heading,
            (SIDE_LEFT + 2.0, y + HEADING_H / 2.0),
            Anchor::Left,
        )?;
        y += HEADING_H;
        for row in rows.iter().take(MAX_REMINDER_ROWS) {
            Self::draw_reminder_row(c, row, y)?;
            y += REMINDER_H;
        }
        Ok(y + 4.0)
    }

    fn draw_reminder_row(c: &Canvas<'_, '_>, row: &ReminderRow, y: f32) -> Result<()> {
        let h = REMINDER_H - 4.0;
        let rect = (SIDE_LEFT, y, SIDE_WIDTH, h);
        c.fill(
            rect,
            8.0,
            if row.fired { REMINDER_FILL } else { FIELD_FILL },
        )?;
        let label = format!("{}  {}", row.due, row.text);
        let text = Run::new(&label, 11.0, Weight::Bold, INK).within(SIDE_WIDTH - 88.0);
        c.text(&text, (rect.0 + PAD, y + h / 2.0), Anchor::Left)?;
        let done = (rect.0 + rect.2 - 34.0, y + 4.0, 30.0, h - 8.0);
        let snooze = (done.0 - 36.0, y + 4.0, 32.0, h - 8.0);
        c.fill(done, 6.0, SELECTED_FILL)?;
        c.label(
            &Run::new(&i18n::tr("notes.done"), 10.0, Weight::Bold, INK),
            done,
        )?;
        c.fill(snooze, 6.0, SELECTED_FILL)?;
        c.label(
            &Run::new(&i18n::tr("notes.snooze"), 10.0, Weight::Bold, INK),
            snooze,
        )?;
        c.list_hit(Hit::Done(row.id), done);
        c.list_hit(Hit::Snooze(row.id), snooze);
        Ok(())
    }

    fn draw_note_row(c: &Canvas<'_, '_>, note: &NoteRow, y: f32) -> Result<()> {
        let rect = (SIDE_LEFT, y, SIDE_WIDTH, NOTE_H - 2.0);
        if note.selected {
            c.fill(rect, 8.0, SELECTED_FILL)?;
        }
        let untitled = i18n::tr("notes.untitled");
        let (shown, ink) = if note.title.is_empty() {
            (untitled.as_str(), FAINT)
        } else {
            (note.title.as_str(), INK)
        };
        let title_run = Run::new(shown, 12.0, Weight::Bold, ink).within(SIDE_WIDTH - 20.0);
        c.text(&title_run, (rect.0 + PAD + 2.0, y + 11.0), Anchor::Left)?;
        let preview_run =
            Run::new(&note.preview, 10.0, Weight::Regular, DIM).within(SIDE_WIDTH - 20.0);
        c.text(&preview_run, (rect.0 + PAD + 2.0, y + 25.0), Anchor::Left)?;
        c.list_hit(Hit::Note(note.id), rect);
        Ok(())
    }

    fn draw_reminder_entry(&self, c: &Canvas<'_, '_>) -> Result<()> {
        let button_w = 110.0;
        let button = (EDITOR_RIGHT - button_w, ROW_TOP, button_w, FIELD_H);
        let typing = self.focus.get() == Focus::Reminder;
        let label = if typing {
            i18n::tr("notes.set")
        } else {
            i18n::tr("notes.remind")
        };
        c.fill(button, FIELD_H / 2.0, FIELD_FILL)?;
        c.label(&Run::new(&label, 11.0, Weight::Bold, INK), button)?;
        c.hit(Hit::Remind, button);
        let rect = (
            EDITOR_LEFT,
            ROW_TOP,
            EDITOR_RIGHT - button_w - EDITOR_LEFT - 8.0,
            FIELD_H,
        );
        let spec = FieldSpec {
            rect,
            focused: typing,
            hint: &i18n::tr("notes.reminderHint"),
        };
        field(c, spec, &self.reminder.borrow())?;
        c.hit(Hit::ReminderField, rect);
        Ok(())
    }

    fn draw_body(&self, c: &Canvas<'_, '_>) -> Result<()> {
        let area = (
            EDITOR_LEFT,
            BODY_TOP,
            EDITOR_RIGHT - EDITOR_LEFT,
            BODY_BOTTOM - BODY_TOP,
        );
        c.hit(Hit::Editor, area);
        if self.selected.get().is_none() {
            let text = i18n::tr("notes.noSelection");
            return c.label(&Run::new(&text, 12.0, Weight::Regular, FAINT), area);
        }
        let s = c.cx.scale;
        let (size, line) = (BODY_DIP * s, BODY_LINE_DIP * s);
        let layout = self.layout_body(c, ((area.2 - 2.0 * PAD) * s, size, line))?;
        let focused = self.focus.get() == Focus::Editor;
        let (caret_x, caret_top) =
            editor::caret_at(&layout, self.body.borrow().caret_utf16()).unwrap_or((0.0, 0.0));
        let view = Viewport {
            caret_top,
            line,
            height: area.3 * s,
            total: editor::height_of(&layout),
        };
        let scroll = self.follow_caret(focused, view, s);
        let (ox, oy) = c.px(area.0 + PAD, area.1);
        c.cx.clipped(c.clip_rect(area), || {
            c.cx.draw_layout((ox, oy - scroll), &layout, INK)?;
            if self.body.borrow().is_empty() && !focused {
                Self::draw_hint(c, (ox, oy + line / 2.0))?;
            }
            if focused {
                Self::draw_caret(c, (ox + caret_x, oy - scroll + caret_top), line, s)?;
            }
            Ok(())
        })
    }

    fn layout_body(
        &self,
        c: &Canvas<'_, '_>,
        (width, size, line): (f32, f32, f32),
    ) -> Result<IDWriteTextLayout> {
        let body = self.body.borrow();
        self.editor.layout(
            c.cx,
            (body.text(), self.generation.get()),
            (width, size, line),
        )
    }

    /// Draws the placeholder shown in an empty, unfocused editor.
    fn draw_hint(c: &Canvas<'_, '_>, at: (f32, f32)) -> Result<()> {
        let text = i18n::tr("notes.bodyHint");
        let hint = c.block(&Run::new(&text, BODY_DIP, Weight::Regular, FAINT));
        c.cx.text_anchored(&hint, at, Anchor::Left)
    }

    /// Draws the caret bar at `(x, top)` spanning one line.
    fn draw_caret(c: &Canvas<'_, '_>, (x, top): (f32, f32), line: f32, s: f32) -> Result<()> {
        c.cx.line(
            (x, top),
            (x, top + line),
            Stroke {
                width: 1.5 * s,
                color: CARET,
            },
        )
    }

    /// Keeps the caret inside the editor's viewport while it has the keyboard, and returns the scroll in pixels.
    /// The scroll is kept in DIPs between frames, so a resize keeps it in place.
    fn follow_caret(&self, focused: bool, view: Viewport, scale: f32) -> f32 {
        let max = (view.total + view.line - view.height).max(0.0);
        let mut scroll = (self.body_scroll.get() * scale).clamp(0.0, max);
        if focused {
            if view.caret_top < scroll {
                scroll = view.caret_top;
            } else if view.caret_top + view.line > scroll + view.height {
                scroll = view.caret_top + view.line - view.height;
            }
            scroll = scroll.clamp(0.0, max);
        }
        self.body_scroll.set(scroll / scale);
        scroll
    }

    fn draw_footer(&self, c: &Canvas<'_, '_>) -> Result<()> {
        let mid = FOOTER_TOP + FOOTER_H / 2.0;
        if self.undo.borrow().is_some() {
            let text = i18n::tr("notes.deleted");
            let deleted = Run::new(&text, 11.0, Weight::Regular, DIM).within(200.0);
            c.text(&deleted, (EDITOR_LEFT, mid), Anchor::Left)?;
            let undo = (EDITOR_LEFT + 150.0, FOOTER_TOP, 64.0, FOOTER_H);
            c.fill(undo, FOOTER_H / 2.0, FIELD_FILL)?;
            c.label(
                &Run::new(&i18n::tr("notes.undo"), 11.0, Weight::Bold, INK),
                undo,
            )?;
            c.hit(Hit::Undo, undo);
        } else if let Some((text, _)) = self.notice.borrow().as_ref() {
            let notice = Run::new(text, 11.0, Weight::Regular, DIM)
                .within(EDITOR_RIGHT - EDITOR_LEFT - 96.0);
            c.text(&notice, (EDITOR_LEFT, mid), Anchor::Left)?;
        }
        if self.selected.get().is_some() {
            let delete = (EDITOR_RIGHT - 84.0, FOOTER_TOP, 84.0, FOOTER_H);
            c.fill(delete, FOOTER_H / 2.0, FIELD_FILL)?;
            c.label(
                &Run::new(&i18n::tr("notes.delete"), 11.0, Weight::Bold, theme::DANGER),
                delete,
            )?;
            c.hit(Hit::Delete, delete);
        }
        Ok(())
    }
}
