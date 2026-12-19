//! The download card: while a file downloads, the folded pill shows only the download. A round chip with a down
//! arrow, the file name with a thin progress bar under it, and the size with the rate on the right; no clock and no
//! weather (board `Pill/download`).

use crate::widgets::canvas::shim::{Matrix3x2, RectF, Result};
use vnotch_core::pill_status::{Transfer, format_bytes, format_rate};

use crate::draw::{Anchor, FitText, TextOptions, Weight};
use crate::icons::{PathPaint, PathStroke};
use crate::theme;
use crate::widgets::canvas::Canvas;
use crate::widgets::pill_layout::{INSET_DIP, mid_y};

/// Diameter of the arrow chip, in DIPs.
const CHIP_DIP: f32 = 24.0;
/// Gap between the chip and the file name, in DIPs.
const GAP_DIP: f32 = 12.0;
/// The name and the size sit this far above the pill's middle, the bar this far below it, in DIPs.
const TEXT_RISE_DIP: f32 = 3.5;
const BAR_DROP_DIP: f32 = 4.5;
/// Height of the progress bar, in DIPs.
const BAR_DIP: f32 = 3.0;
/// Share of the bar the segment takes while the total size is unknown.
const INDETERMINATE: f32 = 0.3;
/// Font size of the file name (body) and of the size and rate (caption), in DIPs.
const NAME_DIP: f32 = 12.5;
const SIZE_DIP: f32 = 10.5;
/// Gap between the file name and the size, in DIPs.
const NAME_GAP_DIP: f32 = 12.0;
/// The arrow fits a 12 DIP box: its 16 unit tall glyph at 3/4 DIP per unit.
const ARROW_UNIT_DIP: f32 = 12.0 / 16.0;
/// A down arrow into a line, on a 24 unit canvas (Iconoir `download`).
const ARROW: &str = "M6,20 L18,20 M12,4 V16 M12,16 L15.5,12.5 M12,16 L8.5,12.5";
/// Width of the arrow's stroke, in DIPs.
const ARROW_STROKE_DIP: f32 = 1.3;

/// Draws the download card `transfer` in the folded pill `area` (window pixels).
///
/// # Errors
/// Returns the failing painter call.
pub fn draw(cx: &dyn Canvas, area: RectF, transfer: &Transfer) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let chip = (area.left + INSET_DIP * s + CHIP_DIP * s / 2.0, mid);
    cx.circle(chip, CHIP_DIP * s / 2.0, theme::surface_2())?;
    draw_arrow(cx, chip)?;
    let text_y = mid - TEXT_RISE_DIP * s;
    let right = area.right - INSET_DIP * s;
    let size_width = draw_size(cx, right, text_y, &size_label(transfer))?;
    let name_x = chip.0 + (CHIP_DIP / 2.0 + GAP_DIP) * s;
    let room = right - size_width - NAME_GAP_DIP * s - name_x;
    draw_name(cx, (name_x, text_y), room, &transfer.name)?;
    let bar = (name_x, mid + BAR_DROP_DIP * s, right - name_x);
    draw_bar(cx, bar, transfer.fraction())
}

/// The size and rate, right-aligned at `right`. Returns its width so the name can keep clear of it.
fn draw_size(cx: &dyn Canvas, right: f32, y: f32, line: &str) -> Result<f32> {
    let size = FitText {
        text: line,
        size: SIZE_DIP * cx.scale(),
        line_height: SIZE_DIP * 1.3 * cx.scale(),
        weight: Weight::Regular,
        color: theme::ink_dim(),
        centered: false,
    };
    let width = cx.text_width(&size)?;
    let options = TextOptions {
        anchor: Anchor::Right,
        italic: false,
        max_width: None,
    };
    cx.text_with(&size, (right, y), options)?;
    Ok(width)
}

/// The file name, left-aligned at `origin` and cut short to `room` pixels.
fn draw_name(cx: &dyn Canvas, origin: (f32, f32), room: f32, name: &str) -> Result<()> {
    let name = FitText {
        text: name,
        size: NAME_DIP * cx.scale(),
        line_height: NAME_DIP * 1.3 * cx.scale(),
        weight: Weight::Regular,
        color: theme::ink(),
        centered: false,
    };
    let options = TextOptions {
        anchor: Anchor::Left,
        italic: false,
        max_width: Some(room.max(0.0)),
    };
    cx.text_with(&name, origin, options).map(|_| ())
}

/// The size and rate line: `2.4 GB · 14 MB/s`, or the size alone while the rate is not measured.
fn size_label(transfer: &Transfer) -> String {
    // Nothing measured yet and no total: an unknown amount, not a real "0 B".
    let size = if transfer.done_bytes == 0 && transfer.total_bytes.is_none() {
        "\u{2014}".to_owned()
    } else {
        format_bytes(transfer.done_bytes)
    };
    match transfer.bytes_per_sec {
        Some(rate) => format!("{size} \u{b7} {}", format_rate(rate)),
        None => size,
    }
}

/// The progress bar from `left` at `top`, `width` pixels long: the track, and the fill at `fraction` (a segment at
/// the left while the total is unknown). The fill is never shorter than the bar is tall.
fn draw_bar(
    cx: &dyn Canvas,
    (left, top, width): (f32, f32, f32),
    fraction: Option<f32>,
) -> Result<()> {
    let h = BAR_DIP * cx.scale();
    cx.rounded_rect((left, top, width, h), h / 2.0, theme::track())?;
    let fill = (width * fraction.unwrap_or(INDETERMINATE).clamp(0.0, 1.0)).max(h);
    cx.rounded_rect((left, top, fill, h), h / 2.0, theme::accent())
}

/// The down arrow centred on `(x, y)`.
fn draw_arrow(cx: &dyn Canvas, (x, y): (f32, f32)) -> Result<()> {
    let k = ARROW_UNIT_DIP * cx.scale();
    let matrix = Matrix3x2 {
        M11: k,
        M12: 0.0,
        M21: 0.0,
        M22: k,
        M31: x - 12.0 * k,
        M32: y - 12.0 * k,
    };
    let paint = PathPaint {
        fill: None,
        stroke: Some(PathStroke {
            width: ARROW_STROKE_DIP / ARROW_UNIT_DIP,
            color: theme::ink(),
            round_join: true,
        }),
    };
    cx.path(ARROW, matrix, &paint)
}
