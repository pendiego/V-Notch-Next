//! The download card: while a file downloads, the folded pill shows only the download. A progress ring with a down
//! arrow, the file name, and the size with the rate on the right; no clock and no weather (Island's download pill).

use vnotch_core::pill_status::{Transfer, format_bytes, format_rate};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::core::Result;
use windows_numerics::Matrix3x2;

use crate::draw::{Anchor, Color, FitText, TextOptions, Weight};
use crate::widgets::canvas::Canvas;
use crate::icons::{PathPaint, PathStroke};
use crate::widgets::pill_layout::mid_y;

/// Centre of the ring from the pill's left edge, in DIPs.
const RING_X_DIP: f32 = 25.7;
/// Centre of the ring below the pill's middle, in DIPs.
const RING_DY_DIP: f32 = 1.0;
/// The text sits this far below the pill's middle, in DIPs, as the reference's baseline does.
const TEXT_DY_DIP: f32 = 0.9;
/// The arrow sits this far below the ring's centre, in DIPs.
const ARROW_DY_DIP: f32 = 0.85;
/// Radius of the ring's stroke centre, in DIPs.
const RING_R_DIP: f32 = 11.1;
/// Width of the ring's stroke, in DIPs (three pixels in the reference).
const RING_STROKE_DIP: f32 = 1.7;
/// Ink of the ring track.
const TRACK: Color = Color(38, 38, 38, 255);
/// Ink of the progress arc.
const ARC: Color = Color(142, 162, 255, 255);
/// Ink of the file name and of the arrow.
const WHITE: Color = Color::WHITE;
/// Ink of the size and rate, which read as secondary.
const MUTED: Color = Color(97, 97, 97, 255);
/// Left of the file name from the ring's centre, in DIPs.
const NAME_DX_DIP: f32 = 24.0;
/// Font size of the file name, in DIPs (the reference's name is a little larger than the chips').
const NAME_DIP: f32 = 12.8;
/// Font size of the size and rate, in DIPs.
const SIZE_DIP: f32 = 13.0;
/// Gap between the file name and the size, in DIPs.
const NAME_GAP_DIP: f32 = 11.0;
/// Gap between the right edge of the pill and the size, in DIPs.
const RIGHT_INSET_DIP: f32 = 13.4;
/// One unit of the arrow's 24 unit canvas, in DIPs.
const ARROW_UNIT_DIP: f32 = 0.57;
/// A down arrow into a line, on a 24 unit canvas (Lucide `arrow-down-to-line`).
const ARROW: &str = "M12 17V3 M6 11l6 6 6-6 M19 21H5";
/// Width of the arrow's stroke, in its canvas units.
const ARROW_STROKE: f32 = 1.6;

/// Draws the download card `transfer` in the folded pill `area` (window pixels).
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub fn draw(cx: &dyn Canvas, area: D2D_RECT_F, transfer: &Transfer) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let text_y = mid + TEXT_DY_DIP * s;
    let ring = (area.left + RING_X_DIP * s, mid + RING_DY_DIP * s);
    draw_ring(cx, ring, transfer.fraction())?;
    draw_arrow(cx, (ring.0, ring.1 + ARROW_DY_DIP * s))?;
    let right = area.right - RIGHT_INSET_DIP * s;
    let size_width = draw_size(cx, right, text_y, &size_label(transfer))?;
    let name_x = ring.0 + NAME_DX_DIP * s;
    let room = right - size_width - NAME_GAP_DIP * s - name_x;
    draw_name(cx, (name_x, text_y), room, &transfer.name)
}

/// The size and rate, right-aligned at `right`. Returns its width so the name can keep clear of it.
fn draw_size(cx: &dyn Canvas, right: f32, y: f32, line: &str) -> Result<f32> {
    let size = FitText {
        text: line,
        size: SIZE_DIP * cx.scale(),
        line_height: SIZE_DIP * 1.3 * cx.scale(),
        weight: Weight::Regular,
        color: MUTED,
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
        weight: Weight::Bold,
        color: WHITE,
        centered: false,
    };
    let options = TextOptions {
        anchor: Anchor::Left,
        italic: false,
        max_width: Some(room.max(0.0)),
    };
    cx.text_with(&name, origin, options).map(|_| ())
}

/// The stroke of one ring path.
fn ring_stroke(color: Color) -> PathPaint {
    PathPaint {
        fill: None,
        stroke: Some(PathStroke {
            width: RING_STROKE_DIP,
            color,
            round_join: false,
        }),
    }
}

/// The size and rate line: `2.4 GB · 14 MB/s`, or the size alone while the rate is not measured.
fn size_label(transfer: &Transfer) -> String {
    let size = format_bytes(transfer.done_bytes);
    match transfer.bytes_per_sec {
        Some(rate) => format!("{size} \u{b7} {}", format_rate(rate)),
        None => size,
    }
}

/// A circle of radius [`RING_R_DIP`] starting at the top, as an SVG path with two half arcs.
fn full_circle(r: f32) -> String {
    format!(
        "M0,{:.3} A{r:.3},{r:.3} 0 1 0 0,{:.3} A{r:.3},{r:.3} 0 1 0 0,{:.3}",
        -r, r, -r
    )
}

/// The track ring, and the arc of the progress when it is known.
fn draw_ring(cx: &dyn Canvas, (x, y): (f32, f32), fraction: Option<f32>) -> Result<()> {
    let s = cx.scale();
    let r = RING_R_DIP;
    let matrix = Matrix3x2 {
        M11: s,
        M12: 0.0,
        M21: 0.0,
        M22: s,
        M31: x,
        M32: y,
    };
    cx.path(&full_circle(r), matrix, &ring_stroke(TRACK))?;
    let Some(fraction) = fraction.filter(|f| *f > 0.0) else {
        return Ok(());
    };
    if fraction >= 0.999 {
        return cx.path(&full_circle(r), matrix, &ring_stroke(ARC));
    }
    draw_progress(cx, (x, y), matrix, fraction)
}

/// The progress arc clockwise from the top of the ring by `fraction`, with a round cap at each end.
fn draw_progress(
    cx: &dyn Canvas,
    (x, y): (f32, f32),
    matrix: Matrix3x2,
    fraction: f32,
) -> Result<()> {
    let s = cx.scale();
    let r = RING_R_DIP;
    let angle = fraction * std::f32::consts::TAU;
    let (end_x, end_y) = (r * angle.sin(), -r * angle.cos());
    let large = u8::from(angle > std::f32::consts::PI);
    let data = format!(
        "M0,{:.3} A{r:.3},{r:.3} 0 {large} 1 {end_x:.3},{end_y:.3}",
        -r
    );
    cx.path(&data, matrix, &ring_stroke(ARC))?;
    let cap = RING_STROKE_DIP / 2.0 * s;
    cx.circle((x, y - r * s), cap, ARC)?;
    cx.circle((x + end_x * s, y + end_y * s), cap, ARC)
}

/// The down arrow in the middle of the ring.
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
            width: ARROW_STROKE,
            color: WHITE,
            round_join: true,
        }),
    };
    cx.path(ARROW, matrix, &paint)
}
