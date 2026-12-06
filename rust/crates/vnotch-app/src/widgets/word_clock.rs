//! Word clock, ported from `Controls/WordClock.cs` (without the number-roll animation).

use vnotch_core::foundation::controls::{WordClockInput, word_clock_format_time};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::core::Result;

use crate::draw::{Color, DrawCx, FitText, LocalTime, Weight, Widget};
use crate::i18n;

const BOX_DIP: f32 = 92.0;
const FONT_DIP: f32 = 17.0;
const LINE_DIP: f32 = 21.0;

/// The time spelled out in the active language.
#[derive(Debug, Clone, Copy, Default)]
pub struct WordClock;

/// Localized text for `time`, e.g. `"It's\nThree\nTwenty Five"`.
#[must_use]
pub fn format_time(time: &LocalTime) -> String {
    let lang = i18n::language();
    let prefix = i18n::tr("wordClock.prefix");
    let oclock = if time.minute == 0 {
        i18n::tr("wordClock.oclock")
    } else {
        String::new()
    };
    word_clock_format_time(&WordClockInput {
        lang: &lang,
        hour24: time.hour,
        minute: time.minute,
        prefix: &prefix,
        oclock: &oclock,
    })
}

impl Widget for WordClock {
    fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<()> {
        let text = format_time(time);
        let block = FitText {
            text: &text,
            size: FONT_DIP * cx.scale,
            line_height: LINE_DIP * cx.scale,
            weight: Weight::Bold,
            color: Color::WHITE,
            centered: false,
        };
        let center = (
            f32::midpoint(area.left, area.right),
            f32::midpoint(area.top, area.bottom),
        );
        let side = BOX_DIP * cx.scale;
        cx.text_fit(&block, center, (side, side))
    }
}
