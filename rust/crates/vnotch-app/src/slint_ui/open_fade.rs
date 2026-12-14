//! The enter motion of a frameless window: its `open-progress` runs `0 -> 1` on the notch's ease-out when the window
//! is shown, and the panel maps it to opacity and scale.

use std::rc::Rc;
use std::time::Duration;

use slint::{Timer, TimerMode};

use crate::anim::Tween;
use crate::easing::now_ms;

/// Frame step of the motion.
const TICK: Duration = Duration::from_millis(16);

/// Drives one window's `open-progress`; held by the window's owner, so dropping it stops the motion.
#[derive(Default)]
pub(crate) struct OpenFade(Rc<Timer>);

impl OpenFade {
    /// Sets `0` through `set` and runs it to `1` over `duration_ms`. Call just before the window is shown.
    pub(crate) fn play(&self, duration_ms: f64, set: impl Fn(f32) + 'static) {
        let mut tween = Tween::at(0.0);
        tween.retarget(now_ms(), 1.0, duration_ms);
        set(0.0);
        let timer = Rc::downgrade(&self.0);
        self.0.start(TimerMode::Repeated, TICK, move || {
            let now = now_ms();
            set(tween.value(now) as f32);
            if tween.done(now) && let Some(timer) = timer.upgrade() {
                timer.stop();
            }
        });
    }
}
