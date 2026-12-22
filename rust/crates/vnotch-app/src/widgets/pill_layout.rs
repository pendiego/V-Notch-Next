//! Shared metrics of the folded pill's content: the inset at both ends, the text sizes and the room beside the
//! centred clock. Every glance (weather, recording, chips, agents) uses them so the pill reads as one layout.

use super::canvas::shim::RectF;
use vnotch_core::settings::model::NotchSettings;

/// Gap between a pill end and its outermost content, in DIPs. Both ends use the same value so the pill is symmetric.
pub const INSET_DIP: f32 = 16.0;
/// Font size of the clock, the temperature and other primary figures, in DIPs.
pub const PRIMARY_DIP: f32 = 14.0;
/// Font size of secondary labels (recording time, chips, agent status), in DIPs.
pub const SECONDARY_DIP: f32 = 12.0;
/// Gap between a glyph or dot and the label or neighbour beside it, in DIPs.
pub const GAP_DIP: f32 = 7.0;
/// Space kept free between the centred clock and any side content, in DIPs.
pub const CLOCK_GAP_DIP: f32 = 8.0;
/// Approximate advance of one clock character at [`PRIMARY_DIP`], in DIPs.
pub(super) const CLOCK_CHAR_DIP: f32 = 8.3;

#[must_use]
pub fn scale_dip(dip: f32, text_scale: f32) -> f32 {
    dip * text_scale
}

#[must_use]
pub fn font_dip(dip: f32) -> f32 {
    scale_dip(dip, crate::theme::look().text_scale)
}

/// Keeps a part that exactly fills its side from being dropped by the painters' fit checks over float rounding.
const FIT_SLACK_DIP: f32 = 0.5;

/// The pill width that keeps the clock centred and hugs the longer side. `clock` is the centre content's width;
/// `left` and `right` are each side's reach from its pill end, inset included, or 0 for an empty side. All in DIPs.
#[must_use]
pub fn hug_width(clock: f32, left: f32, right: f32) -> f32 {
    let side = left.max(right);
    if side <= 0.0 {
        clock + 2.0 * INSET_DIP
    } else {
        clock + 2.0 * (side + CLOCK_GAP_DIP + FIT_SLACK_DIP)
    }
}

/// `text` with every digit as `8`, so a width measured from it holds while the digit count does.
#[must_use]
pub fn stable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_ascii_digit() { '8' } else { c })
        .collect()
}

/// X of the pill's left content edge, in window pixels.
#[must_use]
pub fn left_edge(area: RectF, scale: f32) -> f32 {
    area.left + INSET_DIP * scale
}

/// X of the pill's right content edge, in window pixels.
#[must_use]
pub fn right_edge(area: RectF, scale: f32) -> f32 {
    area.right - INSET_DIP * scale
}

/// Y of the pill's vertical centre, in window pixels.
#[must_use]
pub fn mid_y(area: RectF) -> f32 {
    f32::midpoint(area.top, area.bottom)
}

/// Y to anchor a figure's line box at so its digits' ink, 0.75 DIP low in the box, centres on the pill.
#[must_use]
pub fn figure_mid_y(area: RectF, scale: f32) -> f32 {
    mid_y(area) - 0.75 * scale
}

/// Number of characters the idle clock draws for these settings (`19:13`, plus seconds, plus ` PM`).
#[must_use]
pub fn clock_chars(cfg: &NotchSettings) -> usize {
    5 + if cfg.pill_clock_seconds { 3 } else { 0 } + if cfg.pill_clock_24h { 0 } else { 3 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: RectF = RectF {
        left: 100.0,
        top: 0.0,
        right: 400.0,
        bottom: 40.0,
    };

    #[test]
    fn the_pill_hugs_the_longer_side_with_the_clock_centred() {
        assert!((hug_width(40.0, 0.0, 0.0) - 72.0).abs() < f32::EPSILON);
        assert!((hug_width(40.0, 30.0, 50.0) - 157.0).abs() < f32::EPSILON);
        assert!((hug_width(40.0, 30.0, 50.0) - hug_width(40.0, 50.0, 0.0)).abs() < f32::EPSILON);
        assert_eq!(stable("9:07 · 45%"), "8:88 · 88%");
    }

    #[test]
    fn both_ends_are_inset_by_the_same_amount() {
        let s = 1.25;
        assert!(
            (left_edge(AREA, s) - AREA.left - (AREA.right - right_edge(AREA, s))).abs()
                < f32::EPSILON
        );
    }

    #[test]
    fn clock_width_follows_the_format() {
        let mut cfg = NotchSettings {
            pill_clock_24h: true,
            pill_clock_seconds: false,
            ..NotchSettings::default()
        };
        assert_eq!(clock_chars(&cfg), 5);
        cfg.pill_clock_seconds = true;
        assert_eq!(clock_chars(&cfg), 8);
        cfg.pill_clock_24h = false;
        assert_eq!(clock_chars(&cfg), 11);
    }
}
