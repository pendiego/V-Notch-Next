//! The shelf's count: a translucent capsule with a tray icon and the number of files, at the pill's left end (after a
//! status chip when one shows). It is left out when there is no room beside the clock.

use crate::widgets::canvas::shim::{RectF, Result};

use crate::draw::{Anchor, Color, FitText, TextOptions, Weight};
use crate::icons::Viewbox;
use crate::widgets::canvas::Canvas;
use crate::widgets::idle_pill;
use crate::widgets::pill_layout::{INSET_DIP, font_dip, mid_y};
use crate::widgets::pill_width::PillContent;

/// Side of the status chip's glyph slot, in DIPs; the shelf chip starts after it.
const GLYPH_SLOT_DIP: f32 = 18.0;
/// Gap between that glyph and the shelf chip, in DIPs.
const GLYPH_GAP_DIP: f32 = 11.5;
/// Height of the capsule, in DIPs.
const HEIGHT_DIP: f32 = 20.5;
/// Space between the capsule's left edge and the icon, in DIPs.
const PAD_LEFT_DIP: f32 = 8.3;
/// Space between the count and the capsule's right edge, in DIPs.
const PAD_RIGHT_DIP: f32 = 6.9;
/// Font size of the count, in DIPs (smaller than the clock's, as the reference's digits are).
const COUNT_DIP: f32 = 11.3;
/// Gap between the icon and the count, in DIPs.
const ICON_GAP_DIP: f32 = 2.4;
/// The count sits this far above the capsule's middle, in DIPs (digits sit high in the capsule).
const COUNT_LIFT_DIP: f32 = 0.9;
/// One unit of the icon's 24 unit canvas, in DIPs.
const ICON_UNIT_DIP: f32 = 0.51;
/// Width of the icon's outline, in its canvas units.
const ICON_STROKE: f32 = 1.4;
/// Width of the icon on its canvas, in units (`drawer` spans x 3..21).
const ICON_WIDTH_UNITS: f32 = 18.0;
/// Ink of the capsule: the raised surface.
fn capsule() -> Color {
    crate::theme::surface_2()
}
fn ink() -> Color {
    crate::theme::ink()
}
/// A tray, on a 256 unit canvas.
const TRAY: &str = "M208 32H48a16 16 0 0 0-16 16v160a16 16 0 0 0 16 16h160a16 16 0 0 0 16-16V48a16 16 0 0 0-16-16m0 16v104h-28.7a15.86 15.86 0 0 0-11.3 4.69L148.69 176h-41.38L88 156.69A15.86 15.86 0 0 0 76.69 152H48V48Zm0 160H48v-40h28.69L96 187.31a15.86 15.86 0 0 0 11.31 4.69h41.38a15.86 15.86 0 0 0 11.31-4.69L179.31 168H208z";

fn block<'a>(label: &'a str, scale: f32) -> FitText<'a> {
    let size = font_dip(COUNT_DIP) * scale;
    FitText {
        text: label,
        size,
        line_height: size * 1.3,
        weight: Weight::PillText,
        color: ink(),
        centered: false,
    }
}

fn capsule_width(cx: &dyn Canvas, text: &FitText<'_>) -> Result<f32> {
    let icon_width = ICON_UNIT_DIP * ICON_WIDTH_UNITS;
    Ok(PAD_LEFT_DIP + icon_width + ICON_GAP_DIP + cx.text_width(text)? / cx.scale() + PAD_RIGHT_DIP)
}

/// Where the capsule starts from the pill's left end: after the status chip's glyph when one shows (`beside_chip`).
fn left_dip(beside_chip: bool) -> f32 {
    if beside_chip {
        INSET_DIP + GLYPH_SLOT_DIP + GLYPH_GAP_DIP
    } else {
        INSET_DIP
    }
}

/// Reach of the shelf chip with `count` files from the pill's left end, inset included, in DIPs; 0 when the chip
/// would be left out of a `PillContent::Shelf` wide pill.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn reach(cx: &dyn Canvas, count: usize, beside_chip: bool) -> Result<f32> {
    let s = cx.scale();
    let label = count_label(count);
    let text = block(&label, s);
    let width = capsule_width(cx, &text)?;
    let clock = idle_pill::clock_width(cx)?;
    let max = PillContent::Shelf.width_dip() as f32;
    let area = RectF {
        left: 0.0,
        top: 0.0,
        right: max * s,
        bottom: 0.0,
    };
    let room = idle_pill::clearance_before(area, s, left_dip(beside_chip) * s, clock);
    if room + 0.01 < width * s {
        return Ok(0.0);
    }
    Ok(left_dip(beside_chip) + width)
}

/// Draws the shelf chip with `count` files in the folded pill `area` (window pixels). Nothing is drawn when the chip
/// would touch the centred row, `centre` DIPs wide.
///
/// # Errors
/// Returns the failing painter call.
pub fn draw(cx: &dyn Canvas, area: RectF, count: usize, beside_chip: bool, centre: f32) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let label = count_label(count);
    let text = block(&label, s);
    let left = area.left + left_dip(beside_chip) * s;
    let width = capsule_width(cx, &text)?;
    if idle_pill::clearance_before(area, s, left, centre) + 0.01 < width * s {
        return Ok(());
    }
    let height = HEIGHT_DIP * s;
    cx.rounded_rect(
        (left, mid - height / 2.0, width * s, height),
        height / 2.0,
        capsule(),
    )?;
    let icon_left = left + PAD_LEFT_DIP * s;
    draw_tray(cx, icon_left, mid)?;
    let text_x = icon_left + (ICON_UNIT_DIP * ICON_WIDTH_UNITS + ICON_GAP_DIP) * s;
    let options = TextOptions {
        anchor: Anchor::Left,
        italic: false,
        max_width: None,
    };
    cx.text_with(&text, (text_x, mid - COUNT_LIFT_DIP * s), options)
        .map(|_| ())
}

/// The count as shown: the number, or `99+` from a hundred.
fn count_label(count: usize) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

/// The tray icon, its left edge at `left` and its centre on `mid`.
fn draw_tray(cx: &dyn Canvas, left: f32, mid: f32) -> Result<()> {
    let size = ICON_UNIT_DIP * ICON_WIDTH_UNITS * cx.scale();
    let view = Viewbox {
        canvas: (256.0, 256.0),
        dest: (left, mid - size / 2.0, size, size),
    };
    cx.icon_canvas(TRAY, &view, ink())
}
