//! The download card: while a file downloads, the folded pill shows only the download. A round chip with a down
//! arrow (or the Steam/Hydra logo for those sources) and a progress ring, the file name with a thin progress bar
//! under it, the size and rate on the right and the percentage at the bar's end while the total is known; no clock
//! and no weather (board `Pill/download`).

use crate::widgets::canvas::shim::{RectF, Result};
use vnotch_core::pill_status::{Transfer, TransferSource, format_bytes, format_rate};

use crate::draw::{Anchor, FitText, TextOptions, Weight};
use crate::icon_data;
use crate::icons::Viewbox;
use crate::theme;
use crate::widgets::canvas::Canvas;
use crate::widgets::pill_layout::{INSET_DIP, font_dip, mid_y};

/// Diameter of the arrow chip, in DIPs.
const CHIP_DIP: f32 = 24.0;
/// Gap between the chip and the file name, in DIPs.
const GAP_DIP: f32 = 12.0;
/// The name and the size sit this far above the pill's middle, the bar this far below it, in DIPs.
const TEXT_RISE_DIP: f32 = 3.5;
const BAR_DROP_DIP: f32 = 4.5;
/// Height of the progress bar, in DIPs.
const BAR_DIP: f32 = 3.0;
/// Width of the ring around the arrow chip, in DIPs; it sits flush outside the chip.
const RING_DIP: f32 = 1.5;
/// Share of the bar the segment takes while the total size is unknown.
const INDETERMINATE: f32 = 0.3;
/// Gap between the progress bar and its percentage, in DIPs.
const PERCENT_GAP_DIP: f32 = 8.0;
/// Font size of the file name (body) and of the size and rate (caption), in DIPs.
const NAME_DIP: f32 = 12.5;
const SIZE_DIP: f32 = 10.5;
/// Gap between the file name and the size, in DIPs.
const NAME_GAP_DIP: f32 = 12.0;
/// Side of the download arrow box, in DIPs.
const ARROW_DIP: f32 = 12.0;
/// Side of the Steam logo inside the chip, in DIPs.
const STEAM_DIP: f32 = 14.0;
/// Side of the Hydra logo inside the chip, in DIPs.
const HYDRA_DIP: f32 = 16.0;
/// Phosphor `arrow-down`, on a 256 unit canvas.
const ARROW: &str = "m205.66 149.66l-72 72a8 8 0 0 1-11.32 0l-72-72a8 8 0 0 1 11.32-11.32L120 196.69V40a8 8 0 0 1 16 0v156.69l58.34-58.35a8 8 0 0 1 11.32 11.32";

/// Draws the download card `transfer` in the folded pill `area` (window pixels).
///
/// # Errors
/// Returns the failing painter call.
pub fn draw(cx: &dyn Canvas, area: RectF, transfer: &Transfer) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let fraction = transfer.fraction();
    let chip = (area.left + INSET_DIP * s + CHIP_DIP * s / 2.0, mid);
    cx.circle(chip, CHIP_DIP * s / 2.0, theme::surface_2())?;
    draw_ring(cx, chip, fraction)?;
    match transfer.source {
        TransferSource::Browser => draw_arrow(cx, chip)?,
        TransferSource::Steam => draw_steam(cx, chip)?,
        TransferSource::Hydra => draw_hydra(cx, chip)?,
    }
    let text_y = mid - TEXT_RISE_DIP * s;
    let right = area.right - INSET_DIP * s;
    let size_width = draw_caption(cx, right, text_y, &size_label(transfer))?;
    let name_x = chip.0 + (CHIP_DIP / 2.0 + GAP_DIP) * s;
    let room = right - size_width - NAME_GAP_DIP * s - name_x;
    draw_name(cx, (name_x, text_y), room, &transfer.name)?;
    let bar_y = mid + BAR_DROP_DIP * s;
    let bar_right = match percent_label(transfer) {
        Some(percent) => {
            let percent_width = draw_caption(cx, right, bar_y + BAR_DIP * s / 2.0, &percent)?;
            right - percent_width - PERCENT_GAP_DIP * s
        }
        None => right,
    };
    let bar = (name_x, bar_y, (bar_right - name_x).max(0.0));
    draw_bar(cx, bar, fraction)
}

/// Caption text right-aligned at `right`. Returns its width so the name and bar can keep clear of it.
fn draw_caption(cx: &dyn Canvas, right: f32, y: f32, line: &str) -> Result<f32> {
    let size = font_dip(SIZE_DIP) * cx.scale();
    let caption = FitText {
        text: line,
        size,
        line_height: size * 1.3,
        weight: Weight::Regular,
        color: theme::ink_dim(),
        centered: false,
    };
    let width = cx.text_width(&caption)?;
    let options = TextOptions {
        anchor: Anchor::Right,
        italic: false,
        max_width: None,
    };
    cx.text_with(&caption, (right, y), options)?;
    Ok(width)
}

