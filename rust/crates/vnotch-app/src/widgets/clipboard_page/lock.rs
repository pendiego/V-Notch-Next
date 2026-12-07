//! The Private lock screen (`LockPanel`): the PIN field with its dots, the unlock button, the step
//! hint and the Change PIN and Forgot PIN links.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::Result;
#[cfg(windows)]
use windows::core::Result;

use super::canvas::{Canvas, Edge};
use super::layout::{Button, FAINT, Hit, MUTED, PAGE_WIDTH, SECONDARY, ZONE};
use super::panels::{Btn, Tone, button_row, caret, para, row_width, text};
use super::{Focus, State};
use crate::draw::{Anchor, Color};
use crate::i18n;
use crate::theme;
use crate::tray_icon_data as glyph;

const CENTER_X: f32 = PAGE_WIDTH / 2.0;
const BOX_WIDTH: f32 = 220.0;
const BOX_HEIGHT: f32 = 36.0;
/// Distance between PIN dots: a 10 DIP dot with 4.5 DIPs on both sides.
const DOT_STEP: f32 = 19.0;
const FORGOT_HEIGHT: f32 = 23.0;
const BACK_HEIGHT: f32 = 28.0;
const BOX_FILL: Color = theme::FIELD;
const BOX_EDGE: Color = theme::HAIRLINE;
const UNLOCK_INK: Color = Color(0x12, 0x12, 0x16, 255);

/// What the screen shows besides the PIN row.
#[derive(Clone, Copy)]
struct Shape {
    /// The passcode exists: Forgot PIN is offered.
    forgot: bool,
    /// The first of two PIN entries is stored: Change PIN is offered.
    back: bool,
}

impl Shape {
    /// The height of the stack, which is centred in the strip.
    fn height(self) -> f32 {
        let mut height = 14.0 + 20.0 + 14.0 + 10.0 + 21.0 + 12.0 + BOX_HEIGHT + 8.0 + 16.0;
        if self.back {
            height += 6.0 + BACK_HEIGHT;
        }
        if self.forgot {
            height += 6.0 + FORGOT_HEIGHT;
        }
        height
    }
}

/// Draws the lock screen over the strip; `has_passcode` tells the unlock from the create flow.
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
pub(super) fn draw_lock(c: &Canvas<'_, '_>, st: &State, has_passcode: bool) -> Result<()> {
    c.region(ZONE, Hit::Panel);
    let shape = Shape {
        forgot: has_passcode,
        back: !has_passcode && st.lock.first.is_some(),
    };
    let mut y = ZONE.1 + (ZONE.3 - shape.height()) / 2.0;
    c.glyph(
        glyph::LOCK,
        (CENTER_X, y + 14.0 + 10.0),
        20.0,
        Color(255, 255, 255, 0xE5),
    )?;
    y += 14.0 + 20.0 + 14.0 + 10.0;
    let title = i18n::tr(if has_passcode {
        "clipboard.locked"
    } else {
        "clipboard.setPin"
    });
    text(
        c,
        (&title, 17.0, Color::WHITE),
        (CENTER_X, y + 10.5),
        Anchor::Center,
    )?;
    y += 21.0 + 12.0;
    draw_pin_row(c, st, y)?;
    y += BOX_HEIGHT + 8.0;
    draw_hint(c, st, has_passcode, y)?;
    y += 16.0;
    if shape.back {
        y += 6.0;
        draw_back(c, st, y)?;
        y += BACK_HEIGHT;
    }
    if shape.forgot {
        draw_forgot(c, st, y + 6.0)?;
    }
    Ok(())
}

/// The PIN box with its dots and caret, and the round unlock button beside it.
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
fn draw_pin_row(c: &Canvas<'_, '_>, st: &State, top: f32) -> Result<()> {
    let rect = (CENTER_X - BOX_WIDTH / 2.0, top, BOX_WIDTH, BOX_HEIGHT);
    c.fill(rect, BOX_HEIGHT / 2.0, BOX_FILL)?;
    c.outline(
        rect,
        BOX_HEIGHT / 2.0,
        Edge {
            width: 1.0,
            color: BOX_EDGE,
        },
    )?;
    c.region(rect, Hit::Button(Button::PinBox));
    let middle = top + BOX_HEIGHT / 2.0;
    let left = CENTER_X - DOT_STEP * 3.0;
    for index in 0..st.lock.pin.chars() {
        let x = left + DOT_STEP * index as f32 + DOT_STEP / 2.0;
        c.circle((x, middle), 5.0, Color::WHITE)?;
    }
    if st.focus == Focus::Pin && !st.lock.busy {
        caret(
            c,
            left + DOT_STEP * st.lock.pin.chars() as f32,
            middle,
            22.0,
        )?;
    }
    let unlock = (rect.0 + BOX_WIDTH + 8.0, top, BOX_HEIGHT, BOX_HEIGHT);
    let hovered = st.hover == Some(Hit::Button(Button::Unlock));
    let fill = if hovered {
        Color(0xE5, 0xE5, 0xEA, 255)
    } else {
        Color::WHITE
    };
    c.fill(unlock, BOX_HEIGHT / 2.0, fill)?;
    let ink = if st.lock.busy { FAINT } else { UNLOCK_INK };
    c.glyph(glyph::ARROW, (unlock.0 + 18.0, middle), 16.0, ink)?;
    c.region(unlock, Hit::Button(Button::Unlock));
    Ok(())
}

/// The hint line: a refused PIN, or what the current step asks for (`UpdatePinStep`).
fn draw_hint(c: &Canvas<'_, '_>, st: &State, has_passcode: bool, top: f32) -> Result<()> {
    let step = if has_passcode {
        "clipboard.enterPin"
    } else if st.lock.first.is_none() {
        "clipboard.createStep"
    } else {
        "clipboard.confirmStep"
    };
    let hint = st.lock.hint.clone().unwrap_or_else(|| i18n::tr(step));
    let wrapped = para(&hint, 12.0, MUTED, true);
    c.paragraph(&wrapped, (CENTER_X - 220.0, top, 440.0, 16.0))
}

/// The Change PIN button of the confirm step.
fn draw_back(c: &Canvas<'_, '_>, st: &State, top: f32) -> Result<()> {
    let items = [Btn::new(
        i18n::tr("clipboard.pinBack"),
        Button::PinBack,
        Tone::Plain,
    )];
    let width = row_width(c, &items)?;
    button_row(
        c,
        st.hover,
        (CENTER_X + width / 2.0, top, BACK_HEIGHT),
        &items,
    )
}

/// The Forgot PIN link.
fn draw_forgot(c: &Canvas<'_, '_>, st: &State, top: f32) -> Result<()> {
    let label = i18n::tr("clipboard.forgotPin");
    let hovered = st.hover == Some(Hit::Button(Button::ForgotPin));
    let ink = if hovered { SECONDARY } else { MUTED };
    let width = text(
        c,
        (&label, 11.0, ink),
        (CENTER_X, top + FORGOT_HEIGHT / 2.0),
        Anchor::Center,
    )?;
    let rect = (
        CENTER_X - width / 2.0 - 6.0,
        top,
        width + 12.0,
        FORGOT_HEIGHT,
    );
    c.region(rect, Hit::Button(Button::ForgotPin));
    Ok(())
}
