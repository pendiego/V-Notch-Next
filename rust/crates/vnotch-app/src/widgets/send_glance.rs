//! The folded pill while a tray item goes to a phone over LocalSend (board `Pill/send-*`): the download card's frame,
//! width and text column, a 24 DIP chip with the state glyph (phone = waiting, arrow = sending, check = sent, cross =
//! failed), and words that repeat the state, so no state rests on colour alone.

use crate::widgets::canvas::shim::{D2D_RECT_F, Result};

use super::canvas::Canvas;
use super::pill_layout::{INSET_DIP, mid_y};
use crate::draw::{Anchor, Color, FitText, TextOptions, Weight};
use crate::localsend::{SendPill, SendState};
use crate::{i18n, icon_data, theme};

/// The state chip's diameter, in DIPs.
const CHIP_DIP: f32 = 24.0;
/// The glyph box inside the chip, in DIPs.
const GLYPH_DIP: f32 = 12.0;
/// Between groups, in DIPs.
const GAP_DIP: f32 = 12.0;
/// Between an icon and its word, in DIPs.
const GAP_IN_DIP: f32 = 6.0;
/// Device name and messages (body role).
const BODY_DIP: f32 = 12.5;
/// "Waiting" and the percent (caption role).
const CAPTION_DIP: f32 = 10.5;
/// The two-line progress state: the name sits this far above the middle, the bar's top this far below.
const LINE_UP_DIP: f32 = 3.0;
const BAR_DOWN_DIP: f32 = 4.5;
const BAR_DIP: f32 = 3.0;
/// The waiting dots: radius, pitch and the width of the three.
const DOT_R_DIP: f32 = 2.0;
const DOT_PITCH_DIP: f32 = 6.0;
const DOTS_DIP: f32 = 16.0;
/// Arrow up onto a tray, on a 24 unit canvas.
const SEND: &str = "M12 15V3 M6 9l6-6 6 6 M19 21H5";
const CHECK: &str = "M5,12.5 L10,17.5 L19,7.5";
const CROSS: &str = "M7,7 L17,17 M17,7 L7,17";

/// Draws `pill` in the folded pill `area` (window pixels).
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
#[allow(
    clippy::too_many_lines,
    reason = "the four board states side by side, each a few calls"
)]
pub fn draw(cx: &dyn Canvas, area: D2D_RECT_F, pill: &SendPill) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let chip = (area.left + (INSET_DIP + CHIP_DIP / 2.0) * s, mid);
    cx.circle(chip, CHIP_DIP / 2.0 * s, theme::SURFACE_2)?;
    let g = GLYPH_DIP * s;
    let glyph = (chip.0 - g / 2.0, chip.1 - g / 2.0, g, g);
    let name_x = area.left + (INSET_DIP + CHIP_DIP + GAP_DIP) * s;
    let right = area.right - INSET_DIP * s;
    let accent = theme::accent();
    match pill.state {
        SendState::Waiting => {
            cx.icon(icon_data::DEV_PHONE, glyph, theme::INK)?;
            let word = i18n::tr("clipboard.sendWaitingShort");
            let word_w = cx.text_width(&caption(&word, s))?;
            let dots_x = right - word_w - (GAP_IN_DIP + DOTS_DIP) * s;
            for i in 0..3u8 {
                let x = dots_x + (DOT_R_DIP + DOT_PITCH_DIP * f32::from(i)) * s;
                cx.circle((x, mid), DOT_R_DIP * s, accent)?;
            }
            text(cx, &caption(&word, s), (right, mid), (Anchor::Right, None))?;
            body(
                cx,
                &pill.alias,
                (name_x, mid),
                dots_x - GAP_DIP * s - name_x,
            )
        }
        SendState::Progress(pct) => {
            cx.icon_stroke(SEND, glyph, (1.3 * s, accent))?;
            let line = mid - LINE_UP_DIP * s;
            let label = format!("{pct}%");
            let pct_w = text(
                cx,
                &caption(&label, s),
                (right, line),
                (Anchor::Right, None),
            )?;
            body(
                cx,
                &pill.alias,
                (name_x, line),
                right - pct_w - GAP_DIP * s - name_x,
            )?;
            let bar = (name_x, mid + BAR_DOWN_DIP * s, right - name_x, BAR_DIP * s);
            cx.rounded_rect(bar, bar.3 / 2.0, theme::TRACK)?;
            let fill = (bar.2 * f32::from(pct.min(100)) / 100.0).max(bar.3);
            cx.rounded_rect((bar.0, bar.1, fill, bar.3), bar.3 / 2.0, accent)
        }
        SendState::Done => {
            cx.icon_stroke(CHECK, glyph, (1.6 * s, theme::OK))?;
            let message = i18n::tr("clipboard.sendDone").replace("{0}", &pill.alias);
            body(cx, &message, (name_x, mid), right - name_x)
        }
        SendState::Failed => {
            cx.icon_stroke(CROSS, glyph, (1.6 * s, theme::DANGER))?;
            let message = i18n::tr("clipboard.sendFailed").replace("{0}", &pill.alias);
            body(cx, &message, (name_x, mid), right - name_x)
        }
    }
}

fn caption(text: &str, s: f32) -> FitText<'_> {
    line(text, CAPTION_DIP * s, theme::INK_DIM)
}

fn line(text: &str, size: f32, color: Color) -> FitText<'_> {
    FitText {
        text,
        size,
        line_height: size * 1.3,
        weight: Weight::Regular,
        color,
        centered: false,
    }
}

/// Body text from `origin`, elided to `room` pixels.
fn body(cx: &dyn Canvas, value: &str, origin: (f32, f32), room: f32) -> Result<()> {
    let block = line(value, BODY_DIP * cx.scale(), theme::INK);
    text(cx, &block, origin, (Anchor::Left, Some(room.max(0.0)))).map(|_| ())
}

fn text(
    cx: &dyn Canvas,
    block: &FitText<'_>,
    at: (f32, f32),
    (anchor, max_width): (Anchor, Option<f32>),
) -> Result<f32> {
    let options = TextOptions {
        anchor,
        italic: false,
        max_width,
    };
    cx.text_with(block, at, options)
}
