//! Draws one status chip in the folded pill: a small glyph at the left end and its label beside it (the same place the
//! weather glance uses, which the chip takes over while it shows).

use vnotch_core::pill_status::{Chip, format_elapsed};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::core::Result;

use crate::draw::{Anchor, Color, FitText, TextOptions, Weight};
use crate::widgets::canvas::Canvas;
use crate::icons::Viewbox;
use crate::widgets::pill_layout::{
    GAP_DIP, SECONDARY_DIP, clock_chars, left_edge, mid_y, room_before_clock,
};
use crate::{i18n, theme};

/// Side of the icon glyph, in DIPs.
const ICON_DIP: f32 = 14.0;
/// Radius of the dot that marks a recording or a stream, in DIPs.
const DOT_DIP: f32 = 3.5;
const RECORDING: Color = theme::DANGER;
const LIVE: Color = Color(0x30, 0xD1, 0x58, 255);
const INK: Color = Color(0xDD, 0xE5, 0xF5, 255);
/// A padlock, on a 24 unit canvas.
const LOCK: &str = "M7 10V8a5 5 0 0 1 10 0v2h1v11H6V10zm2 0h6V8a3 3 0 0 0-6 0z";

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
/// Returns the failing Direct2D / `DirectWrite` call.
pub fn draw(cx: &dyn Canvas, area: D2D_RECT_F, chip: &Chip) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let glyph_x = left_edge(area, s) + ICON_DIP / 2.0 * s;
    match chip {
        Chip::Recording { .. } => cx.circle((glyph_x, mid), DOT_DIP * s, RECORDING)?,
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
