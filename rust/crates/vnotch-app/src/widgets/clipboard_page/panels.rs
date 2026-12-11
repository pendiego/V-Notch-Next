//! Panels over the card strip (`DetailPanel`, `ApprovalPanel`, `StatusPanel`): the entry details,
//! the category choices, the Reset Private confirmation, the large-copy approval and the status
//! toast, plus the button row they share.

use vnotch_core::clipboard::model::ClipboardCapture;
#[cfg(windows)]
use windows::core::Result;

use super::canvas::Paragraph;
#[cfg(windows)]
use super::canvas::{Canvas, Edge, Label};
#[cfg(windows)]
use super::field::Field;
use super::layout::{BUTTON_FILL, BUTTON_INK, Button, DESTRUCTIVE, HOVER_FILL, Rect, SECONDARY, ZONE, accent, accent_subtle};
#[cfg(windows)]
use super::layout::{BODY_INK, Hit, MUTED, OVERLAY_FILL, PAGE_WIDTH};
use super::ClipboardPage;
#[cfg(windows)]
use super::{Panel, State, category_label};
#[cfg(windows)]
use super::dialogs;
#[cfg(windows)]
use crate::clipboard_bitmaps::upload;
use crate::clipboard_feed::naming;
use crate::draw::Color;
#[cfg(windows)]
use crate::draw::Anchor;
use crate::i18n;
use crate::theme;

/// Inner padding of the details panel.
const PAD: f32 = 16.0;
/// Height of the buttons in a panel's button row.
const BUTTON_HEIGHT: f32 = 30.0;
/// Gap between buttons of one row.
const BUTTON_GAP: f32 = 8.0;
/// Content area of the details and category panels: above the button row.
pub(super) const CONTENT: Rect = (
    ZONE.0 + PAD,
    ZONE.1 + PAD,
    ZONE.2 - 2.0 * PAD,
    ZONE.3 - 2.0 * PAD - BUTTON_HEIGHT - 10.0,
);
/// Width of the Reset Private form (`MaxWidth="500"` less the 18 DIP padding on both sides).
const RESET_WIDTH: f32 = 464.0;
/// Widest line of the approval text (`MaxWidth="460"`).
const APPROVAL_TEXT: f32 = 460.0;
/// Widest status toast (`MaxWidth="420"`).
const STATUS_WIDTH: f32 = 420.0;
const PANEL_FILL: Color = theme::CARD_HOVER;
const PANEL_EDGE: Color = theme::HAIRLINE;
const INPUT_EDGE: Color = theme::HAIRLINE;
const FIELD_FILL: Color = theme::FIELD;
const DETAIL_INK: Color = theme::INK;
const PLACEHOLDER: Color = Color(255, 255, 255, 0x8A);

/// How a button of a row looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Plain,
    Accent,
    Destructive,
    Quiet,
    Disabled,
}

/// A button of a row.
pub(super) struct Btn {
    pub label: String,
    pub button: Button,
    pub tone: Tone,
}

impl Btn {
    pub(super) fn new(label: String, button: Button, tone: Tone) -> Self {
        Self {
            label,
            button,
            tone,
        }
    }
}

fn tone_colors(tone: Tone, hovered: bool) -> (Color, Color) {
    match (tone, hovered) {
        (Tone::Plain, false) => (BUTTON_FILL, BUTTON_INK),
        (Tone::Plain | Tone::Quiet, true) => (HOVER_FILL, Color::WHITE),
        (Tone::Accent, false) => (accent_subtle(), accent()),
        (Tone::Accent, true) => (Color(0x8E, 0xA2, 0xFF, 0x34), Color::WHITE),
        (Tone::Destructive, false) => (DESTRUCTIVE, Color::WHITE),
        (Tone::Destructive, true) => (Color(0xFF, 0x5A, 0x50, 255), Color::WHITE),
        (Tone::Quiet, false) => (Color(0, 0, 0, 0), SECONDARY),
        (Tone::Disabled, _) => (Color(255, 255, 255, 0x14), Color(255, 255, 255, 0x60)),
    }
}

