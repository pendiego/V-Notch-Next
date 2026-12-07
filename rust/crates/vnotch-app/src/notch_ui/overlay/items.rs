//! Constructors for the display-list primitives of `ui/notch/overlay.slint` ([`OverlayItem`]). Rust lays an overlay
//! out in notch DIPs with these and Slint only paints them. A text is placed by the point it is anchored to, as the
//! Direct2D painters' `text_anchored` places it: vertically centred on `y`.

use slint::{Color, Image, SharedPixelBuffer};

use crate::app_icon::RgbaIcon;
use crate::draw::Color as Ink;
use crate::slint_ui::generated::OverlayItem;

/// Width of the box of a text anchored at a point, when the caller gives no limit: a text never wraps there.
const ANCHOR_BOX: f32 = 600.0;

/// How a text sits on its anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Align {
    /// The anchor is the text's left edge.
    Left,
    /// The anchor is its centre.
    Center,
    /// The anchor is its right edge.
    Right,
}

impl Align {
    const fn code(self) -> i32 {
        match self {
            Self::Left => 0,
            Self::Center => 1,
            Self::Right => 2,
        }
    }
}

/// `ink` with its alpha scaled by `factor` (`0..=1`) as a Slint colour.
pub(super) fn color(ink: Ink, factor: f32) -> Color {
    let alpha = (f32::from(ink.3) * factor.clamp(0.0, 1.0)).round();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "alpha is clamped to 0..=255"
    )]
    Color::from_argb_u8(alpha as u8, ink.0, ink.1, ink.2)
}

/// A colour from `0xAARRGGBB`.
pub(super) const fn argb(value: u32) -> Color {
    Color::from_argb_u8(
        (value >> 24) as u8,
        (value >> 16) as u8,
        (value >> 8) as u8,
        value as u8,
    )
}

/// A filled rectangle with corner radius `radius`; a circle when `radius` is half its side.
pub(super) fn rect(at: (f32, f32), size: (f32, f32), radius: f32, fill: Color) -> OverlayItem {
    OverlayItem {
        kind: 0,
        x: at.0,
        y: at.1,
        w: size.0,
        h: size.1,
        radius,
        color: fill,
        ..OverlayItem::default()
    }
}

/// A filled circle of `radius` around `centre`.
pub(super) fn disc(centre: (f32, f32), radius: f32, fill: Color) -> OverlayItem {
    rect(
        (centre.0 - radius, centre.1 - radius),
        (radius * 2.0, radius * 2.0),
        radius,
        fill,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "anchor, limit, style, alignment and text are five independent facts of one line"
)]
/// One line of text of `size` DIPs anchored at `(x, y)`, `y` being the middle of the line; longer than `limit` DIPs it
/// is elided. The box is `limit` wide, laid out around the anchor as `align` says.
pub(super) fn text(
    anchor: (f32, f32),
    limit: Option<f32>,
    style: (f32, Color, bool),
    align: Align,
    text: &str,
) -> OverlayItem {
    let (size, fill, bold) = style;
    let width = limit.unwrap_or(ANCHOR_BOX).max(1.0);
    let height = size * 1.6;
    let x = match align {
        Align::Left => anchor.0,
        Align::Center => anchor.0 - width / 2.0,
        Align::Right => anchor.0 - width,
    };
    OverlayItem {
        kind: 1,
        x,
        y: anchor.1 - height / 2.0,
        w: width,
        h: height,
        color: fill,
        size,
        bold,
        align: align.code(),
        text: text.into(),
        ..OverlayItem::default()
    }
}

/// Wrapped text in the box at `at` of `size`, clipped to its height.
pub(super) fn wrapped(
    at: (f32, f32),
    size: (f32, f32),
    style: (f32, Color, bool),
    text: &str,
) -> OverlayItem {
    let (font, fill, bold) = style;
    OverlayItem {
        kind: 1,
        x: at.0,
        y: at.1,
        w: size.0,
        h: size.1,
        color: fill,
        size: font,
        bold,
        wrap: true,
        text: text.into(),
        ..OverlayItem::default()
    }
}

