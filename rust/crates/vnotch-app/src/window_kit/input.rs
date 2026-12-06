//! Text fields: wrapped text with a placeholder, selection, caret and an input method's inline
//! composition, plus the hit tests that map pointer positions and vertical caret moves back to
//! [`TextEditor`] byte offsets.

use windows::core::Result;

use crate::draw::{Color, DrawCx};

use super::editor::TextEditor;
use super::ime::{CaretRect, Composition};
use super::text::{Face, Layout, RangeStyle, fill_rect};

/// Caret width in DIPs.
const CARET_WIDTH: f32 = 1.5;

/// Colours and font of a text field.
#[derive(Debug, Clone, Copy)]
pub struct FieldStyle {
    /// Font of the text and the placeholder.
    pub face: Face,
    /// Ink of the text.
    pub ink: Color,
    /// Ink of the placeholder.
    pub placeholder: Color,
    /// Fill behind the selected text.
    pub selection: Color,
    /// Caret colour.
    pub caret: Color,
}

/// What to draw for one field this frame.
#[derive(Clone, Copy)]
pub struct Field<'a> {
    /// Text, caret and selection.
    pub editor: &'a TextEditor,
    /// Shown while the text is empty.
    pub placeholder: &'a str,
    /// Colours and font.
    pub style: &'a FieldStyle,
    /// Wrap width in DIPs; `None` keeps the text on one line.
    pub wrap_width: Option<f32>,
    /// Draw the caret (the field is focused and the caret is in its visible blink phase).
    pub caret_visible: bool,
    /// Text an input method is composing at the caret, drawn underlined.
    pub composition: Option<&'a Composition>,
}

/// What [`draw`] laid out: where the caret is, in DIPs.
#[derive(Debug, Clone, Copy)]
pub struct Drawn {
    /// The caret, relative to the window (for the input method's candidate list).
    pub caret: CaretRect,
}

/// The text the field shows and where the caret sits in it, in UTF-16 units.
struct Shown {
    text: String,
    caret: usize,
    composed: Option<(usize, usize)>,
}

impl Field<'_> {
    fn shown(&self) -> Shown {
        let editor = self.editor;
        let caret = editor.utf16_index(editor.caret());
        match self.composition.filter(|c| !c.text.is_empty()) {
            Some(comp) => {
                let at = editor.caret();
                let text = format!(
                    "{}{}{}",
                    &editor.text()[..at],
                    comp.text,
                    &editor.text()[at..]
                );
                let len = comp.text.encode_utf16().count();
                Shown {
                    text,
                    caret: caret + comp.cursor.min(len),
                    composed: Some((caret, len)),
                }
            }
            None => Shown {
                text: editor.text().to_owned(),
                caret,
                composed: None,
            },
        }
    }
}

/// Draws `field` with its top-left corner at `origin`.
///
/// # Errors
/// Returns the failing `DirectWrite` or brush call.
pub fn draw(cx: &DrawCx<'_>, field: &Field<'_>, origin: (f32, f32)) -> Result<Drawn> {
    let shown = field.shown();
    if shown.text.is_empty() {
        let layout = Layout::new(field.placeholder, field.style.face, field.wrap_width)?;
        layout.draw(cx, origin, field.style.placeholder)?;
        let (x, top, height) = Layout::new("", field.style.face, field.wrap_width)?.caret(0)?;
        draw_caret(cx, field, (origin.0 + x, origin.1 + top, height))?;
        return Ok(Drawn {
            caret: (origin.0 + x, origin.1 + top, height),
        });
    }
    let layout = Layout::new(&shown.text, field.style.face, field.wrap_width)?;
    if let Some((start, len)) = shown.composed {
        layout.style_range(start, len, RangeStyle::Underline)?;
    } else if let Some(range) = field.editor.selection() {
        let start = field.editor.utf16_index(range.start);
        let len = field.editor.utf16_index(range.end) - start;
        for (left, top, width, height) in layout.selection_rects(start, len)? {
            fill_rect(
                cx,
                (origin.0 + left, origin.1 + top, width, height),
                field.style.selection,
            )?;
        }
    }
    layout.draw(cx, origin, field.style.ink)?;
    let (x, top, height) = layout.caret(shown.caret)?;
    let caret = (origin.0 + x, origin.1 + top, height);
    draw_caret(cx, field, caret)?;
    Ok(Drawn { caret })
}

fn draw_caret(cx: &DrawCx<'_>, field: &Field<'_>, caret: CaretRect) -> Result<()> {
    if !field.caret_visible {
        return Ok(());
    }
    let (x, top, height) = caret;
    fill_rect(cx, (x, top, CARET_WIDTH, height), field.style.caret)
}

/// The byte offset of the character under `(x, y)` in DIPs, relative to `origin`.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn hit(field: &Field<'_>, origin: (f32, f32), x: f32, y: f32) -> Result<usize> {
    if field.editor.is_empty() {
        return Ok(0);
    }
    let layout = Layout::new(field.editor.text(), field.style.face, field.wrap_width)?;
    let units = layout.hit(x - origin.0, y - origin.1)?;
    Ok(field.editor.byte_from_utf16(units))
}

/// The byte offset one line above (`direction` = -1) or below (`+1`) the caret, keeping its x position.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn vertical_target(field: &Field<'_>, direction: i32) -> Result<usize> {
    if field.editor.is_empty() {
        return Ok(0);
    }
    let layout = Layout::new(field.editor.text(), field.style.face, field.wrap_width)?;
    let (x, top, line) = layout.caret(field.editor.utf16_index(field.editor.caret()))?;
    let target_y = top + line / 2.0 + direction as f32 * line;
    let units = layout.hit(x, target_y)?;
    Ok(field.editor.byte_from_utf16(units))
}
