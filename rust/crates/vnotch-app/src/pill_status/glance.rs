//! Draws one status chip in the folded pill: a small glyph at the left end and its label beside it (the same place the
//! weather glance uses, which the chip takes over while it shows).

use crate::widgets::canvas::shim::{RectF, Result};
use vnotch_core::pill_status::{Chip, format_elapsed};

use crate::draw::{Anchor, Color, FitText, TextOptions, Weight};
use crate::i18n;
use crate::icons::Viewbox;
use crate::theme;
use crate::widgets::canvas::Canvas;
use crate::widgets::idle_pill;
use crate::widgets::pill_layout::{
    GAP_DIP, INSET_DIP, SECONDARY_DIP, font_dip, left_edge, mid_y,
};

/// Side of the icon glyph, in DIPs.
const ICON_DIP: f32 = 14.0;
/// Radius of the dot that marks a recording, a stream or running checks, in DIPs.
const DOT_DIP: f32 = 3.5;
fn recording() -> Color {
    theme::danger()
}
const LIVE: Color = Color(0x30, 0xD1, 0x58, 255);
const INK: Color = Color(0xDD, 0xE5, 0xF5, 255);
/// A padlock, on a 256 unit canvas.
const LOCK: &str = "M208 80h-32V56a48 48 0 0 0-96 0v24H48a16 16 0 0 0-16 16v112a16 16 0 0 0 16 16h160a16 16 0 0 0 16-16V96a16 16 0 0 0-16-16M96 56a32 32 0 0 1 64 0v24H96Zm112 152H48V96h160zm-68-56a12 12 0 1 1-12-12a12 12 0 0 1 12 12";

/// The label a chip shows.
#[must_use]
pub fn label(chip: &Chip) -> String {
    match chip {
        Chip::Recording { elapsed_secs } => {
            i18n::tr_with("pillStatus.recording", &[&format_elapsed(*elapsed_secs)])
        }
        Chip::Streaming => i18n::tr("pillStatus.live"),
        Chip::Download(_) => String::new(),
        Chip::Vpn { .. } => i18n::tr("pillStatus.vpn"),
        Chip::Ci { running: 1 } => i18n::tr("pillStatus.ci"),
        Chip::Ci { running } => i18n::tr_with("pillStatus.ciMany", &[&running.to_string()]),
    }
}

/// Reach of `chip` from the pill's left end, inset included, in DIPs; 0 when the chip draws nothing.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn reach(cx: &dyn Canvas, chip: &Chip) -> Result<f32> {
    if matches!(chip, Chip::Download(_)) {
        return Ok(0.0);
    }
    let s = cx.scale();
    let text = label(chip);
    let size = font_dip(SECONDARY_DIP) * s;
    let block = FitText {
        text: &text,
        size,
        line_height: size * 1.3,
        weight: Weight::Bold,
        color: INK,
        centered: false,
    };
    Ok(INSET_DIP + ICON_DIP + GAP_DIP + cx.text_width(&block)? / s)
}

/// Draws `chip` inside the folded pill `area` (window pixels); the label is trimmed so it stops short of the clock.
///
/// # Errors
/// Returns the failing painter call.
pub fn draw(cx: &dyn Canvas, area: RectF, chip: &Chip) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let glyph_x = left_edge(area, s) + ICON_DIP / 2.0 * s;
    match chip {
        Chip::Recording { .. } => cx.circle((glyph_x, mid), DOT_DIP * s, recording())?,
        Chip::Streaming => cx.circle((glyph_x, mid), DOT_DIP * s, LIVE)?,
        Chip::Download(_) => return Ok(()),
        Chip::Vpn { .. } => icon(cx, LOCK, glyph_x, mid)?,
        Chip::Ci { .. } => cx.circle((glyph_x, mid), DOT_DIP * s, theme::accent())?,
    }
    let text = label(chip);
    let size = font_dip(SECONDARY_DIP) * s;
    let block = FitText {
        text: &text,
        size,
        line_height: size * 1.3,
        weight: Weight::Bold,
        color: INK,
        centered: false,
    };
    let x = glyph_x + (ICON_DIP / 2.0 + GAP_DIP) * s;
    let clock = idle_pill::clock_width(cx)?;
    let room = idle_pill::clearance_before(area, s, x, clock).max(0.0);
    let options = TextOptions {
        anchor: Anchor::Left,
        italic: false,
        max_width: Some(room),
    };
    cx.text_with(&block, (x, mid), options).map(|_| ())
}

fn icon(cx: &dyn Canvas, path: &str, center_x: f32, mid: f32) -> Result<()> {
    let size = ICON_DIP * cx.scale();
    let view = Viewbox {
        canvas: (256.0, 256.0),
        dest: (center_x - size / 2.0, mid - size / 2.0, size, size),
    };
    cx.icon_canvas(path, &view, INK)
}
