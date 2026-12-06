//! The privacy dot's timeline, as C# `MainWindow.PrivacyIndicators` animates it.
//!
//! Showing fades the dot in over 350 ms (exponential out, 7) and pops it `0 -> 1.2 -> 1`; while shown it
//! breathes between full and 0.4 opacity (sine in-out, 1400 ms each way). Hiding fades out over 250 ms
//! (power in, 2). Outside the compact pill the dot is suppressed at once and restored with a 250 ms fade
//! (power out, 3). A colour change while shown crossfades over 300 ms (sine in-out).

use crate::easing::{Anim, Ease, Motion, keyframes};

const FADE_IN_MS: f64 = 350.0;
const FADE_OUT_MS: f64 = 250.0;
const RESTORE_MS: f64 = 250.0;
const BREATH_HALF_MS: f64 = 1400.0;
const BREATH_LOW: f64 = 0.4;
const COLOR_MS: f64 = 300.0;
const POP: [(f64, f64, Ease); 2] = [(180.0, 1.2, Ease::ExpOut(7.0)), (400.0, 1.0, Ease::Spring)];

/// The dot at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DotFrame {
    /// Opacity, fade times breathing.
    pub opacity: f64,
    /// Scale of the 7-DIP dot.
    pub scale: f64,
    /// Colour channels `0..=255`.
    pub rgb: [f64; 3],
}

/// The dot's state; times are milliseconds on any monotonic clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DotMotion {
    /// Some indicator is in use (`_privacyIndicatorsVisible`).
    wanted: bool,
    /// The dot is laid out (`PrivacyIndicatorPanel.Visibility`), possibly fading out.
    shown: bool,
    panel: Motion,
    breath_start: Option<f64>,
    pop_start: Option<f64>,
    color_from: [f64; 3],
    color_to: [f64; 3],
    color_start: f64,
}

impl Default for DotMotion {
    fn default() -> Self {
        Self {
            wanted: false,
            shown: false,
            panel: Motion::at(0.0),
            breath_start: None,
            pop_start: None,
            color_from: [0.0; 3],
            color_to: [0.0; 3],
            color_start: f64::NEG_INFINITY,
        }
    }
}

impl DotMotion {
    /// Feeds the current indicator colour (`None` when nothing is in use) and whether the notch is the
    /// compact pill, at `now`.
    pub fn update(&mut self, now: f64, color: Option<[f64; 3]>, compact: bool) {
        match (color, self.wanted) {
            (Some(rgb), false) => self.show(now, rgb, compact),
            (None, true) => self.hide(now),
            (Some(rgb), true) => self.keep(now, rgb, compact),
            (None, false) => {
                if !compact {
                    self.suppress();
                }
            }
        }
    }

    fn show(&mut self, now: f64, rgb: [f64; 3], compact: bool) {
        self.wanted = true;
        self.set_color(rgb);
        if compact {
            self.shown = true;
            self.panel
                .play(now, Anim::new(0.0, 1.0, FADE_IN_MS, Ease::ExpOut(7.0)));
            self.pop_start = Some(now);
            self.breath_start = Some(now);
        }
    }

    fn hide(&mut self, now: f64) {
        self.wanted = false;
        self.breath_start = None;
        if self.shown {
            self.panel
                .play(now, Anim::new(1.0, 0.0, FADE_OUT_MS, Ease::PowerIn(2.0)));
        }
    }

    fn keep(&mut self, now: f64, rgb: [f64; 3], compact: bool) {
        if !compact {
            self.suppress();
        } else if !self.shown {
            self.shown = true;
            self.set_color(rgb);
            self.panel
                .play(now, Anim::new(0.0, 1.0, RESTORE_MS, Ease::PowerOut(3.0)));
            self.pop_start = None;
            self.breath_start = Some(now);
        } else if rgb
            .iter()
            .zip(&self.color_to)
            .any(|(a, b)| (a - b).abs() > 1e-9)
        {
            self.color_from = self.color(now);
            self.color_to = rgb;
            self.color_start = now;
        }
    }

    fn suppress(&mut self) {
        self.shown = false;
        self.panel.set(0.0);
        self.breath_start = None;
        self.pop_start = None;
    }

    const fn set_color(&mut self, rgb: [f64; 3]) {
        self.color_from = rgb;
        self.color_to = rgb;
        self.color_start = f64::NEG_INFINITY;
    }

