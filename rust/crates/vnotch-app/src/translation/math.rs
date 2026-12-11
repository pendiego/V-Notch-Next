//! Pure layout and progress arithmetic for the translation window.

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
    fn percent_handles_unknown_total_and_overflow() {
        assert_eq!(percent_of(5, 0), 0);
        assert_eq!(percent_of(50, 200), 25);
        assert_eq!(percent_of(300, 200), 100);
    }
}
