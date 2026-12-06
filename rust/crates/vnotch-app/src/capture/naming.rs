//! File names of saved captures: a timestamp stem, numbered when the name is already taken.

/// Local wall-clock time of a capture, to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// Four-digit year.
    pub year: u16,
    /// Month, 1 to 12.
    pub month: u16,
    /// Day of the month.
    pub day: u16,
    /// Hour, 0 to 23.
    pub hour: u16,
    /// Minute, 0 to 59.
    pub minute: u16,
    /// Second, 0 to 59.
    pub second: u16,
}

/// The file stem of a capture taken at `stamp`, such as `Notch_20261204-103105`.
#[must_use]
pub fn stem(stamp: Stamp) -> String {
    format!(
        "{name}_{:04}{:02}{:02}-{:02}{:02}{:02}",
        stamp.year,
        stamp.month,
        stamp.day,
        stamp.hour,
        stamp.minute,
        stamp.second,
        name = vnotch_core::branding::DISPLAY_NAME
    )
}

/// `stem.ext`, or `stem-2.ext`, `stem-3.ext`, … for the first name `taken` does not report as used.
#[must_use]
pub fn unique_file_name(stem: &str, ext: &str, taken: impl Fn(&str) -> bool) -> String {
    let first = format!("{stem}.{ext}");
    if !taken(&first) {
        return first;
    }
    let mut n = 2_u32;
    loop {
        let name = format!("{stem}-{n}.{ext}");
        if !taken(&name) {
            return name;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{Stamp, stem, unique_file_name};

    #[test]
    fn stem_is_sortable_and_zero_padded() {
        let stamp = Stamp {
            year: 2026,
            month: 2,
            day: 4,
            hour: 9,
            minute: 5,
            second: 7,
        };
        assert_eq!(
            stem(stamp),
            format!("{}_20260204-090507", vnotch_core::branding::DISPLAY_NAME)
        );
    }

    #[test]
    fn free_name_is_used_as_is() {
        assert_eq!(unique_file_name("a", "png", |_| false), "a.png");
    }

    #[test]
    fn taken_names_get_a_counter() {
        let taken = ["a.png", "a-2.png"];
        assert_eq!(
            unique_file_name("a", "png", |n| taken.contains(&n)),
            "a-3.png"
        );
    }
}
