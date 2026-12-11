//! Measured layout of the quota banner cards, in DIPs, as WPF lays out `AiQuotaBanner`
//! (`Controls/AiQuotaBanner.cs`).
//!
//! Text heights follow WPF: a single line is `size * line spacing` of the font (SF Pro Display: 1950 + 494 units
//! over 2048), and wrapped text is measured by the caller's [`Measure`]. This module has no dependencies so its
//! arithmetic can be tested on any host.

/// Line spacing of SF Pro Display (`(ascender + descender) / unitsPerEm`).
pub const LINE_SPACING: f64 = 1_950.0 / 2_048.0 + 494.0 / 2_048.0;

/// Horizontal room the card leaves inside the notch: the page padding on both sides.
pub const CARD_INSET: f64 = 40.0;
/// Bottom margin of a quota card.
pub const QUOTA_BOTTOM_MARGIN: f64 = 6.5;
/// Vertical margin of a quota row.
pub const QUOTA_ROW_MARGIN: f64 = 6.0;
/// Provider badge side in a quota header.
pub const QUOTA_LOGO: f64 = 32.0;
/// Gap above a second provider's header.
pub const QUOTA_HEADER_GAP: f64 = 12.0;
/// Gap below a provider header.
pub const QUOTA_HEADER_BOTTOM: f64 = 6.0;
/// Provider name font size (label role).
pub const QUOTA_PROVIDER_SIZE: f64 = 11.5;
/// Window label font size (label role).
pub const QUOTA_LABEL_SIZE: f64 = 11.5;
/// "Remaining allowance" font size (body role).
pub const QUOTA_CONTEXT_SIZE: f64 = 12.5;
/// Gap above the context line.
pub const QUOTA_CONTEXT_GAP: f64 = 3.0;
/// Right margin of the context line inside its column.
pub const QUOTA_CONTEXT_RIGHT: f64 = 8.0;
/// Percentage column width.
pub const QUOTA_VALUE_COLUMN: f64 = 130.0;
/// Percentage font size (display role); it is centred on the label and context and may reach past them.
pub const QUOTA_VALUE_SIZE: f64 = 40.0;
/// Gap above the quota track.
pub const QUOTA_TRACK_GAP: f64 = 14.4;
/// Height of the quota track.
pub const QUOTA_TRACK_HEIGHT: f64 = 4.0;

/// Line counts of wrapped text, measured with the notch font.
pub trait Measure {
    /// Lines `text` wraps to at `width` DIPs in the bold notch font of `size` DIPs.
    fn lines(&self, text: &str, size: f64, width: f64) -> usize;
}

/// Height of one unwrapped line of `size`.
#[must_use]
pub fn line(size: f64) -> f64 {
    size * LINE_SPACING
}

/// One alert row of a quota card, as measured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuotaRowBox {
    /// Top of the provider header, when this row starts a provider.
    pub header_top: Option<f64>,
    /// Top of the row's grid (below its top margin).
    pub top: f64,
    /// Lines of the context text.
    pub context_lines: usize,
    /// Height of the label and context rows the percentage is centered on.
    pub text_height: f64,
    /// Top of the track.
    pub track_top: f64,
}

/// Measured layout of a quota card.
#[derive(Debug, Clone, PartialEq)]
pub struct QuotaBox {
    /// Card width.
    pub card_width: f64,
    /// Rows, top to bottom, relative to the card's top.
    pub rows: Vec<QuotaRowBox>,
    /// Height of the stacked rows.
    pub content_height: f64,
}

/// Lays out a quota card for a notch `base_width` wide. `headers[i]` tells whether row `i` starts a provider.
#[must_use]
pub fn quota_box(m: &dyn Measure, base_width: f64, headers: &[bool], context: &str) -> QuotaBox {
    let card_width = (base_width - CARD_INSET).max(1.0);
    let context_width = (card_width - QUOTA_VALUE_COLUMN - QUOTA_CONTEXT_RIGHT).max(1.0);
    let context_lines = m.lines(context, QUOTA_CONTEXT_SIZE, context_width).max(1);
    let text_height = line(QUOTA_LABEL_SIZE)
        + QUOTA_CONTEXT_GAP
        + context_lines as f64 * line(QUOTA_CONTEXT_SIZE);
    let mut y = 0.0;
    let mut providers = 0;
    let mut rows = Vec::with_capacity(headers.len());
    for &header in headers {
        let header_top = header.then(|| {
            providers += 1;
            y += if providers > 1 { QUOTA_HEADER_GAP } else { 0.0 };
            let top = y;
            y += QUOTA_LOGO + QUOTA_HEADER_BOTTOM;
            top
        });
        let top = y + QUOTA_ROW_MARGIN;
        let track_top = top + text_height + QUOTA_TRACK_GAP;
        y = track_top + QUOTA_TRACK_HEIGHT + QUOTA_ROW_MARGIN;
        rows.push(QuotaRowBox {
            header_top,
            top,
            context_lines,
            text_height,
            track_top,
        });
    }
    QuotaBox {
        card_width,
        rows,
        content_height: y,
    }
}

/// The notch height a quota card needs (`Math.Max(collapsedHeight, DesiredSize.Height)`).
#[must_use]
pub fn quota_height(collapsed_height: f64, top: f64, card: &QuotaBox) -> f64 {
    collapsed_height.max(top + card.content_height + QUOTA_BOTTOM_MARGIN)
}

