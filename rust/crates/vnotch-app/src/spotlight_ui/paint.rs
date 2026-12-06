//! Drawing of the command bar: the panel, the search field with its shortcut chip, the result rows, the confirmation
//! strip and the wavy edge. Coordinates are DIPs from the window's top-left; the surface applies the monitor scale.

use std::f32::consts::TAU;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{D2D1_INTERPOLATION_MODE_LINEAR, ID2D1Bitmap1};
use windows::core::Result;

use crate::draw::{DrawCx, Stroke, TextStyle};
use crate::theme;
use crate::window_kit::editor::TextEditor;
use crate::window_kit::ime::{CaretRect, Composition};
use crate::window_kit::input::{self, Field, FieldStyle};
use crate::window_kit::text::{Face, Layout};

use super::icons::Icons;
use super::layout;
use super::list::List;
use super::rows::{Icon, Row};

/// Magnifier in Segoe Fluent Icons.
const GLYPH_SEARCH: char = '\u{E721}';
const SEARCH_GLYPH_PX: f32 = 16.0;
const ICON_GLYPH_PX: f32 = 16.0;
const FIELD_PX: f32 = 18.0;
const ROW_PX: f32 = 15.0;
const SOURCE_PX: f32 = 12.5;
const CHIP_PX: f32 = 11.0;
const STRIP_PX: f32 = 12.5;
const CHIP_PAD: f32 = 9.0;
const CHIP_RADIUS: f32 = 8.0;
/// Width of the return arrow on the selected row.
const ENTER_W: f32 = 12.0;
/// Space between the source label and the return arrow, and between the title and the source label.
const ENTER_GAP: f32 = 10.0;
const SOURCE_GAP: f32 = 14.0;
/// Step of the wave polyline in DIPs.
const WAVE_STEP: f32 = 2.0;

/// Colour of the confirmation strip: plain, or a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Neutral text.
    Normal,
    /// A failed launch.
    Danger,
}

/// Everything one frame shows.
pub struct View<'a> {
    /// The query and the caret.
    pub editor: &'a TextEditor,
    /// Text an input method is composing.
    pub composition: Option<&'a Composition>,
    /// Whether the caret is in its visible blink phase.
    pub caret_visible: bool,
    /// Horizontal scroll of the query.
    pub scroll_x: f32,
    /// Shown while the query is empty.
    pub placeholder: &'a str,
    /// The shortcut chip's text, when the shortcut is on.
    pub chip: Option<&'a str>,
    /// The result rows.
    pub rows: &'a [Row],
    /// Selection and scroll of the rows.
    pub list: &'a List,
    /// The line under the list: a confirmation or a message.
    pub strip: Option<(&'a str, Tone)>,
    /// Shown in the list when it has no rows.
    pub empty: Option<&'a str>,
    /// Progress of the open animation, `0.0` to `1.0`.
    pub progress: f32,
    /// Shell icons.
    pub icons: &'a Icons,
}

/// The font of the query.
#[must_use]
pub fn field_face() -> Face {
    Face::body(FIELD_PX).weighted(400)
}

/// Style of the query field.
#[must_use]
pub fn field_style() -> FieldStyle {
    FieldStyle {
        face: field_face(),
        ink: theme::INK,
        placeholder: theme::INK_FAINT,
        selection: theme::TAB_ACTIVE,
        caret: theme::INK,
    }
}

/// Top of the query text in DIPs, centred in the search row.
#[must_use]
pub fn field_top() -> f32 {
    (layout::SEARCH_H - FIELD_PX * 1.3) / 2.0
}

/// Width of a shortcut chip showing `label`, with its padding.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn chip_width(label: &str) -> Result<f32> {
    Ok(Layout::new(label, chip_face(), None)?.width() + 2.0 * CHIP_PAD)
}

/// Draws one frame of the bar, scaled and faded by its open animation. Returns where the caret is.
///
/// # Errors
/// Returns the first failing Direct2D or `DirectWrite` call.
pub fn paint(cx: &DrawCx<'_>, view: &View<'_>) -> Result<CaretRect> {
    let slots = layout::visible_slots(view.list.len());
    let faded = cx.faded(layout::open_alpha(view.progress));
    let center = (layout::WIDTH / 2.0, layout::panel_height(slots) / 2.0);
    let mut caret = (0.0, 0.0, 0.0);
    faded.scaled(layout::open_scale(view.progress), center, || {
        caret = draw_panel(&faded, view, slots)?;
        Ok(())
    })?;
    Ok(caret)
}

