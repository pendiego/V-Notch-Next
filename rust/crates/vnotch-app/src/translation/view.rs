//! Geometry and painting of the translation window. The model passes a [`Frame`] of borrowed data.

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED;
use windows::core::Result as ComResult;

use crate::draw::{Color, DrawCx};
use crate::window_kit::editor::TextEditor;
use crate::window_kit::ime::{CaretRect, Composition};
use crate::window_kit::input::{self, Field, FieldStyle};
use crate::window_kit::popup::SizeDip;
use crate::window_kit::text::{Face, Layout};

use super::status::Tone;
use super::{SPEC, WIDTH};

/// A rectangle `(left, top, width, height)` in DIPs.
pub type Rect = (f32, f32, f32, f32);

/// Shown while the input is empty.
pub const PLACEHOLDER_TEXT: &str = "Enter text to translate";

const PAD: f32 = 18.0;
const CONTENT_W: f32 = WIDTH - 2.0 * PAD;
const TEXT_INSET: f32 = 10.0;
const TITLE_Y: f32 = 16.0;
const BOX_RADIUS: f32 = 12.0;

/// The input box, which holds the editable text.
pub const INPUT_BOX: Rect = (PAD, 46.0, CONTENT_W, 80.0);
/// The area the input text is clipped to.
pub const INPUT_INNER: Rect = (PAD + TEXT_INSET, 54.0, CONTENT_W - 2.0 * TEXT_INSET, 64.0);
/// The result box; a click on it copies the result.
pub const RESULT_BOX: Rect = (PAD, 138.0, CONTENT_W, 128.0);
/// The area the result text is clipped to.
pub const RESULT_INNER: Rect = (PAD + TEXT_INSET, 146.0, CONTENT_W - 2.0 * TEXT_INSET, 112.0);
const STATUS_BOX: Rect = (PAD, 276.0, CONTENT_W, 36.0);
const CARD: Rect = (PAD, 272.0, CONTENT_W, 54.0);
const CARD_INSET: f32 = 12.0;
const CARD_TITLE_Y: f32 = 279.0;
const BAR_Y: f32 = 299.0;
const BAR_H: f32 = 5.0;
const CARD_DETAIL_Y: f32 = 308.0;
const BUTTON_Y: f32 = 334.0;
const BUTTON_H: f32 = 28.0;
const BUTTON_GAP: f32 = 8.0;
const BUTTON_PAD: f32 = 10.0;

const PANEL: Color = Color(8, 8, 8, 250);
const FIELD_BG: Color = Color(20, 20, 20, 255);
const RESULT_BG: Color = Color(27, 27, 27, 255);
const INK: Color = Color(234, 236, 239, 255);
const PLACEHOLDER: Color = Color(130, 130, 138, 255);
const SELECTION: Color = Color(74, 118, 200, 140);
const CAPTION: Color = Color(150, 150, 158, 255);
const WARNING: Color = Color(232, 186, 96, 255);
const ERROR: Color = Color(240, 128, 118, 255);
const TRACK: Color = Color(46, 46, 52, 255);
const ACCENT: Color = Color(74, 118, 200, 255);
const BUTTON_BG: Color = Color(36, 36, 41, 255);

const HEADER_FACE: Face = Face::body(13.0).weighted(600);
/// Font of the input text.
pub const INPUT_FACE: Face = Face::body(15.0).weighted(500);
const STATUS_FACE: Face = Face::body(12.0).weighted(500);
const DETAIL_FACE: Face = Face::body(11.0).weighted(500);
const INPUT_STYLE: FieldStyle = FieldStyle {
    face: INPUT_FACE,
    ink: INK,
    placeholder: PLACEHOLDER,
    selection: SELECTION,
    caret: INK,
};

/// The progress card shown while a model downloads or is checked.
pub struct Card {
    /// What is happening.
    pub title: String,
    /// Whole-number progress, or `None` while it cannot be told.
    pub percent: Option<u32>,
    /// Sizes and speed, or the file being checked.
    pub detail: String,
}

