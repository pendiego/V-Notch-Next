//! The shelf's count: a translucent capsule with a tray icon and the number of files, between the weather glyph and
//! the clock. It is left out when there is no room beside the clock.

use crate::widgets::canvas::shim::{Matrix3x2, RectF, Result};

use crate::draw::{Anchor, Color, FitText, TextOptions, Weight};
use crate::icons::{PathPaint, PathStroke};
use crate::widgets::canvas::Canvas;
use crate::widgets::pill_layout::{INSET_DIP, clock_chars, mid_y, room_before_clock};

/// Side of the weather glyph slot, in DIPs; the chip starts after it.
const GLYPH_SLOT_DIP: f32 = 18.0;
/// Gap between the weather glyph and the chip, in DIPs.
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
/// A drawer tray (Iconoir `drawer`), on a 24 unit canvas.
const TRAY: &str = "M21,14 H3 M3,8 H21 M11,17 H13 M11,11 H13 M11,5 H13 M21,2.6 V19.4 C21,19.7314 20.7314,20 20.4,20 H3.6 C3.26863,20 3,19.7314 3,19.4 V2.6 C3,2.26863 3.26863,2 3.6,2 H20.4 C20.7314,2 21,2.26863 21,2.6 Z M17.5,20 V22 M6.5,20 V22";
/// The tray's left edge and vertical centre on its canvas.
const TRAY_LEFT: f32 = 3.0;
const TRAY_CENTRE_Y: f32 = 12.0;

/// Draws the shelf chip with `count` files in the folded pill `area` (window pixels). Nothing is drawn when the chip
/// would touch the clock.
///
/// # Errors
/// Returns the failing painter call.
pub fn draw(cx: &dyn Canvas, area: RectF, count: usize) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let label = count_label(count);
    let text = FitText {
        text: &label,
        size: COUNT_DIP * s,
        line_height: COUNT_DIP * 1.3 * s,
        weight: Weight::PillText,
        color: ink(),
        centered: false,
    };
    let left = area.left + (INSET_DIP + GLYPH_SLOT_DIP + GLYPH_GAP_DIP) * s;
    let icon_width = ICON_UNIT_DIP * ICON_WIDTH_UNITS;
    let width =
        PAD_LEFT_DIP + icon_width + ICON_GAP_DIP + cx.text_width(&text)? / s + PAD_RIGHT_DIP;
    let cfg = crate::settings_ui::live::current();
    if room_before_clock(area, s, left, clock_chars(&cfg)) < width * s {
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
    let text_x = icon_left + (icon_width + ICON_GAP_DIP) * s;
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
    let k = ICON_UNIT_DIP * cx.scale();
    let matrix = Matrix3x2 {
        M11: k,
        M12: 0.0,
        M21: 0.0,
        M22: k,
        M31: left - TRAY_LEFT * k,
        M32: mid - TRAY_CENTRE_Y * k,
    };
    let paint = PathPaint {
        fill: None,
        stroke: Some(PathStroke {
            width: ICON_STROKE,
            color: ink(),
            round_join: true,
        }),
    };
    cx.path(TRAY, matrix, &paint)
}