/// Width of `items` laid out side by side.
#[cfg(windows)]
pub(super) fn row_width(c: &Canvas<'_, '_>, items: &[Btn]) -> Result<f32> {
    let mut total = BUTTON_GAP * items.len().saturating_sub(1) as f32;
    for item in items {
        total += c.button_width(&item.label)?;
    }
    Ok(total)
}

/// Draws `items` right-aligned to `at.0` at top `at.1` and height `at.2`.
#[cfg(windows)]
pub(super) fn button_row(
    c: &Canvas<'_, '_>,
    hover: Option<Hit>,
    at: (f32, f32, f32),
    items: &[Btn],
) -> Result<()> {
    let mut x = at.0;
    for item in items.iter().rev() {
        let width = c.button_width(&item.label)?;
        x -= width;
        let hovered = hover == Some(Hit::Button(item.button));
        let colors = tone_colors(item.tone, hovered);
        let hit = if item.tone == Tone::Disabled {
            Hit::Panel
        } else {
            Hit::Button(item.button)
        };
        c.button((x, at.1, width, at.2), &item.label, colors, hit)?;
        x -= BUTTON_GAP;
    }
    Ok(())
}

/// A single line of text in one style; returns its width.
#[cfg(windows)]
pub(super) fn text(
    c: &Canvas<'_, '_>,
    (text, size, color): (&str, f32, Color),
    at: (f32, f32),
    anchor: Anchor,
) -> Result<f32> {
    c.label(&Label { text, size, color }, at, anchor)
}

/// A wrapped paragraph of the tray's usual build.
pub(super) fn para(text: &str, size: f32, color: Color, centered: bool) -> Paragraph<'_> {
    Paragraph {
        text,
        size,
        line_height: size + 4.0,
        color,
        centered,
    }
}

/// A text caret of the input fields.
#[cfg(windows)]
pub(super) fn caret(c: &Canvas<'_, '_>, x: f32, middle: f32, height: f32) -> Result<()> {
    c.fill((x, middle - height / 2.0, 1.5, height), 0.75, accent())
}

/// A rounded input box with its text, placeholder and caret.
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
#[cfg(windows)]
pub(super) fn input_box(
    c: &Canvas<'_, '_>,
    rect: Rect,
    field: &Field,
    (placeholder, editing): (&str, bool),
) -> Result<()> {
    c.fill(rect, rect.3 / 2.0, FIELD_FILL)?;
    c.outline(
        rect,
        rect.3 / 2.0,
        Edge {
            width: 1.0,
            color: INPUT_EDGE,
        },
    )?;
    let middle = rect.1 + rect.3 / 2.0;
    let left = rect.0 + 12.0;
    let width = if field.is_empty() {
        if !editing {
            text(
                c,
                (placeholder, 12.5, PLACEHOLDER),
                (left, middle),
                Anchor::Left,
            )?;
        }
        0.0
    } else {
        let clipped = (left, rect.1, rect.2 - 24.0, rect.3);
        c.clip(clipped, || {
            text(
                c,
                (field.text(), 12.5, Color::WHITE),
                (left, middle),
                Anchor::Left,
            )
        })?
        .min(rect.2 - 24.0)
    };
    if editing {
        caret(c, left + width, middle, 15.0)?;
    }
    Ok(())
}

/// The panel surface over the strip.
#[cfg(windows)]
fn panel_surface(c: &Canvas<'_, '_>, rect: Rect, fill: Color, edge: Color) -> Result<()> {
    c.fill(rect, 18.0, fill)?;
    c.outline(
        rect,
        18.0,
        Edge {
            width: 1.0,
            color: edge,
        },
    )?;
    c.region(rect, Hit::Panel);
    Ok(())
}