/// Everything one paint needs, borrowed from the model.
pub struct Frame<'a> {
    /// Window size in DIPs.
    pub size: SizeDip,
    /// Left side of the title row.
    pub title: &'a str,
    /// Right side of the title row: the language pair.
    pub languages: &'a str,
    /// The input text.
    pub input: &'a TextEditor,
    /// What an input method is composing at the caret.
    pub composition: Option<&'a Composition>,
    /// Shown while the input is empty.
    pub placeholder: &'a str,
    /// Whether the caret is in its visible blink phase.
    pub caret_visible: bool,
    /// Vertical scroll of the input text, in DIPs.
    pub input_scroll: f32,
    /// The streaming preview or the result, if any.
    pub result: Option<&'a str>,
    /// Vertical scroll of the result, in DIPs.
    pub result_scroll: f32,
    /// The status line.
    pub status: &'a str,
    /// Colour of the status line.
    pub tone: Tone,
    /// The progress card; it replaces the status line.
    pub card: Option<&'a Card>,
    /// Labels of the buttons along the bottom edge, left to right.
    pub buttons: &'a [String],
}

/// Origin of the input text when scrolled by `scroll`.
#[must_use]
pub fn input_origin(scroll: f32) -> (f32, f32) {
    (INPUT_INNER.0, INPUT_INNER.1 - scroll)
}

/// The input field for `editor`, wrapped to the input's width.
#[must_use]
pub fn input_field<'a>(
    editor: &'a TextEditor,
    placeholder: &'a str,
    caret_visible: bool,
    composition: Option<&'a Composition>,
) -> Field<'a> {
    Field {
        editor,
        placeholder,
        style: &INPUT_STYLE,
        wrap_width: Some(INPUT_INNER.2),
        caret_visible,
        composition,
    }
}

/// Face of a result: larger for short text, smaller for long text.
#[must_use]
pub fn result_face(text: &str) -> Face {
    let long = text.chars().count() >= 400 || text.matches('\n').count() >= 5;
    Face::body(if long { 15.0 } else { 19.0 }).weighted(600)
}

/// The rectangle of button `index` of `count` along the bottom edge.
#[must_use]
pub fn button_rect(index: usize, count: usize) -> Rect {
    let count = f32::from(u8::try_from(count.max(1)).unwrap_or(u8::MAX));
    let index = f32::from(u8::try_from(index).unwrap_or(u8::MAX));
    let width = (CONTENT_W - BUTTON_GAP * (count - 1.0)) / count;
    (
        PAD + index * (width + BUTTON_GAP),
        BUTTON_Y,
        width,
        BUTTON_H,
    )
}

/// Whether `(x, y)` lies inside `rect`.
#[must_use]
pub fn contains(rect: Rect, x: f32, y: f32) -> bool {
    (rect.0..rect.0 + rect.2).contains(&x) && (rect.1..rect.1 + rect.3).contains(&y)
}

/// Paints the window; returns where the input caret is.
///
/// # Errors
/// Returns the first failing Direct2D or DirectWrite call.
pub fn paint(cx: &DrawCx<'_>, frame: &Frame<'_>) -> ComResult<CaretRect> {
    cx.rounded_rect(
        (0.0, 0.0, frame.size.0, frame.size.1),
        SPEC.corner_radius,
        PANEL,
    )?;
    paint_header(cx, frame)?;
    let caret = paint_input(cx, frame)?;
    paint_result(cx, frame)?;
    match frame.card {
        Some(card) => paint_card(cx, card)?,
        None => paint_status(cx, frame)?,
    }
    paint_buttons(cx, frame.buttons)?;
    Ok(caret)
}

fn paint_header(cx: &DrawCx<'_>, frame: &Frame<'_>) -> ComResult<()> {
    Layout::new(frame.title, HEADER_FACE, None)?.draw(cx, (PAD, TITLE_Y), CAPTION)?;
    let languages = Layout::new(frame.languages, HEADER_FACE, None)?;
    languages.draw(
        cx,
        (frame.size.0 - PAD - languages.width(), TITLE_Y),
        CAPTION,
    )
}

fn paint_input(cx: &DrawCx<'_>, frame: &Frame<'_>) -> ComResult<CaretRect> {
    cx.rounded_rect(INPUT_BOX, BOX_RADIUS, FIELD_BG)?;
    let field = input_field(
        frame.input,
        frame.placeholder,
        frame.caret_visible,
        frame.composition,
    );
    let origin = input_origin(frame.input_scroll);
    let mut caret = (origin.0, origin.1, 0.0);
    clipped(cx, INPUT_INNER, |cx| {
        caret = input::draw(cx, &field, origin)?.caret;
        Ok(())
    })?;
    Ok(caret)
}

