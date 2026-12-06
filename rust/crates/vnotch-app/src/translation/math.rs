//! Pure layout and progress arithmetic for the translation window.

/// Scroll offset that keeps a caret visible in a viewport.
///
/// `caret` is the `(top, height)` of the caret in content coordinates. `content` and `viewport`
/// are heights in DIPs. The result is clamped to the scrollable range.
#[must_use]
pub fn scroll_to_show(scroll: f32, caret: (f32, f32), content: f32, viewport: f32) -> f32 {
    let (top, height) = caret;
    let shown = if top < scroll {
        top
    } else if top + height > scroll + viewport {
        top + height - viewport
    } else {
        scroll
    };
    shown.clamp(0.0, (content - viewport).max(0.0))
}

/// Whole-number percentage of `done` out of `total`, clamped to 100. `0` when `total` is unknown.
#[must_use]
pub fn percent_of(done: u64, total: u64) -> u32 {
    if total == 0 {
        return 0;
    }
    let percent = (done.saturating_mul(100) / total).min(100);
    u32::try_from(percent).unwrap_or(100)
}

/// `bytes` as C# `FormatTranslationBytes`: gigabytes with two decimals from 1 GB, else megabytes
/// with one decimal.
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        let hundredths = bytes / 10_000_000;
        format!("{}.{:02} GB", hundredths / 100, hundredths % 100)
    } else {
        let tenths = bytes / 100_000;
        format!("{}.{} MB", tenths / 10, tenths % 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_use_gigabytes_from_one_billion() {
        assert_eq!(format_bytes(999_999_999), "999.9 MB");
        assert_eq!(format_bytes(2_489_909_312), "2.48 GB");
        assert_eq!(format_bytes(0), "0.0 MB");
    }

    #[test]
    fn caret_below_viewport_scrolls_it_into_view() {
        // Viewport 64 tall, caret occupies 60..80 of 200 content.
        assert_eq!(scroll_to_show(0.0, (60.0, 20.0), 200.0, 64.0), 16.0);
    }

    #[test]
    fn caret_above_scroll_moves_back_up() {
        assert_eq!(scroll_to_show(40.0, (8.0, 20.0), 200.0, 64.0), 8.0);
    }

    #[test]
    fn caret_already_visible_keeps_scroll() {
        assert_eq!(scroll_to_show(10.0, (30.0, 20.0), 200.0, 64.0), 10.0);
    }

    #[test]
    fn short_content_never_scrolls() {
        assert_eq!(scroll_to_show(0.0, (30.0, 20.0), 40.0, 64.0), 0.0);
        assert_eq!(scroll_to_show(25.0, (30.0, 20.0), 40.0, 64.0), 0.0);
    }

    #[test]
    fn scroll_is_clamped_to_content_end() {
        assert_eq!(scroll_to_show(500.0, (190.0, 20.0), 200.0, 64.0), 136.0);
    }

    #[test]
    fn percent_handles_unknown_total_and_overflow() {
        assert_eq!(percent_of(5, 0), 0);
        assert_eq!(percent_of(50, 200), 25);
        assert_eq!(percent_of(300, 200), 100);
    }
}
