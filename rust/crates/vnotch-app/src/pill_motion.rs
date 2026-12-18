//! The folded pill's liquid bottom edge (the Island look): the black silhouette sags in a slow wave between its
//! rounded corners, the thin line inside it follows the same wave at a constant distance, and the edge can drift and reach
//! down toward the cursor.

use std::f32::consts::{FRAC_PI_2, TAU};

/// Width of each flare joining the notch to the top edge of the screen, in DIPs (`LeftEar`/`RightEar`).
pub const EAR_WIDTH_DIP: f32 = 17.0;
/// Height of the flares, in DIPs.
pub const EAR_HEIGHT_DIP: f32 = 16.0;
/// Wavelength of the sag in DIPs.
const WAVE_LENGTH_DIP: f32 = 76.0;
/// Amplitude of the sag around the pill's bottom edge, in DIPs.
pub(crate) const WAVE_DEPTH_DIP: f32 = 2.6;
/// Phase of the sag at the pill's left edge, in radians.
const WAVE_PHASE: f32 = -0.37;
/// Distance of the inner line's centre above the pill's bottom edge, in DIPs.
const LINE_BASE_DIP: f32 = 1.5;
/// How far the edge reaches below the pill toward the cursor, in DIPs. The window region leaves this room.
pub(crate) const REACH_DIP: f32 = 5.0;
/// Half the width of the reaching bulge, in DIPs.
const REACH_SPREAD_DIP: f32 = 16.0;
/// Points per corner arc.
const ARC_STEPS: u32 = 10;
/// Horizontal step of the bottom polyline in DIPs.
const STEP_DIP: f32 = 2.0;
/// Wavelength of the quick ripple that music adds to the edge, in DIPs (fitted to Island's pill: 21.25).
const RIPPLE_LENGTH_DIP: f32 = 21.25;
/// Peak height of that ripple in DIPs (its peak-to-peak swing is twice this; fitted to Island's pill).
const RIPPLE_DEPTH_DIP: f32 = 2.2;
/// How far the music pill's bottom sits below the folded frame, in DIPs (Island's music pill sags lower).
pub(crate) const RIPPLE_DROP_DIP: f32 = 2.0;
/// Distance of the inner line's centre above the music pill's resting bottom, in DIPs (fitted to Island's pill).
const RIPPLE_LINE_BASE_DIP: f32 = 2.44;
/// Room below the folded pill the window region keeps for the edge, in DIPs.
pub(crate) const EDGE_ROOM_DIP: f32 = RIPPLE_DROP_DIP + 2.0 * RIPPLE_DEPTH_DIP + REACH_DIP;

/// What moves the folded pill's edge this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PillMotion {
    /// Drift of the wave in radians.
    pub phase: f32,
    /// Multiplier of the wave's depth; `0` flattens it.
    pub depth: f32,
    /// Window x in pixels the edge reaches toward.
    pub reach_x: f32,
    /// How far the edge has reached, `0..=1`.
    pub reach: f32,
    /// Phase of the music ripple riding on the edge, in radians; `None` when nothing plays.
    pub ripple: Option<f32>,
}

impl Default for PillMotion {
    fn default() -> Self {
        Self {
            phase: 0.0,
            depth: 1.0,
            reach_x: 0.0,
            reach: 0.0,
            ripple: None,
        }
    }
}

impl PillMotion {
    pub(crate) fn at_rest(self) -> Self {
        Self {
            depth: 0.0,
            reach: 0.0,
            ripple: None,
            ..self
        }
    }

    #[allow(clippy::cast_possible_truncation, reason = "pill pixels fit in f32")]
    pub(crate) fn with_reach_in_pill_px(self, left_dip: f64, scale: f32) -> Self {
        Self {
            reach_x: ((f64::from(self.reach_x) - left_dip) * f64::from(scale)) as f32,
            ..self
        }
    }
}

/// Where the folded pill's bottom edge runs, in pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PillEdge {
    /// Left side of the pill.
    pub left: f32,
    /// Width of the pill.
    pub width: f32,
    /// Bottom corner radius.
    pub radius: f32,
    /// DIP to pixel scale.
    pub scale: f32,
    /// What moves the edge.
    pub motion: PillMotion,
}