/// The file name, left-aligned at `origin` and cut short to `room` pixels.
fn draw_name(cx: &dyn Canvas, origin: (f32, f32), room: f32, name: &str) -> Result<()> {
    let size = font_dip(NAME_DIP) * cx.scale();
    let name = FitText {
        text: name,
        size,
        line_height: size * 1.3,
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

/// The percentage at the bar's end (`30%`), or `None` while the total size is unknown. Integer arithmetic avoids
/// showing a percent below the real one at exact values.
fn percent_label(transfer: &Transfer) -> Option<String> {
    let total = transfer.total_bytes.filter(|&total| total > 0)?;
    let percent = u128::from(transfer.done_bytes.min(total)) * 100 / u128::from(total);
    Some(format!("{percent}%"))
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

/// The progress bar from `left` at `top`, `width` pixels long: the track, and the fill at `fraction` (a centred
/// segment while the total is unknown). The fill is never shorter than the bar is tall.
fn draw_bar(
    cx: &dyn Canvas,
    (left, top, width): (f32, f32, f32),
    fraction: Option<f32>,
) -> Result<()> {
    let h = BAR_DIP * cx.scale();
    cx.rounded_rect((left, top, width, h), h / 2.0, theme::track())?;
    let (fill_left, fill_width) = match fraction {
        Some(value) => (left, (width * value).max(h)),
        None => {
            let segment = width * INDETERMINATE;
            (left + (width - segment) / 2.0, segment.max(h))
        }
    };
    cx.rounded_rect((fill_left, top, fill_width, h), h / 2.0, theme::accent())
}

/// The progress ring around the chip at `centre`, with the fill at `fraction`; the track stays empty while the
/// total is unknown, so it does not read as a fixed percentage.
fn draw_ring(cx: &dyn Canvas, centre: (f32, f32), fraction: Option<f32>) -> Result<()> {
    let s = cx.scale();
    let ring = (centre, (CHIP_DIP / 2.0 + RING_DIP / 2.0) * s, RING_DIP * s);
    cx.ring_arc(ring, 1.0, theme::track())?;
    if let Some(value) = fraction {
        cx.ring_arc(ring, value, theme::accent())?;
    }
    Ok(())
}

/// A brand mark fitted into a `side` DIP box centred on `(x, y)`.
fn draw_brand(
    cx: &dyn Canvas,
    (x, y): (f32, f32),
    data: &str,
    canvas: (f32, f32),
    side: f32,
) -> Result<()> {
    let (data, _) = crate::notch_ui::pages::svg::split_fill_rule(data);
    let size = side * cx.scale();
    let view = Viewbox {
        canvas,
        dest: (x - size / 2.0, y - size / 2.0, size, size),
    };
    cx.icon_canvas(data, &view, theme::accent())
}

/// The Steam logo centred on `(x, y)`.
fn draw_steam(cx: &dyn Canvas, at: (f32, f32)) -> Result<()> {
    draw_brand(cx, at, icon_data::BRAND_STEAM, (24.0, 24.0), STEAM_DIP)
}

/// The Hydra logo centred on `(x, y)`.
fn draw_hydra(cx: &dyn Canvas, at: (f32, f32)) -> Result<()> {
    draw_brand(cx, at, icon_data::BRAND_HYDRA, (55.0, 49.0), HYDRA_DIP)
}

/// The down arrow centred on `(x, y)`.
fn draw_arrow(cx: &dyn Canvas, (x, y): (f32, f32)) -> Result<()> {
    let size = ARROW_DIP * cx.scale();
    let view = Viewbox {
        canvas: (256.0, 256.0),
        dest: (x - size / 2.0, y - size / 2.0, size, size),
    };
    cx.icon_canvas(ARROW, &view, theme::accent())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_shows_only_when_the_total_is_known() {
        let at = |done_bytes, total_bytes| Transfer {
            name: "file.iso".to_owned(),
            source: vnotch_core::pill_status::TransferSource::Browser,
            done_bytes,
            total_bytes,
            bytes_per_sec: None,
        };
        assert_eq!(percent_label(&at(29, Some(100))), Some("29%".to_owned()));
        assert_eq!(percent_label(&at(30, Some(100))), Some("30%".to_owned()));
        assert_eq!(percent_label(&at(995, Some(1_000))), Some("99%".to_owned()));
        assert_eq!(percent_label(&at(100, Some(100))), Some("100%".to_owned()));
        assert_eq!(percent_label(&at(100, None)), None);
        assert_eq!(percent_label(&at(100, Some(0))), None);
    }
}