impl ClipboardPage {
    /// Frame work before drawing that changes the panel: uploads the details picture and keeps the
    /// scroll inside the text.
    #[cfg(windows)]
    pub(super) fn prepare_panel(&self, c: &Canvas<'_, '_>) -> Result<()> {
        let mut st = self.state.borrow_mut();
        let Some(Panel::Details {
            text: body,
            image,
            bitmap,
            scroll,
            ..
        }) = st.panel.as_mut()
        else {
            return Ok(());
        };
        if let Some(picture) = image.take() {
            *bitmap = upload(c.cx.dc, &picture)
                .ok()
                .map(|uploaded| (uploaded, (picture.width, picture.height)));
        }
        if bitmap.is_none() {
            let height = c.paragraph_height(&para(body, 13.0, DETAIL_INK, false), CONTENT.2)?;
            *scroll = scroll.min((height - CONTENT.3).max(0.0));
        }
        Ok(())
    }
}

/// Draws every panel, the status toast, the dialogs and the card menu in their stacking order.
#[cfg(windows)]
pub(super) fn draw_panels(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
    match &st.panel {
        Some(Panel::Details { .. }) => draw_details(c, st)?,
        Some(Panel::Groups { selected, .. }) => draw_groups(c, st, selected)?,
        Some(Panel::Reset { confirm, busy }) => draw_reset(c, st, (confirm, *busy))?,
        None => {}
    }
    draw_approval(c, st)?;
    draw_status(c, st)?;
    dialogs::draw_dialog(c, st)
}

fn close_button() -> Btn {
    Btn::new(
        i18n::tr("clipboard.close"),
        Button::DetailClose,
        Tone::Plain,
    )
}

/// The details of one entry: its text or picture, and Show/Hide password, Copy and Close.
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
#[cfg(windows)]
fn draw_details(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
    let Some(Panel::Details {
        id,
        text: body,
        bitmap,
        sensitive,
        scroll,
        ..
    }) = &st.panel
    else {
        return Ok(());
    };
    panel_surface(c, ZONE, PANEL_FILL, PANEL_EDGE)?;
    if let Some((picture, size)) = bitmap {
        c.bitmap_fit(picture, *size, CONTENT);
    } else {
        let p = para(body, 13.0, DETAIL_INK, false);
        let height = c.paragraph_height(&p, CONTENT.2)?.max(CONTENT.3);
        c.clip(CONTENT, || {
            c.paragraph(&p, (CONTENT.0, CONTENT.1 - scroll, CONTENT.2, height))
        })?;
    }
    let mut items = Vec::new();
    if *sensitive {
        let key = if st.revealed.contains_key(id) {
            "clipboard.hidePassword"
        } else {
            "clipboard.revealPassword"
        };
        items.push(Btn::new(i18n::tr(key), Button::DetailReveal, Tone::Plain));
    }
    items.push(Btn::new(
        i18n::tr("clipboard.copy"),
        Button::DetailCopy,
        Tone::Plain,
    ));
    items.push(close_button());
    button_row(c, st.hover, button_line(), &items)
}

/// Right edge, top and height of the bottom button row of a panel.
fn button_line() -> (f32, f32, f32) {
    (
        ZONE.0 + ZONE.2 - PAD,
        ZONE.1 + ZONE.3 - PAD - BUTTON_HEIGHT,
        BUTTON_HEIGHT,
    )
}

/// Wraps check boxes of `widths` into rows no wider than 450 DIPs (`MaxWidth="450"`).
fn wrap_rows(widths: &[f32]) -> Vec<Vec<usize>> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut used = 0.0;
    for (index, width) in widths.iter().enumerate() {
        if rows.is_empty() || used + width > 450.0 {
            rows.push(Vec::new());
            used = 0.0;
        }
        used += width;
        if let Some(row) = rows.last_mut() {
            row.push(index);
        }
    }
    rows
}

