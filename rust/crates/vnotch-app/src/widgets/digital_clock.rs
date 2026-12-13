//! Digital clock, ported from `Controls/DigitalClock.cs` (without the number-roll animation).

use crate::draw::LocalTime;

/// Text shown for `time`.
#[must_use]
pub fn format_time(time: &LocalTime, stacked: bool) -> String {
    let separator = if stacked { '\n' } else { ':' };
    format!("{:02}{separator}{:02}", time.hour, time.minute)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: i32, minute: i32) -> LocalTime {
        LocalTime {
            hour,
            minute,
            second: 0,
            millisecond: 0,
            day: 1,
            month: 1,
            year: 2000,
        }
    }

    #[test]
    fn pads_and_uses_24_hour_clock() {
        assert_eq!(format_time(&at(7, 5), false), "07:05");
        assert_eq!(format_time(&at(19, 40), false), "19:40");
    }

    #[test]
    fn stacked_splits_hours_and_minutes() {
        assert_eq!(format_time(&at(7, 5), true), "07\n05");
    }
}
