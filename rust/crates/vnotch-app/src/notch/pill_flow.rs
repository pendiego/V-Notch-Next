//! The folded pill's liquid motion: the edge's drift and its reach toward the cursor.

use std::f32::consts::TAU;

use vnotch_core::settings::model::NotchSettings;

use crate::pill_motion::PillMotion;

/// Time of one drift cycle at normal speed, in milliseconds.
pub(crate) const DRIFT_PERIOD_MS: f32 = 6000.0;
/// Time constant of the reach easing, in milliseconds.
const REACH_EASE_MS: f32 = 140.0;
/// How far below the pill the cursor still draws the edge toward it, in DIPs.
const REACH_RANGE_DIP: f32 = 90.0;
/// How far past either side of the pill the cursor still counts, in DIPs.
const REACH_SIDE_DIP: f32 = 24.0;

/// Where the pill and the cursor are this frame, in window pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Placement {
    /// Left side, width and bottom of the pill.
    pub pill: (f32, f32, f32),
    /// The cursor, when it is over the window's monitor.
    pub cursor: (f32, f32),
    /// DIP to pixel scale.
    pub scale: f32,
}

/// Drift phase and reach state carried between frames.
#[derive(Debug, Default)]
pub(crate) struct PillFlow {
    phase: f32,
    reach: f32,
    reach_x: f32,
    last_ms: f64,
}

impl PillFlow {
    /// Advances to `now_ms` and returns the motion to draw.
    pub(crate) fn step(&mut self, now_ms: f64, at: &Placement, cfg: &NotchSettings) -> PillMotion {
        let dt = (now_ms - self.last_ms).clamp(0.0, 100.0) as f32;
        self.last_ms = now_ms;
        let animate = cfg.pill_animate;
        if animate {
            self.phase =
                (self.phase + TAU * dt / DRIFT_PERIOD_MS * cfg.pill_wave_speed as f32) % TAU;
        }
        let target = if animate && cfg.pill_cursor_reach {
            Self::target(at)
        } else {
            0.0
        };
        let k = 1.0 - (-dt / REACH_EASE_MS).exp();
        if self.reach < 0.01 {
            self.reach_x = at.cursor.0;
        } else {
            self.reach_x += (at.cursor.0 - self.reach_x) * k;
        }
        self.reach += (target - self.reach) * k;
        PillMotion {
            phase: self.phase,
            depth: if animate { cfg.pill_wave_depth as f32 } else { 0.0 },
            reach_x: self.reach_x,
            reach: self.reach,
            ripple: None,
        }
    }

    /// Whether the edge is still easing back from a reach toward the cursor, so frames must keep coming to finish it.
    pub(crate) fn settling(&self) -> bool {
        self.reach >= 0.01
    }

    /// `1` with the cursor on the pill, fading to `0` at the edge of the reach range below it.
    fn target(at: &Placement) -> f32 {
        let (left, width, bottom) = at.pill;
        let side = REACH_SIDE_DIP * at.scale;
        let (x, y) = at.cursor;
        if x < left - side || x > left + width + side || y < 0.0 {
            return 0.0;
        }
        let below = (y - bottom).max(0.0);
        (1.0 - below / (REACH_RANGE_DIP * at.scale)).clamp(0.0, 1.0)
    }
}
