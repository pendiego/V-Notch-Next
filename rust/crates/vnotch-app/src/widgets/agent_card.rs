//! Drawing of the coding-agent ask card inside the notch: the header line, the body lines, and the buttons of the current
//! step. Positions come from the card itself (DIPs from its top-left corner); colours and type follow the notch theme.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::Result;
#[cfg(windows)]
use windows::core::Result;

use vnotch_core::agents::card::{BODY_FONT, BODY_LINE, HEADER_GAP, HEADER_HEIGHT, SIDE, Tone};

#[cfg(windows)]
use super::shell::{NotchSpace, ellipsize, text};
use crate::banner::{AgentButton, AgentCard};
use crate::draw::{Anchor, Color};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::theme;

const HEADER_FONT: f32 = 11.5;
const BUTTON_RADIUS: f32 = 8.0;
const BUTTON_SIDE_PAD: f32 = 10.0;
const ACCENT_INK: Color = Color(0x0B, 0x0B, 0x0F, 255);
const DANGER_FILL: Color = Color(0xFF, 0x5A, 0x52, 0x33);
const PLAIN_FILL: Color = Color(255, 255, 255, 0x1F);

#[cfg(windows)]
/// Draws the header, the body lines and every button of `card` in the notch `space`.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub(super) fn draw(cx: &DrawCx<'_>, space: &NotchSpace, card: &AgentCard) -> Result<()> {
    let top = card.shape.content_top;
    let inner = card.shape.width - 2.0 * SIDE;
    let header = ellipsize(&card.header, HEADER_FONT, inner as f32);
    let block = text(&header, HEADER_FONT, theme::INK_DIM, cx);
    let at = (
        space.x(SIDE as f32),
        space.y((top + HEADER_HEIGHT / 2.0) as f32),
    );
    cx.text_anchored(&block, at, Anchor::Left)?;
    for (i, line) in card.body.iter().enumerate() {
        let y = top + HEADER_HEIGHT + HEADER_GAP + BODY_LINE * (i as f64 + 0.5);
        let block = text(line, BODY_FONT as f32, theme::INK, cx);
        let at = (space.x(SIDE as f32), space.y(y as f32));
        cx.text_anchored(&block, at, Anchor::Left)?;
    }
    for button in &card.buttons {
        draw_button(cx, space, button)?;
    }
    Ok(())
}

#[cfg(windows)]
fn draw_button(cx: &DrawCx<'_>, space: &NotchSpace, button: &AgentButton) -> Result<()> {
    let r = button.rect;
    let rect = space.rect((r.x as f32, r.y as f32), (r.w as f32, r.h as f32));
    let (fill, ink) = style(button.tone, button.selected);
    cx.rounded_rect(rect, BUTTON_RADIUS * cx.scale, fill)?;
    let fit = ellipsize(
        &button.label,
        BODY_FONT as f32,
        r.w as f32 - BUTTON_SIDE_PAD,
    );
    let block = text(&fit, BODY_FONT as f32, ink, cx);
    let centre = (
        space.x((r.x + r.w / 2.0) as f32),
        space.y((r.y + r.h / 2.0) as f32),
    );
    cx.text_anchored(&block, centre, Anchor::Center)
}

/// Fill and ink of a button: the affirmative and selected ones are solid accent, refusals are tinted red.
fn style(tone: Tone, selected: bool) -> (Color, Color) {
    match (tone, selected) {
        (_, true) | (Tone::Accent, _) => (theme::accent(), ACCENT_INK),
        (Tone::Danger, false) => (DANGER_FILL, theme::DANGER),
        (Tone::Plain, false) => (PLAIN_FILL, theme::INK),
    }
}