/// Top of a content block of `content_height` centered between `top` and the bottom margin of a card
/// `height` tall (`VerticalAlignment="Center"` with margins).
#[must_use]
pub fn centered_top(top: f64, height: f64, bottom_margin: f64, content_height: f64) -> f64 {
    top + ((height - bottom_margin - top) - content_height).max(0.0) / 2.0
}

/// Avatar and app-logo badge of a system notification card, 32 DIPs square.
pub const NOTICE_ICON: f64 = 32.0;
/// Avatar circle diameter.
pub const NOTICE_AVATAR: f64 = 32.0;
/// Gap between the avatar column and the text column.
pub const NOTICE_TEXT_GAP: f64 = 12.0;
/// Title font size (label role).
pub const NOTICE_TITLE_SIZE: f64 = 11.5;
/// Vertical padding around the title line.
pub const NOTICE_TITLE_PAD: f64 = 3.0;
/// Width kept for the arrival time at the end of the title row.
pub const NOTICE_TIME_RESERVE: f64 = 34.0;
/// Body font size.
pub const NOTICE_BODY_SIZE: f64 = 12.5;
/// Body line height.
pub const NOTICE_BODY_LINE: f64 = 16.5;
/// Body lines shown before the rest is cut (`MaxHeight="37"`).
pub const NOTICE_BODY_MAX_LINES: usize = 2;
/// Gap above the body.
pub const NOTICE_BODY_GAP: f64 = 3.3;
/// Padding below the body.
pub const NOTICE_BODY_PAD: f64 = 3.0;
/// Gap above the progress track.
pub const NOTICE_TRACK_GAP: f64 = 12.0;
/// Height of the progress track.
pub const NOTICE_TRACK_HEIGHT: f64 = 4.0;
/// Bottom margin of a system notification card.
pub const NOTICE_BOTTOM_MARGIN: f64 = 15.5;

/// Measured layout of a system notification card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoticeBox {
    /// Card width.
    pub card_width: f64,
    /// Width of the text column.
    pub text_width: f64,
    /// Body lines shown, `0` without a body.
    pub body_lines: usize,
    /// Height of the title and body block.
    pub text_height: f64,
    /// Height of the avatar row: at least the avatar, at most the text block.
    pub row_height: f64,
    /// Whether the progress track is shown below the row.
    pub track: bool,
    /// Height of the row and the track.
    pub content_height: f64,
}

/// Lays out a system notification card `card_width` wide, with the body wrapped by `m`.
#[must_use]
pub fn notice_box(m: &dyn Measure, card_width: f64, body: &str, track: bool) -> NoticeBox {
    let text_width = (card_width - NOTICE_ICON - NOTICE_TEXT_GAP).max(1.0);
    let body_lines = if body.is_empty() {
        0
    } else {
        m.lines(body, NOTICE_BODY_SIZE, text_width)
            .clamp(1, NOTICE_BODY_MAX_LINES)
    };
    let title_h = line(NOTICE_TITLE_SIZE) + NOTICE_TITLE_PAD;
    let body_h = if body_lines == 0 {
        0.0
    } else {
        NOTICE_BODY_GAP + body_lines as f64 * NOTICE_BODY_LINE + NOTICE_BODY_PAD
    };
    let text_height = title_h + body_h;
    let row_height = text_height.max(NOTICE_ICON);
    let track_height = if track {
        NOTICE_TRACK_GAP + NOTICE_TRACK_HEIGHT
    } else {
        0.0
    };
    NoticeBox {
        card_width,
        text_width,
        body_lines,
        text_height,
        row_height,
        track,
        content_height: row_height + track_height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wraps at a fixed number of characters per DIP of width.
    struct Chars(f64);

    impl Measure for Chars {
        fn lines(&self, text: &str, size: f64, width: f64) -> usize {
            let per_line = (width / (size * self.0)).max(1.0) as usize;
            text.chars().count().div_ceil(per_line).max(1)
        }
    }

    #[test]
    fn quota_rows_stack_with_one_header_per_provider() {
        let card = quota_box(&Chars(0.5), 416.0, &[true, false, true], "Remaining");
        assert_eq!(card.rows.len(), 3);
        assert_eq!(card.rows[0].header_top, Some(0.0));
        assert_eq!(card.rows[1].header_top, None);
        let second = card.rows[2].header_top.expect("second provider header");
        let prev_bottom = card.rows[1].track_top + QUOTA_TRACK_HEIGHT + QUOTA_ROW_MARGIN;
        assert!((second - (prev_bottom + QUOTA_HEADER_GAP)).abs() < 1e-9);
        let last = card.rows[2];
        assert!(
            (card.content_height - (last.track_top + QUOTA_TRACK_HEIGHT + QUOTA_ROW_MARGIN)).abs()
                < 1e-9
        );
        assert!(quota_height(32.0, 14.0, &card) > card.content_height);
    }

    #[test]
    fn centered_block_sits_between_the_margins() {
        assert!((centered_top(20.0, 100.0, 10.0, 50.0) - 30.0).abs() < 1e-9);
        assert!((centered_top(20.0, 50.0, 10.0, 50.0) - 20.0).abs() < 1e-9);
    }
}