/// The category choices of an entry (`GroupChoices`): one check box per default group and label.
#[cfg(windows)]
fn draw_groups(c: &Canvas<'_, '_>, st: &State, selected: &[String]) -> Result<()> {
    panel_surface(c, ZONE, PANEL_FILL, PANEL_EDGE)?;
    let ids = ClipboardPage::group_ids(st);
    let names: Vec<String> = ids.iter().map(|g| category_label(g, &st.labels)).collect();
    let mut cells = Vec::with_capacity(names.len());
    for name in &names {
        let label = Label {
            text: name,
            size: 13.0,
            color: Color::WHITE,
        };
        cells.push(c.measure(&label)? + 46.0);
    }
    let rows = wrap_rows(&cells);
    let block_width = rows
        .iter()
        .map(|row| row.iter().map(|i| cells[*i]).sum::<f32>())
        .fold(0.0, f32::max);
    let mut y = CONTENT.1 + (CONTENT.3 - rows.len() as f32 * 38.0) / 2.0;
    for row in &rows {
        let mut x = PAGE_WIDTH / 2.0 - block_width / 2.0;
        for &index in row {
            let checked = selected.iter().any(|g| g.eq_ignore_ascii_case(&ids[index]));
            let rect = (x, y, cells[index], 38.0);
            draw_choice(c, st, (index, &names[index], checked), rect)?;
            x += cells[index];
        }
        y += 38.0;
    }
    button_row(c, st.hover, button_line(), &[close_button()])
}

#[cfg(windows)]
fn draw_choice(
    c: &Canvas<'_, '_>,
    st: &State,
    (index, name, checked): (usize, &str, bool),
    rect: Rect,
) -> Result<()> {
    let hovered = st.hover == Some(Hit::Group(index));
    let box_rect = (rect.0 + 10.0, rect.1 + 10.0, 18.0, 18.0);
    let fill = if checked {
        Color::WHITE
    } else {
        Color(255, 255, 255, 0x18)
    };
    c.fill(box_rect, 5.0, fill)?;
    c.outline(
        box_rect,
        5.0,
        Edge {
            width: 1.0,
            color: Color(255, 255, 255, 0x40),
        },
    )?;
    let middle = rect.1 + rect.3 / 2.0;
    if checked {
        text(
            c,
            ("✓", 11.0, Color(0x12, 0x12, 0x16, 255)),
            (box_rect.0 + 9.0, middle),
            Anchor::Center,
        )?;
    }
    let ink = if hovered {
        Color::WHITE
    } else {
        Color(255, 255, 255, 0xE0)
    };
    text(c, (name, 13.0, ink), (rect.0 + 36.0, middle), Anchor::Left)?;
    c.region(rect, Hit::Group(index));
    Ok(())
}

/// Reset Private: type DELETE, then delete the Private items and the PIN (`ResetConfirmationPanel`).
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
#[cfg(windows)]
fn draw_reset(c: &Canvas<'_, '_>, st: &State, (confirm, busy): (&Field, bool)) -> Result<()> {
    let hint = i18n::tr("clipboard.typeDelete");
    let hint_p = para(&hint, 12.5, MUTED, false);
    let hint_height = c.paragraph_height(&hint_p, RESET_WIDTH)?;
    let total = 21.0 + 2.0 + hint_height + 6.0 + 36.0 + 32.0;
    let left = (PAGE_WIDTH - RESET_WIDTH) / 2.0;
    let top = ZONE.1 + (ZONE.3 - total) / 2.0;
    let surface = (left - 18.0, top - 6.0, RESET_WIDTH + 36.0, total + 12.0);
    panel_surface(
        c,
        surface,
        Color(0x11, 0x11, 0x13, 255),
        Color(255, 255, 255, 0x30),
    )?;
    text(
        c,
        (&i18n::tr("clipboard.resetTitle"), 16.0, Color::WHITE),
        (left, top + 10.5),
        Anchor::Left,
    )?;
    c.paragraph(&hint_p, (left, top + 23.0, RESET_WIDTH, hint_height))?;
    let field_top = top + 23.0 + hint_height + 6.0;
    let field = (left, field_top, RESET_WIDTH, 30.0);
    input_box(
        c,
        field,
        confirm,
        ("DELETE", st.focus == super::Focus::Reset),
    )?;
    c.region(field, Hit::Button(Button::ResetBox));
    let enabled = !busy && confirm.text().trim() == "DELETE";
    let row = field_top + 36.0;
    let quarter = RESET_WIDTH / 4.0;
    let cancel = (left, row, quarter - 5.0, 32.0);
    let cancel_hit = Hit::Button(Button::DetailClose);
    let cancel_colors = tone_colors(Tone::Plain, st.hover == Some(cancel_hit));
    c.button(
        cancel,
        &i18n::tr("clipboard.cancel"),
        cancel_colors,
        cancel_hit,
    )?;
    let tone = if enabled {
        Tone::Destructive
    } else {
        Tone::Disabled
    };
    let reset_hit = if enabled {
        Hit::Button(Button::ResetConfirm)
    } else {
        Hit::Panel
    };
    let colors = tone_colors(tone, st.hover == Some(reset_hit) && enabled);
    c.button(
        (left + quarter + 5.0, row, RESET_WIDTH - quarter - 5.0, 32.0),
        &i18n::tr("clipboard.reset"),
        colors,
        reset_hit,
    )
}