fn draw_panel(cx: &DrawCx<'_>, view: &View<'_>, slots: usize) -> Result<CaretRect> {
    cx.rounded_rect(
        (0.0, 0.0, layout::WIDTH, layout::panel_height(slots)),
        layout::CORNER,
        theme::PANEL,
    )?;
    let caret = draw_search(cx, view)?;
    draw_rows(cx, view)?;
    draw_strip(cx, view, slots)?;
    draw_wave(cx, slots)?;
    Ok(caret)
}

fn draw_search(cx: &DrawCx<'_>, view: &View<'_>) -> Result<CaretRect> {
    let glyph_style = TextStyle {
        size: SEARCH_GLYPH_PX,
        color: theme::INK_DIM,
    };
    cx.glyph(
        GLYPH_SEARCH,
        (layout::PAD_X + ICON_GLYPH_PX / 2.0, layout::SEARCH_H / 2.0),
        glyph_style,
    )?;
    let chip_w = match view.chip {
        Some(label) => chip_width(label)?,
        None => 0.0,
    };
    let field_w = layout::field_width(chip_w);
    let caret = draw_query(cx, view, field_w)?;
    if let Some(label) = view.chip {
        draw_chip(cx, label, chip_w)?;
    }
    Ok(caret)
}

/// The query text, clipped to the field's width, with its caret and selection. Returns where the caret is.
fn draw_query(cx: &DrawCx<'_>, view: &View<'_>, field_w: f32) -> Result<CaretRect> {
    let style = field_style();
    let field = Field {
        editor: view.editor,
        placeholder: view.placeholder,
        style: &style,
        wrap_width: None,
        caret_visible: view.caret_visible,
        composition: view.composition,
    };
    let origin = (layout::FIELD_X - view.scroll_x, field_top());
    let field_rect = (layout::FIELD_X, 0.0, field_w, layout::SEARCH_H);
    let mut caret = (0.0, 0.0, 0.0);
    cx.clipped(rect_f(field_rect), || {
        caret = input::draw(cx, &field, origin)?.caret;
        Ok(())
    })?;
    Ok(caret)
}

fn draw_chip(cx: &DrawCx<'_>, label: &str, width: f32) -> Result<()> {
    let rect = layout::chip_rect(width);
    cx.rounded_rect(rect, CHIP_RADIUS, theme::FIELD)?;
    let text = Layout::new(label, chip_face(), None)?;
    text.draw(
        cx,
        (rect.0 + CHIP_PAD, rect.1 + (rect.3 - text.height()) / 2.0),
        theme::INK_DIM,
    )
}

/// Draws the rows on screen, or the list's message when it is empty.
fn draw_rows(cx: &DrawCx<'_>, view: &View<'_>) -> Result<()> {
    if view.list.is_empty() {
        return match view.empty {
            Some(message) => draw_message(cx, message, layout::row_rect(0)),
            None => Ok(()),
        };
    }
    for (slot, index) in view.list.range().enumerate() {
        draw_row(cx, view, index, slot)?;
    }
    Ok(())
}

/// Draws the row at `index` in on-screen position `slot`, with its selection fill when it is selected.
fn draw_row(cx: &DrawCx<'_>, view: &View<'_>, index: usize, slot: usize) -> Result<()> {
    let Some(row) = view.rows.get(index) else {
        return Ok(());
    };
    let rect = layout::row_rect(slot);
    let selected = view.list.selected() == Some(index);
    if selected {
        cx.rounded_rect(rect, layout::ROW_RADIUS, theme::CARD_HOVER)?;
    }
    let (left, top, width, height) = rect;
    let mid = top + height / 2.0;
    let icon_x = left + layout::ROW_PAD;
    draw_icon(
        cx,
        view.icons,
        &row.icon,
        (icon_x, mid - layout::ICON / 2.0),
    )?;

    let right = left + width - layout::ROW_PAD;
    let source_right = if selected {
        right - ENTER_W - ENTER_GAP
    } else {
        right
    };
    let source = Layout::new(&row.source, source_face(), None)?;
    let source_x = source_right - source.width();
    source.draw(cx, (source_x, mid - source.height() / 2.0), theme::INK_DIM)?;
    if selected {
        draw_enter(cx, (right - ENTER_W / 2.0, mid))?;
    }

    let title_x = icon_x + layout::ICON + layout::ICON_GAP;
    let title_max = (source_x - SOURCE_GAP - title_x).max(0.0);
    let title = Layout::trimmed(&row.title, row_face(), title_max)?;
    title.draw(cx, (title_x, mid - title.height() / 2.0), theme::INK)
}

