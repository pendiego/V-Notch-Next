//! Frame pacing of the Slint notch. One Slint timer drives the shell's tick: at the animation rate (the settings'
//! target fps, capped by the monitor's refresh rate) while something moves, at a page's own slower period while only
//! it waits (a clock's next second), and not at all while the notch is idle. Slint redraws only what a tick changed,
//! so an idle notch requests no frames.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::{Timer, TimerMode};

/// When the shell or a page wants its next tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wake {
    /// Nothing moves: no tick until input or a feed asks for one.
    Idle,
    /// Something animates: tick again at the animation rate.
    Frame,
    /// Tick again after this long (never faster than the animation rate).
    After(Duration),
}

impl Wake {
    /// The sooner of two wakes.
    #[must_use]
    pub(crate) fn min(self, other: Self) -> Self {
        match (self, other) {
            (Self::Frame, _) | (_, Self::Frame) => Self::Frame,
            (Self::Idle, w) | (w, Self::Idle) => w,
            (Self::After(a), Self::After(b)) => Self::After(a.min(b)),
        }
    }
}

/// The timer period for `wake` with the animation rate's period `cap`; `None` stops the timer.
#[must_use]
pub(crate) fn interval(wake: Wake, cap: Duration) -> Option<Duration> {
    match wake {
        Wake::Idle => None,
        Wake::Frame => Some(cap),
        Wake::After(d) => Some(d.max(cap)),
    }
}

/// The period of `fps` frames per second, `fps` clamped to 1..=1000.
#[must_use]
pub(crate) fn frame_period(fps: f64) -> Duration {
    Duration::from_secs_f64(1.0 / fps.clamp(1.0, 1000.0))
}

/// A cheap handle a page keeps to ask the shell for a tick (after input or when its feed changed). Ticks requested
/// before the next one runs collapse into one.
#[derive(Clone)]
pub(crate) struct FrameRequest(Rc<dyn Fn()>);

impl FrameRequest {
    /// Wraps the shell's request function.
    pub(crate) fn new(request: impl Fn() + 'static) -> Self {
        Self(Rc::new(request))
    }

    /// Asks for a tick as soon as the animation rate allows.
    pub(crate) fn request(&self) {
        (self.0)();
    }
}

/// The tick timer and the period it runs at.
pub(crate) struct Pacer {
    timer: Timer,
    cap: Cell<Duration>,
    running: Cell<Option<Duration>>,
    tick: Rc<dyn Fn()>,
}

impl Pacer {
    /// A stopped pacer that calls `tick` on every tick, at most every `cap`.
    pub(crate) fn new(cap: Duration, tick: impl Fn() + 'static) -> Self {
        Self {
            timer: Timer::default(),
            cap: Cell::new(cap),
            running: Cell::new(None),
            tick: Rc::new(tick),
        }
    }

    /// Changes the animation rate's period (a settings or monitor change).
    pub(crate) fn set_cap(&self, cap: Duration) {
        self.cap.set(cap);
        if self.running.get().is_some_and(|d| d < cap) {
            self.run(Some(cap));
        }
    }

    /// Arms the timer for what the last tick asked for.
    pub(crate) fn schedule(&self, wake: Wake) {
        self.run(interval(wake, self.cap.get()));
    }

    /// A tick at the animation rate, unless one at that rate is already armed.
    pub(crate) fn request(&self) {
        let cap = self.cap.get();
        if self.running.get() != Some(cap) {
            self.run(Some(cap));
        }
    }

    fn run(&self, period: Option<Duration>) {
        if self.running.get() == period {
            return;
        }
        self.running.set(period);
        match period {
            None => self.timer.stop(),
            Some(d) if self.timer.running() => self.timer.set_interval(d),
            Some(d) => {
                let tick = Rc::clone(&self.tick);
                self.timer.start(TimerMode::Repeated, d, move || tick());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAP: Duration = Duration::from_millis(8);

    #[test]
    fn an_idle_notch_stops_ticking() {
        assert_eq!(interval(Wake::Idle, CAP), None);
        assert_eq!(interval(Wake::Idle.min(Wake::Idle), CAP), None);
    }

    #[test]
    fn animation_wins_over_a_page_waiting() {
        let page = Wake::After(Duration::from_millis(400));
        assert_eq!(Wake::Frame.min(page), Wake::Frame);
        assert_eq!(page.min(Wake::Idle), page);
        assert_eq!(interval(page, CAP), Some(Duration::from_millis(400)));
    }

    #[test]
    fn no_wake_runs_faster_than_the_animation_rate() {
        assert_eq!(
            interval(Wake::After(Duration::from_millis(1)), CAP),
            Some(CAP)
        );
        assert_eq!(interval(Wake::Frame, CAP), Some(CAP));
    }

    #[test]
    fn the_frame_period_follows_the_capped_rate() {
        assert_eq!(frame_period(125.0), CAP);
        assert_eq!(frame_period(0.0), Duration::from_secs(1));
        assert_eq!(frame_period(1e9), Duration::from_millis(1));
    }
}