/// The text of the approval prompt for a capture of `size` bytes.
pub(super) fn approval_text(capture: &ClipboardCapture, size: i64) -> String {
    i18n::tr("clipboard.largeFile")
        .replace("{0:N1}", &naming::megabytes(size))
        .replace("{1}", &naming::approval_names(&capture.file_paths))
}

/// The prompt for a copy over the size threshold (`ApprovalPanel`).
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
#[cfg(windows)]
fn draw_approval(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
    let Some((capture, size)) = st.approvals.front() else {
        return Ok(());
    };
    panel_surface(c, ZONE, OVERLAY_FILL, Color(255, 255, 255, 0x35))?;
    let message = approval_text(capture, *size);
    let p = para(&message, 13.5, Color::WHITE, true);
    let height = c.paragraph_height(&p, APPROVAL_TEXT)?;
    let items = [
        Btn::new(
            i18n::tr("clipboard.saveCopy"),
            Button::Approve,
            Tone::Accent,
        ),
        Btn::new(i18n::tr("clipboard.skip"), Button::Skip, Tone::Plain),
    ];
    let row = row_width(c, &items)?;
    let top = ZONE.1 + (ZONE.3 - height - 16.0 - BUTTON_HEIGHT) / 2.0;
    c.paragraph(
        &p,
        (
            (PAGE_WIDTH - APPROVAL_TEXT) / 2.0,
            top,
            APPROVAL_TEXT,
            height,
        ),
    )?;
    button_row(
        c,
        st.hover,
        (
            f32::midpoint(PAGE_WIDTH, row),
            top + height + 16.0,
            BUTTON_HEIGHT,
        ),
        &items,
    )
}

/// The status toast at the bottom of the strip (`StatusPanel`).
#[cfg(windows)]
fn draw_status(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
    let Some((toast, _)) = &st.status else {
        return Ok(());
    };
    let message = &toast.text;
    let line = Label {
        text: message,
        size: 12.0,
        color: BODY_INK,
    };
    let width = (c.measure(&line)? + 22.0).min(STATUS_WIDTH);
    let p = para(message, 12.0, BODY_INK, false);
    let height = c.paragraph_height(&p, width - 22.0)? + 12.0;
    let rect = (
        (PAGE_WIDTH - width) / 2.0,
        ZONE.1 + ZONE.3 - 8.0 - height,
        width,
        height,
    );
    c.fill(rect, 18.0, OVERLAY_FILL)?;
    c.outline(
        rect,
        18.0,
        Edge {
            width: 1.0,
            color: PANEL_EDGE,
        },
    )?;
    c.paragraph(
        &p,
        (rect.0 + 11.0, rect.1 + 6.0, width - 22.0, height - 12.0),
    )?;
    Ok(())
}
