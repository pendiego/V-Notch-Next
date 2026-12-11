//! Digital clock, ported from `Controls/DigitalClock.cs` (without the number-roll animation).

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Result};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

use crate::draw::{Color, FitText, LocalTime, Weight};
#[cfg(windows)]
use crate::draw::{DrawCx, Widget};

const BOX_DIP: f32 = 92.0;
const FONT_DIP: f32 = 48.0;
const LINE_DIP: f32 = 40.0;

/// `HH:mm`, or `HH` over `mm` when stacked.
#[derive(Debug, Clone, Copy, Default)]
pub struct DigitalClock {
    /// Put hours and minutes on two lines.
    pub stacked: bool,
}

/// Text shown for `time`.
#[must_use]
pub fn format_time(time: &LocalTime, stacked: bool) -> String {
    let separator = if stacked { '\n' } else { ':' };
    format!("{:02}{separator}{:02}", time.hour, time.minute)
}

#[cfg(windows)]
impl Widget for DigitalClock {
    fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<()> {
        let text = format_time(time, self.stacked);
        let block = FitText {
            text: &text,
            size: FONT_DIP * cx.scale,
            line_height: LINE_DIP * cx.scale,
            weight: Weight::Heavy,
            color: Color::WHITE,
            centered: true,
        };
        let center = (
            f32::midpoint(area.left, area.right),
            f32::midpoint(area.top, area.bottom),
        );
        let side = BOX_DIP * cx.scale;
        cx.text_fit(&block, center, (side, side))
    }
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
