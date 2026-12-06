//! Month grid math for the Timer page calendar.

/// Number of days in `month` (`1..=12`) of `year`.
#[must_use]
pub fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Weekday of `year-month-day`, `0` for Sunday (Sakamoto's method).
#[must_use]
pub fn weekday(year: i32, month: i32, day: i32) -> i32 {
    const OFFSETS: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    (y + y / 4 - y / 100 + y / 400 + OFFSETS[(month - 1) as usize % 12] + day).rem_euclid(7)
}

/// Weekday of the first of `month` in `year`, `0` for Sunday.
#[must_use]
pub fn first_weekday(year: i32, month: i32) -> i32 {
    weekday(year, month, 1)
}

/// The date `days` after `year-month-day` (before it when negative), as `(year, month, day)`.
#[must_use]
pub fn add_days(year: i32, month: i32, day: i32, days: i32) -> (i32, i32, i32) {
    let (mut y, mut m, mut d) = (year, month, day + days);
    while d > days_in_month(y, m) {
        d -= days_in_month(y, m);
        (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    }
    while d < 1 {
        (y, m) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
        d += days_in_month(y, m);
    }
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn december_2025_starts_on_monday() {
        assert_eq!(first_weekday(2025, 12), 1);
        assert_eq!(days_in_month(2025, 12), 31);
    }

    #[test]
    fn leap_february() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(first_weekday(2024, 2), 4);
    }

    #[test]
    fn add_days_crosses_month_and_year() {
        assert_eq!(add_days(2024, 2, 28, 1), (2024, 2, 29));
        assert_eq!(add_days(2025, 2, 28, 1), (2025, 3, 1));
        assert_eq!(add_days(2024, 12, 31, 1), (2025, 1, 1));
        assert_eq!(add_days(2025, 1, 1, -1), (2024, 12, 31));
        assert_eq!(add_days(2025, 3, 3, -5), (2025, 2, 26));
    }

    #[test]
    fn weekday_of_a_date() {
        assert_eq!(weekday(2025, 12, 4), 4);
        assert_eq!(weekday(2024, 2, 29), 4);
    }
}