    fn color(&self, now: f64) -> [f64; 3] {
        let t = Ease::SineInOut.apply((now - self.color_start) / COLOR_MS);
        let mix = |i: usize| self.color_from[i] + (self.color_to[i] - self.color_from[i]) * t;
        [mix(0), mix(1), mix(2)]
    }

    /// Jumps to the settled look for `rgb` (or hidden); used by the offscreen snapshot.
    pub fn settle(&mut self, now: f64, color: Option<[f64; 3]>) {
        *self = Self::default();
        if let Some(rgb) = color {
            self.wanted = true;
            self.shown = true;
            self.set_color(rgb);
            self.panel.set(1.0);
            self.breath_start = Some(now);
        }
    }

    /// Whether the dot still needs repainting: shown, or fading out.
    #[must_use]
    pub fn busy(&self, now: f64) -> bool {
        self.shown && (self.wanted || !self.panel.done(now))
    }

    /// The dot at `now`, or `None` while hidden.
    #[must_use]
    pub fn frame(&self, now: f64) -> Option<DotFrame> {
        if !self.shown {
            return None;
        }
        let opacity = self.panel.value(now) * self.breathing(now);
        (opacity > 0.004).then(|| DotFrame {
            opacity,
            scale: self
                .pop_start
                .map_or(1.0, |start| keyframes(0.0, &POP, now - start)),
            rgb: self.color(now),
        })
    }

    /// The breathing factor: `1 -> 0.4 -> 1` every 2.8 s from when the dot appeared.
    fn breathing(&self, now: f64) -> f64 {
        let Some(start) = self.breath_start else {
            return 1.0;
        };
        let phase = (now - start).max(0.0) % (2.0 * BREATH_HALF_MS);
        let t = if phase < BREATH_HALF_MS {
            phase / BREATH_HALF_MS
        } else {
            2.0 - phase / BREATH_HALF_MS
        };
        1.0 - (1.0 - BREATH_LOW) * Ease::SineInOut.apply(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORANGE: [f64; 3] = [255.0, 149.0, 0.0];
    const RED: [f64; 3] = [255.0, 59.0, 48.0];

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn showing_fades_in_pops_and_breathes() {
        let mut dot = DotMotion::default();
        dot.update(0.0, Some(ORANGE), true);
        let start = dot.frame(1.0).expect("fading in");
        assert!(start.opacity < 0.2 && start.scale < 0.2);
        let popped = dot.frame(180.0).expect("shown");
        assert!(close(popped.scale, 1.2));
        assert!(close(dot.frame(500.0).expect("shown").scale, 1.0));
        assert!(close(dot.frame(2_800.0).expect("shown").opacity, 1.0));
        assert!(close(
            dot.frame(1_400.0).expect("shown").opacity,
            BREATH_LOW
        ));
    }

    #[test]
    fn hiding_fades_out_then_stops_repainting() {
        let mut dot = DotMotion::default();
        dot.update(0.0, Some(ORANGE), true);
        dot.update(1_000.0, None, true);
        let fading = dot.frame(1_100.0).expect("fading out");
        assert!(fading.opacity < 1.0 && fading.opacity > 0.0);
        assert!(dot.busy(1_100.0));
        assert!(dot.frame(1_250.0).is_none());
        assert!(!dot.busy(1_250.0));
    }

    #[test]
    fn leaving_the_compact_pill_suppresses_then_restores_without_a_pop() {
        let mut dot = DotMotion::default();
        dot.update(0.0, Some(ORANGE), true);
        dot.update(1_000.0, Some(ORANGE), false);
        assert!(dot.frame(1_000.0).is_none());
        dot.update(2_000.0, Some(ORANGE), true);
        let restored = dot.frame(2_250.0).expect("restored");
        assert!(close(restored.scale, 1.0));
        assert!(
            restored.opacity > 0.8,
            "restore fade done, breathing near full"
        );
    }

    #[test]
    fn indicator_starting_while_expanded_appears_on_collapse() {
        let mut dot = DotMotion::default();
        dot.update(0.0, Some(ORANGE), false);
        assert!(dot.frame(10.0).is_none());
        dot.update(100.0, Some(ORANGE), true);
        assert!(dot.frame(400.0).is_some());
    }

    #[test]
    fn colour_changes_crossfade() {
        let mut dot = DotMotion::default();
        dot.update(0.0, Some(ORANGE), true);
        dot.update(1_000.0, Some(RED), true);
        let mid = dot.frame(1_150.0).expect("shown").rgb;
        assert!(mid[1] < ORANGE[1] && mid[1] > RED[1]);
        assert_eq!(dot.frame(1_300.0).expect("shown").rgb, RED);
    }
}