impl PillEdge {
    fn envelope(&self, x: f32) -> f32 {
        let inner = (x - self.left - self.radius).min(self.left + self.width - self.radius - x);
        let t = (inner / self.radius.max(1.0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// How far the silhouette's bottom rises above the pill's bottom at `x` (negative: it sags below it). At rest the sag
    /// is centred on the pill's bottom edge; while music plays the ripple replaces it and sags the edge below its
    /// resting line, so the silhouette and the inner line ride down together. Zero in the corners.
    pub(crate) fn lift(&self, x: f32) -> f32 {
        let Some(phase) = self.motion.ripple else {
            let k = TAU / (WAVE_LENGTH_DIP * self.scale);
            let wave = -(k * (x - self.left) + WAVE_PHASE + self.motion.phase).sin();
            return WAVE_DEPTH_DIP * self.scale * self.motion.depth * wave * self.envelope(x);
        };
        let k = TAU / (RIPPLE_LENGTH_DIP * self.scale);
        RIPPLE_DEPTH_DIP
            * self.scale
            * ((k * (x - self.left) + phase).sin() - 1.0)
            * self.envelope(x)
    }

    /// How far the edge reaches below the pill's bottom at `x`.
    pub(crate) fn reach_drop(&self, x: f32) -> f32 {
        let m = self.motion;
        if m.reach <= 0.0 {
            return 0.0;
        }
        let spread = REACH_SPREAD_DIP * self.scale;
        let d = (x - m.reach_x) / spread;
        REACH_DIP * self.scale * m.reach * (-d * d).exp() * self.envelope(x)
    }

    /// How far the music pill's bottom sits below the folded frame, in pixels; zero unless music plays.
    pub(crate) fn ripple_drop(&self) -> f32 {
        if self.motion.ripple.is_some() {
            RIPPLE_DROP_DIP * self.scale
        } else {
            0.0
        }
    }

    /// How far above the bottom of the pill the inner line runs at `x`: a fixed distance above the silhouette, so
    /// the line rises and falls with it (and with the reach toward the cursor) instead of drifting away from it.
    pub(crate) fn line_rise(&self, x: f32) -> f32 {
        let base = if self.motion.ripple.is_some() {
            RIPPLE_LINE_BASE_DIP
        } else {
            LINE_BASE_DIP
        };
        base * self.scale + self.lift(x) - self.reach_drop(x) - self.ripple_drop()
    }

    pub(crate) fn line_corner_inset(&self, half_stroke: f32) -> f32 {
        let r = self.radius;
        let rise = (self.line_rise(self.left) + self.ripple_drop() - half_stroke).clamp(0.0, r);
        r - (r * r - (r - rise) * (r - rise)).sqrt()
    }

    /// The silhouette's outline from `top` (above the screen edge) down to `bottom`, its bottom edge sagging by
    /// `amount` (`0..=1`) of the full wave, as a closed polygon: top-left, top-right, the right corner arc, the
    /// bottom edge right to left, then the left corner arc. Shared by the former painter and the Slint notch.
    pub(crate) fn outline_points(&self, (top, bottom): (f32, f32), amount: f32) -> Vec<(f32, f32)> {
        let bottom = bottom + self.ripple_drop();
        let right = self.left + self.width;
        let r = self.radius.min(self.width / 2.0).min(bottom - top);
        let mut points = vec![(self.left, top), (right, top)];
        for i in 0..=ARC_STEPS {
            let a = FRAC_PI_2 * i as f32 / ARC_STEPS as f32;
            points.push((right - r + r * a.cos(), bottom - r + r * a.sin()));
        }
        let mut x = right - r;
        while x > self.left + r {
            x = (x - STEP_DIP * self.scale).max(self.left + r);
            points.push((
                x,
                bottom - amount * self.lift(x) + amount * self.reach_drop(x),
            ));
        }
        for i in 0..=ARC_STEPS {
            let a = FRAC_PI_2 + FRAC_PI_2 * i as f32 / ARC_STEPS as f32;
            points.push((self.left + r + r * a.cos(), bottom - r + r * a.sin()));
        }
        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(phase: f32, reach: f32) -> PillEdge {
        PillEdge {
            left: 0.0,
            width: 300.0,
            radius: 18.0,
            scale: 1.25,
            motion: PillMotion {
                phase,
                depth: 1.0,
                reach_x: 140.0,
                reach,
                ripple: None,
            },
        }
    }

    #[test]
    fn the_line_keeps_a_constant_distance_from_the_silhouette() {
        for (phase, reach) in [(0.0, 0.0), (2.0, 0.0), (1.0, 1.0)] {
            let e = edge(phase, reach);
            let gap = |x: f32| e.line_rise(x) + e.reach_drop(x) - e.lift(x);
            let first = gap(60.0);
            for x in (40..260).step_by(7) {
                assert!((gap(x as f32) - first).abs() < 1e-3, "gap drifts at x={x}");
            }
        }
    }

    #[test]
    fn the_line_ends_on_the_corner_arc() {
        let mut e = edge(0.0, 0.0);
        e.motion.ripple = Some(0.0);
        let r = e.radius;
        let above_body = e.line_rise(e.left) + e.ripple_drop();
        for half_stroke in [0.0, 1.0, above_body] {
            let x = e.left + e.line_corner_inset(half_stroke);
            let rise = above_body - half_stroke;
            let distance = (x - (e.left + r)).hypot(r - rise);
            assert!((distance - r).abs() < 1e-3, "half stroke {half_stroke} ends off the arc");
        }
    }

    #[test]
    fn the_edge_room_holds_the_ripple_and_the_reach_together() {
        for phase in [0.0, 1.0, 2.5, 4.0] {
            let mut e = edge(0.0, 1.0);
            e.motion.ripple = Some(phase);
            let lowest = e
                .outline_points((-20.0, 0.0), 1.0)
                .iter()
                .map(|p| p.1)
                .fold(f32::MIN, f32::max);
            assert!(lowest <= EDGE_ROOM_DIP * e.scale + 1e-3, "phase {phase}: {lowest}");
        }
    }
}
