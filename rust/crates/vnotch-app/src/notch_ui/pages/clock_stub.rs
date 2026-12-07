//! Stub page proving the page contract end to end until the real pages land in wave N1: it pushes the local time once a
//! second, sleeps between seconds ([`Wake::After`]), and counts presses on its face through a bridge callback.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::ComponentHandle;
use vnotch_core::platform::shell_state::NotchView;

use super::{NotchPage, PageCx};
use crate::draw::LocalTime;
use crate::notch_ui::bridge::Wake;
use crate::slint_ui::generated::ClockStubBridge;

/// The clock stub's model: the text it last pushed and the presses counted by its callback.
#[derive(Default)]
pub(crate) struct ClockStub {
    taps: Rc<Cell<i32>>,
    shown: Option<(String, String, i32)>,
}

/// `HH:MM:SS` and `YYYY-MM-DD` of `t`.
fn texts(t: &LocalTime) -> (String, String) {
    (
        format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second),
        format!("{:04}-{:02}-{:02}", t.year, t.month, t.day),
    )
}

/// Time left until the next whole second after `millisecond`.
fn until_next_second(millisecond: i32) -> Duration {
    Duration::from_millis(u64::try_from(1000 - millisecond.clamp(0, 999)).unwrap_or(1000))
}

impl NotchPage for ClockStub {
    fn id(&self) -> &'static str {
        "clock-stub"
    }

    fn view(&self) -> NotchView {
        NotchView::Media
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        let taps = Rc::clone(&self.taps);
        let frames = cx.frames.clone();
        cx.ui.global::<ClockStubBridge<'_>>().on_tapped(move || {
            taps.set(taps.get().saturating_add(1));
            frames.request();
        });
    }

    fn sync(&mut self, cx: &PageCx<'_>, _now: Instant) -> Wake {
        let t = LocalTime::now();
        let (time, date) = texts(&t);
        let next = (time, date, self.taps.get());
        if self.shown.as_ref() != Some(&next) {
            let bridge = cx.ui.global::<ClockStubBridge<'_>>();
            bridge.set_time(next.0.as_str().into());
            bridge.set_date(next.1.as_str().into());
            bridge.set_taps(next.2);
            self.shown = Some(next);
        }
        Wake::After(until_next_second(t.millisecond))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_wakes_on_the_next_second() {
        assert_eq!(until_next_second(250), Duration::from_millis(750));
        assert_eq!(until_next_second(999), Duration::from_millis(1));
        assert_eq!(until_next_second(-5), Duration::from_millis(1000));
    }

    #[test]
    fn the_stub_formats_time_and_date() {
        let t = LocalTime {
            hour: 7,
            minute: 5,
            second: 9,
            millisecond: 0,
            day: 6,
            month: 12,
            year: 2026,
        };
        assert_eq!(texts(&t), ("07:05:09".to_owned(), "2026-12-06".to_owned()));
    }
}