/// An icon path (`icon_data`), fitted uniformly into the box at `at` of `size` by its own bounds.
pub(super) fn icon(data: &str, at: (f32, f32), size: (f32, f32), fill: Color) -> OverlayItem {
    let (commands, evenodd) = svg(data);
    OverlayItem {
        kind: 2,
        x: at.0,
        y: at.1,
        w: size.0,
        h: size.1,
        color: fill,
        path: commands.into(),
        evenodd,
        ..OverlayItem::default()
    }
}

/// A stroked path in the box `(0, 0, w, h)`, whose commands are in that box's DIPs.
pub(super) fn stroke(commands: String, size: (f32, f32), width: f32, ink: Color) -> OverlayItem {
    OverlayItem {
        kind: 3,
        w: size.0,
        h: size.1,
        color: ink,
        size: width,
        path: commands.into(),
        vbw: size.0,
        vbh: size.1,
        ..OverlayItem::default()
    }
}

/// `image` in the box at `at` of `size`.
pub(super) fn picture(image: Image, at: (f32, f32), size: (f32, f32)) -> OverlayItem {
    OverlayItem {
        kind: 4,
        x: at.0,
        y: at.1,
        w: size.0,
        h: size.1,
        image,
        ..OverlayItem::default()
    }
}

/// The SVG commands of an icon written in XAML path syntax (`F1 M…`, `F0 M…` or plain), and whether it fills
/// even-odd (the XAML default, `F0`).
pub(super) fn svg(data: &str) -> (&str, bool) {
    let data = data.trim_start();
    for (prefix, evenodd) in [("F1", false), ("F0", true)] {
        if let Some(rest) = data.strip_prefix(prefix)
            && rest.starts_with(|c: char| c.is_whitespace())
        {
            return (rest.trim_start(), evenodd);
        }
    }
    (data, true)
}

/// A polyline figure set as SVG commands, two decimals.
pub(super) fn polyline_commands(figures: &[Vec<(f32, f32)>]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for figure in figures {
        for (i, (x, y)) in figure.iter().enumerate() {
            let _ = write!(out, "{}{x:.2} {y:.2} ", if i == 0 { 'M' } else { 'L' });
        }
    }
    out
}

/// A Slint image from a premultiplied BGRA bitmap such as an app logo.
pub(super) fn logo_image(icon: &RgbaIcon) -> Image {
    let mut buffer = SharedPixelBuffer::<slint::Rgba8Pixel>::new(icon.width, icon.height);
    for (dst, px) in buffer
        .make_mut_slice()
        .iter_mut()
        .zip(icon.bgra.as_chunks::<4>().0)
    {
        *dst = slint::Rgba8Pixel {
            r: px[2],
            g: px[1],
            b: px[0],
            a: px[3],
        };
    }
    Image::from_rgba8_premultiplied(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xaml_fill_rules_become_svg() {
        assert_eq!(svg("F1 M0 0L1 1"), ("M0 0L1 1", false));
        assert_eq!(svg("F0 M0 0"), ("M0 0", true));
        assert_eq!(svg("M0 0"), ("M0 0", true));
        assert_eq!(svg("F1M0 0").0, "F1M0 0");
    }

    #[test]
    fn a_text_is_centred_on_its_anchor_line() {
        let item = text(
            (10.0, 20.0),
            Some(100.0),
            (10.0, Color::from_rgb_u8(1, 2, 3), true),
            Align::Right,
            "x",
        );
        assert!((item.x - -90.0).abs() < 1e-4);
        assert!((item.y + item.h / 2.0 - 20.0).abs() < 1e-4);
    }

    #[test]
    fn colour_alpha_follows_the_fade() {
        let c = color(Ink(10, 20, 30, 200), 0.5);
        assert_eq!(c.alpha(), 100);
        assert_eq!((c.red(), c.green(), c.blue()), (10, 20, 30));
    }

    #[test]
    fn polylines_are_one_figure_each() {
        let s = polyline_commands(&[vec![(0.0, 0.0), (1.0, 2.0)], vec![(5.0, 5.0)]]);
        assert_eq!(s, "M0.00 0.00 L1.00 2.00 M5.00 5.00 ");
    }
}
