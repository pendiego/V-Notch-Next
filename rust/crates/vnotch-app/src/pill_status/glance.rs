//! Draws one status chip in the folded pill: a small glyph at the left end and its label beside it (the same place the
//! weather glance uses, which the chip takes over while it shows).

use crate::widgets::canvas::shim::{RectF, Result};
use vnotch_core::pill_status::{Chip, format_elapsed};

use crate::draw::{Anchor, Color, FitText, TextOptions, Weight};
use crate::i18n;
use crate::icons::Viewbox;
use crate::theme;
use crate::widgets::canvas::Canvas;
use crate::widgets::pill_layout::{
    GAP_DIP, SECONDARY_DIP, clock_chars, left_edge, mid_y, room_before_clock,
};

/// Side of the icon glyph, in DIPs.
const ICON_DIP: f32 = 14.0;
/// Radius of the dot that marks a recording or a stream, in DIPs.
const DOT_DIP: f32 = 3.5;
fn recording() -> Color {
    theme::danger()
}
const LIVE: Color = Color(0x30, 0xD1, 0x58, 255);
const INK: Color = Color(0xDD, 0xE5, 0xF5, 255);
/// A padlock (Iconoir `lock`), on a 24 unit canvas.
const LOCK: &str = "M16.75 11.25L17.4 11.25Q18.75 11.25 18.75 12.6L18.75 19.4Q18.75 20.75 17.4 20.75L6.6 20.75Q5.25 20.75 5.25 19.4L5.25 12.6Q5.25 11.25 6.6 11.25L7.25 11.25L7.25 8Q7.25 6.37 8.19 5.06Q9.5 3.25 12 3.25Q14.5 3.25 15.81 5.06Q16.75 6.37 16.75 8ZM6.75 12.75L6.75 19.25L17.25 19.25L17.25 12.75L6.75 12.75ZM8.75 11.25L15.25 11.25L15.25 8Q15.25 4.75 12 4.75Q8.75 4.75 8.75 8Z";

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
    }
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
    }
    let text = label(chip);
    let block = FitText {
        text: &text,
        size: SECONDARY_DIP * s,
        line_height: SECONDARY_DIP * 1.3 * s,
        weight: Weight::Bold,
        color: INK,
        centered: false,
    };
    let x = glyph_x + (ICON_DIP / 2.0 + GAP_DIP) * s;
    let cfg = crate::settings_ui::live::current();
    let room = room_before_clock(area, s, x, clock_chars(&cfg));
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
        canvas: (24.0, 24.0),
        dest: (center_x - size / 2.0, mid - size / 2.0, size, size),
    };
    cx.icon_canvas(path, &view, INK)
}
