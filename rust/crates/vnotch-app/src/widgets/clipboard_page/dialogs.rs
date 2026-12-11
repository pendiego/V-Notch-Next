//! The modal dialogs over the whole page: delete confirmation and the new label editor.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::Result;
#[cfg(windows)]
use windows::core::Result;

use super::canvas::{Canvas, Edge};
use super::field::Field;
use super::layout::{
    Button, CARD_FILL_HOVER, DESTRUCTIVE, Hit, PAGE_HEIGHT, PAGE_WIDTH, Rect, SECONDARY,
};
use super::panels::{Btn, Tone, button_row, input_box, para, text};
use super::{Dialog, Focus, State};
use crate::draw::{Anchor, Color};
use crate::i18n;

/// Width of both dialog boxes: `MaxWidth` 440 and 420.
const DELETE_WIDTH: f32 = 440.0;
const LABEL_WIDTH: f32 = 420.0;
const BUTTON_HEIGHT: f32 = 30.0;

/// Dims the page and records the backdrop that cancels the dialog.
fn backdrop(c: &Canvas<'_, '_>, alpha: u8) -> Result<()> {
    let rect = (0.0, 0.0, PAGE_WIDTH, PAGE_HEIGHT);
    c.fill(rect, 0.0, Color(0, 0, 0, alpha))?;
    c.region(rect, Hit::Backdrop);
    Ok(())
}

/// The box of a dialog: `width` wide and `height` tall, centred on the page.
fn dialog_box(c: &Canvas<'_, '_>, (width, height): (f32, f32), edge: Edge) -> Result<Rect> {
    let rect = (
        (PAGE_WIDTH - width) / 2.0,
        (PAGE_HEIGHT - height) / 2.0,
        width,
        height,
    );
    c.fill(rect, 18.0, CARD_FILL_HOVER)?;
    c.outline(rect, 18.0, edge)?;
    c.region(rect, Hit::Panel);
    Ok(rect)
}

/// Draws the open dialog, if any.
pub(super) fn draw_dialog(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
    match &st.dialog {
        Some(Dialog::Delete { ids, empty_tray }) => draw_delete(c, st, (ids.len(), *empty_tray)),
        Some(Dialog::Label { name, error, busy }) => draw_label(c, st, (name, *error, *busy)),
        None => Ok(()),
    }
}

/// Delete or Empty tray confirmation (`DeleteConfirmationPanel`).
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
fn draw_delete(c: &Canvas<'_, '_>, st: &State, (count, empty_tray): (usize, bool)) -> Result<()> {
    backdrop(c, 0x8A)?;
    let key = if empty_tray {
        "clipboard.emptyTrayConfirm"
    } else {
        "clipboard.deleteConfirm"
    };
    let message = i18n::tr(key).replace("{0}", &count.to_string());
    let p = para(&message, 13.0, Color::WHITE, false);
    let text_width = DELETE_WIDTH - 36.0;
    let text_height = c.paragraph_height(&p, text_width)?;
    let height = 16.0 + text_height + 14.0 + BUTTON_HEIGHT + 16.0;
    let edge = Edge {
        width: 1.8,
        color: Color(0xFF, 0x45, 0x3A, 0x55),
    };
    let rect = dialog_box(c, (DELETE_WIDTH, height), edge)?;
    c.paragraph(&p, (rect.0 + 18.0, rect.1 + 16.0, text_width, text_height))?;
    let confirm = i18n::tr(if empty_tray {
        "clipboard.emptyTray"
    } else {
        "clipboard.delete"
    });
    let items = [
        Btn::new(
            i18n::tr("clipboard.cancel"),
            Button::ConfirmCancel,
            Tone::Plain,
        ),
        Btn::new(confirm, Button::ConfirmYes, Tone::Destructive),
    ];
    let line = (
        rect.0 + rect.2 - 18.0,
        rect.1 + 16.0 + text_height + 14.0,
        BUTTON_HEIGHT,
    );
    button_row(c, st.hover, line, &items)?;
    Ok(())
}

/// The editor of a new label (`LabelEditorPanel`).
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
fn draw_label(
    c: &Canvas<'_, '_>,
    st: &State,
    (name, error, busy): (&Field, Option<&str>, bool),
) -> Result<()> {
    backdrop(c, 0xB0)?;
    let inner = LABEL_WIDTH - 36.0;
    let hint = i18n::tr("clipboard.labelHint");
    let hint_p = para(&hint, 12.0, SECONDARY, false);
    let hint_height = c.paragraph_height(&hint_p, inner)?;
    let message = error.map(i18n::tr);
    let error_p = message
        .as_deref()
        .map(|m| para(m, 12.0, DESTRUCTIVE, false));
    let error_height = match &error_p {
        Some(p) => 8.0 + c.paragraph_height(p, inner)?,
        None => 0.0,
    };
    let height = 16.0 + 20.0 + 6.0 + hint_height + 14.0 + 34.0 + error_height + 14.0 + 32.0 + 16.0;
    let edge = Edge {
        width: 1.0,
        color: Color(255, 255, 255, 0x30),
    };
    let rect = dialog_box(c, (LABEL_WIDTH, height), edge)?;
    let left = rect.0 + 18.0;
    let mut y = rect.1 + 16.0;
    text(
        c,
        (&i18n::tr("clipboard.addLabel"), 15.0, Color::WHITE),
        (left, y + 10.0),
        Anchor::Left,
    )?;
    y += 26.0;
    c.paragraph(&hint_p, (left, y, inner, hint_height))?;
    y += hint_height + 14.0;
    let field = (left, y, inner, 34.0);
    input_box(
        c,
        field,
        name,
        (&i18n::tr("clipboard.labelName"), st.focus == Focus::Label),
    )?;
    c.region(field, Hit::Button(Button::LabelField));
    y += 34.0;
    if let Some(p) = &error_p {
        c.paragraph(p, (left, y + 8.0, inner, error_height - 8.0))?;
        y += error_height;
    }
    let save_tone = if busy { Tone::Disabled } else { Tone::Accent };
    let items = [
        Btn::new(
            i18n::tr("clipboard.cancel"),
            Button::LabelCancel,
            Tone::Quiet,
        ),
        Btn::new(
            i18n::tr("clipboard.createLabel"),
            Button::LabelSave,
            save_tone,
        ),
    ];
    button_row(
        c,
        st.hover,
        (rect.0 + rect.2 - 18.0, y + 14.0, 32.0),
        &items,
    )
}