fn draw_icon(cx: &DrawCx<'_>, icons: &Icons, icon: &Icon, (x, y): (f32, f32)) -> Result<()> {
    let center = (x + layout::ICON / 2.0, y + layout::ICON / 2.0);
    let style = TextStyle {
        size: ICON_GLYPH_PX,
        color: theme::INK_DIM,
    };
    match icon {
        Icon::Glyph(glyph) => cx.glyph(*glyph, center, style),
        Icon::Shell { path, fallback } => match icons.bitmap(cx.dc, path) {
            Some(bitmap) => {
                draw_bitmap(cx, &bitmap, (x, y, layout::ICON, layout::ICON));
                Ok(())
            }
            None => cx.glyph(*fallback, center, style),
        },
    }
}

fn draw_bitmap(cx: &DrawCx<'_>, bitmap: &ID2D1Bitmap1, rect: (f32, f32, f32, f32)) {
    let dest = rect_f(rect);
    // SAFETY: drawn between BeginDraw and EndDraw on the live context; `dest` outlives the call.
    unsafe {
        cx.dc.DrawBitmap(
            bitmap,
            Some(&raw const dest),
            cx.alpha,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
    }
}

/// The return arrow that marks the row Enter runs, centred on `(x, mid)`.
fn draw_enter(cx: &DrawCx<'_>, (x, mid): (f32, f32)) -> Result<()> {
    let stroke = Stroke {
        width: 1.4,
        color: theme::INK_DIM,
    };
    let (right, left) = (x + 5.0, x - 5.0);
    cx.line((right, mid - 4.0), (right, mid + 2.0), stroke)?;
    cx.line((right, mid + 2.0), (left, mid + 2.0), stroke)?;
    cx.line((left, mid + 2.0), (left + 4.0, mid - 2.0), stroke)?;
    cx.line((left, mid + 2.0), (left + 4.0, mid + 6.0), stroke)
}

fn draw_message(cx: &DrawCx<'_>, message: &str, rect: (f32, f32, f32, f32)) -> Result<()> {
    let (left, top, width, height) = rect;
    let text = Layout::trimmed(message, row_face(), width - 2.0 * layout::ROW_PAD)?;
    text.draw(
        cx,
        (
            left + (width - text.width()) / 2.0,
            top + (height - text.height()) / 2.0,
        ),
        theme::INK_DIM,
    )
}

fn draw_strip(cx: &DrawCx<'_>, view: &View<'_>, slots: usize) -> Result<()> {
    let Some((text, tone)) = view.strip else {
        return Ok(());
    };
    let (_, top, width, height) = layout::strip_rect(slots);
    let color = match tone {
        Tone::Normal => theme::INK_DIM,
        Tone::Danger => theme::DANGER,
    };
    let text_layout = Layout::trimmed(text, strip_face(), width - 2.0 * layout::PAD_X)?;
    text_layout.draw(
        cx,
        (layout::PAD_X, top + (height - text_layout.height()) / 2.0),
        color,
    )
}

/// The wavy edge along the bottom of the panel, the notch's Island shape at DIP scale.
fn draw_wave(cx: &DrawCx<'_>, slots: usize) -> Result<()> {
    let (x0, x1) = (layout::WAVE_INSET, layout::WIDTH - layout::WAVE_INSET);
    let y = layout::panel_height(slots) - layout::WAVE_H / 2.0;
    let k = TAU / theme::WAVE_LENGTH;
    let at = |x: f32| (x, y - theme::WAVE_AMPLITUDE * (k * (x - x0)).sin());
    let stroke = Stroke {
        width: theme::WAVE_STROKE,
        color: theme::PILL_LINE,
    };
    let mut from = at(x0);
    let mut x = x0;
    while x < x1 {
        let next = (x + WAVE_STEP).min(x1);
        let to = at(next);
        cx.line(from, to, stroke)?;
        from = to;
        x = next;
    }
    Ok(())
}

fn row_face() -> Face {
    Face::body(ROW_PX).weighted(400)
}

fn source_face() -> Face {
    Face::body(SOURCE_PX).weighted(400)
}

fn chip_face() -> Face {
    Face::body(CHIP_PX).weighted(500)
}

fn strip_face() -> Face {
    Face::body(STRIP_PX).weighted(400)
}

fn rect_f((left, top, width, height): (f32, f32, f32, f32)) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}
