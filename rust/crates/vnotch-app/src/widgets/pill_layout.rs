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

/// Number of characters the idle clock draws for these settings (`19:13`, plus seconds, plus ` PM`).
#[must_use]
pub fn clock_chars(cfg: &NotchSettings) -> usize {
    5 + if cfg.pill_clock_seconds { 3 } else { 0 } + if cfg.pill_clock_24h { 0 } else { 3 }
}

/// Pixels a label starting at `x` may use before it would touch the clock of `chars` characters.
#[must_use]
pub fn room_before_clock(area: RectF, scale: f32, x: f32, chars: usize) -> f32 {
    let half = chars as f32 * font_dip(CLOCK_CHAR_DIP) / 2.0 + CLOCK_GAP_DIP;
    (f32::midpoint(area.left, area.right) - half * scale - x).max(0.0)
}

/// Pixels a label ending at `x` (its left edge) has between the clock of `chars` characters and itself.
#[must_use]
pub fn room_after_clock(area: RectF, scale: f32, x: f32, chars: usize) -> f32 {
    let half = chars as f32 * font_dip(CLOCK_CHAR_DIP) / 2.0 + CLOCK_GAP_DIP;
    (x - (f32::midpoint(area.left, area.right) + half * scale)).max(0.0)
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
    fn both_ends_are_inset_by_the_same_amount() {
        let s = 1.25;
        assert!(
            (left_edge(AREA, s) - AREA.left - (AREA.right - right_edge(AREA, s))).abs()
                < f32::EPSILON
        );
    }

    #[test]
    fn the_room_after_the_clock_is_zero_when_the_label_touches_it() {
        assert!(room_after_clock(AREA, 1.0, 250.0, 5).abs() < f32::EPSILON);
        assert!(room_after_clock(AREA, 1.0, 380.0, 5) > 0.0);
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

    #[test]
    fn the_room_before_the_clock_shrinks_with_the_clock_and_never_goes_negative() {
        let x = left_edge(AREA, 1.0) + 30.0;
        assert!(room_before_clock(AREA, 1.0, x, 5) > room_before_clock(AREA, 1.0, x, 11));
        assert!(room_before_clock(AREA, 1.0, 10_000.0, 5).abs() < f32::EPSILON);
    }
}