fn paint_result(cx: &DrawCx<'_>, frame: &Frame<'_>) -> ComResult<()> {
    let Some(text) = frame.result else {
        return Ok(());
    };
    cx.rounded_rect(RESULT_BOX, BOX_RADIUS, RESULT_BG)?;
    let layout = Layout::new(text, result_face(text), Some(RESULT_INNER.2))?;
    let origin = (RESULT_INNER.0, RESULT_INNER.1 - frame.result_scroll);
    clipped(cx, RESULT_INNER, |cx| layout.draw(cx, origin, INK))
}

fn paint_status(cx: &DrawCx<'_>, frame: &Frame<'_>) -> ComResult<()> {
    let layout = Layout::new(frame.status, STATUS_FACE, Some(STATUS_BOX.2))?;
    let color = tone_color(frame.tone);
    clipped(cx, STATUS_BOX, |cx| {
        layout.draw(cx, (STATUS_BOX.0, STATUS_BOX.1), color)
    })
}

fn paint_card(cx: &DrawCx<'_>, card: &Card) -> ComResult<()> {
    cx.rounded_rect(CARD, BOX_RADIUS, FIELD_BG)?;
    let left = CARD.0 + CARD_INSET;
    let inner_w = CARD.2 - 2.0 * CARD_INSET;
    let percent = card.percent.map_or_else(String::new, |p| format!("{p}%"));
    let percent = Layout::new(&percent, HEADER_FACE, None)?;
    percent.draw(cx, (left + inner_w - percent.width(), CARD_TITLE_Y), INK)?;
    let title_w = inner_w - percent.width() - BUTTON_GAP;
    Layout::trimmed(&card.title, HEADER_FACE, title_w)?.draw(cx, (left, CARD_TITLE_Y), INK)?;
    cx.rounded_rect((left, BAR_Y, inner_w, BAR_H), BAR_H / 2.0, TRACK)?;
    if let Some(p) = card.percent.filter(|p| *p > 0) {
        let filled = inner_w * f32::from(u16::try_from(p.min(100)).unwrap_or(100)) / 100.0;
        cx.rounded_rect((left, BAR_Y, filled.max(BAR_H), BAR_H), BAR_H / 2.0, ACCENT)?;
    }
    Layout::trimmed(&card.detail, DETAIL_FACE, inner_w)?.draw(cx, (left, CARD_DETAIL_Y), CAPTION)
}

fn paint_buttons(cx: &DrawCx<'_>, labels: &[String]) -> ComResult<()> {
    for (i, label) in labels.iter().enumerate() {
        let rect = button_rect(i, labels.len());
        cx.rounded_rect(rect, BUTTON_H / 2.0, BUTTON_BG)?;
        let text = Layout::trimmed(label, STATUS_FACE, rect.2 - 2.0 * BUTTON_PAD)?;
        let at = (
            rect.0 + (rect.2 - text.width()) / 2.0,
            rect.1 + (rect.3 - text.height()) / 2.0,
        );
        text.draw(cx, at, INK)?;
    }
    Ok(())
}

const fn tone_color(tone: Tone) -> Color {
    match tone {
        Tone::Normal => CAPTION,
        Tone::Warning => WARNING,
        Tone::Error => ERROR,
    }
}

/// Runs `draw` with everything outside `rect` clipped away.
fn clipped(
    cx: &DrawCx<'_>,
    rect: Rect,
    draw: impl FnOnce(&DrawCx<'_>) -> ComResult<()>,
) -> ComResult<()> {
    let clip = D2D_RECT_F {
        left: rect.0,
        top: rect.1,
        right: rect.0 + rect.2,
        bottom: rect.1 + rect.3,
    };
    // SAFETY: the clip is pushed on this context and popped below before this call returns.
    unsafe {
        cx.dc
            .PushAxisAlignedClip(&raw const clip, D2D1_ANTIALIAS_MODE_ALIASED);
    }
    let result = draw(cx);
    // SAFETY: balances the PushAxisAlignedClip above.
    unsafe { cx.dc.PopAxisAlignedClip() };
    result
}
