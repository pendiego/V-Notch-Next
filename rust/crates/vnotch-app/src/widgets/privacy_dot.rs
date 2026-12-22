//! The privacy dot in the collapsed notch: shown while the microphone, camera, screen recording or location is in use.
//!
//! Colour priority and placement follow the C# `MainWindow.PrivacyIndicators`; the timeline is in
//! [`super::dot_motion`].

use std::cell::{Cell, RefCell};

use super::canvas::shim::RectF;
use vnotch_core::privacy::PrivacyIndicatorState;

use super::canvas::Canvas;
use super::dot_motion::DotMotion;
use crate::draw::Color;
use crate::ticks::now_ticks;

/// `PrivacyDotSize`.
const DIAMETER: f32 = 7.0;
const RIGHT_MARGIN: f32 = 27.0;
/// The music pill keeps the dot this much farther from its right edge, in DIPs (`PrivacyDotCompactMusicRightMargin`).
pub const MUSIC_RIGHT_SHIFT: f32 = 7.0;
/// Space between the dot and the temperature it keeps clear of, in DIPs.
const GAP: f32 = 7.0;
/// Gap between the pair of dots and the temperature, in DIPs.
const PAIR_GAP: f32 = 9.0;
/// Centre-to-centre distance of the microphone and camera dots, in DIPs.
const PAIR_SPACING: f32 = 12.0;
/// Downward offset of the dot pair from the pill's centre, in DIPs.
const PAIR_DROP_DIP: f32 = 0.0;
/// Halo rings around a dot as (outset in DIPs, opacity): one soft disc of the dot's colour.
const GLOW_RINGS: [(f32, f32); 1] = [(2.2, 0.35)];
/// How far the halo reaches past the dot, in DIPs.
const HALO: f32 = 2.2;

/// The original's colours (`_screenRecColor`, `_micColor`, `_camColor`, `_locationColor`).
const SCREEN_RECORDING: [f64; 3] = [255.0, 59.0, 48.0];
const MICROPHONE: [f64; 3] = [255.0, 149.0, 0.0];
const CAMERA: [f64; 3] = [48.0, 209.0, 88.0];
const LOCATION: [f64; 3] = [0.0, 174.0, 239.0];

/// The dot colour for the highest-priority active indicator: screen recording, microphone, camera, location.
#[must_use]
pub fn color_for(state: &PrivacyIndicatorState) -> Option<[f64; 3]> {
    if state.screen_recording_active {
        Some(SCREEN_RECORDING)
    } else if state.microphone_in_use {
        Some(MICROPHONE)
    } else if state.camera_in_use {
        Some(CAMERA)
    } else if state.location_in_use {
        Some(LOCATION)
    } else {
        None
    }
}

/// Width the dot (or the mic and camera pair) takes left of the weather, in DIPs: from the weather's left edge to the
/// dot's far side, glow included; 0 when no dot shows. Rows that end with the weather keep this clear.
#[must_use]
pub fn reserved_dip(state: &PrivacyIndicatorState) -> f32 {
    if state.microphone_in_use && state.camera_in_use && !state.screen_recording_active {
        PAIR_GAP + PAIR_SPACING + DIAMETER + HALO
    } else if color_for(state).is_some() {
        GAP + DIAMETER + HALO
    } else {
        0.0
    }
}

/// Reach of the dot (or the mic and camera pair) from the pill's right end when no temperature is shown, halo
/// included, in DIPs; 0 when no dot shows.
#[must_use]
pub fn edge_reach_dip(state: &PrivacyIndicatorState) -> f32 {
    if state.microphone_in_use && state.camera_in_use && !state.screen_recording_active {
        RIGHT_MARGIN + PAIR_SPACING + DIAMETER + HALO
    } else if color_for(state).is_some() {
        RIGHT_MARGIN + DIAMETER + HALO
    } else {
        0.0
    }
}

/// How far from the pill's right edge the dot (or the mic and camera pair) reaches, halo included, plus a small
/// slack, in DIPs, when there is no temperature to keep clear of. `dot_dip` is [`reserved_dip`] of the same state.
#[must_use]
pub fn margin_reserved_dip(dot_dip: f32) -> f32 {
    let span = if dot_dip >= PAIR_GAP + PAIR_SPACING + DIAMETER + HALO {
        PAIR_SPACING + DIAMETER + HALO
    } else {
        DIAMETER + HALO
    };
    RIGHT_MARGIN + span + 6.0
}

/// The dot's timeline and whether the notch is currently the compact pill.
#[derive(Debug)]
pub struct DotAnimation {
    compact: Cell<bool>,
    motion: RefCell<DotMotion>,
}

impl Default for DotAnimation {
    fn default() -> Self {
        Self::new()
    }
}

impl DotAnimation {
    /// Creates the animation.
    #[must_use]
    pub fn new() -> Self {
        Self {
            compact: Cell::new(true),
            motion: RefCell::new(DotMotion::default()),
        }
    }

    /// Whether the notch rests collapsed with no animation running; elsewhere the dot is suppressed
    /// (`IsCompactPillForPrivacyIndicator`).
    pub fn set_compact(&self, compact: bool) {
        self.compact.set(compact);
    }

    /// Advances the timeline for `state`; returns whether the dot still needs repainting.
    pub fn update(&self, state: &PrivacyIndicatorState) -> bool {
        let now = now_ms();
        let mut motion = self.motion.borrow_mut();
        motion.update(now, color_for(state), self.compact.get());
        motion.busy(now)
    }

    /// Draws the dot in the collapsed notch `area` (window pixels) for `state`. `place` is the notch area and the left
    /// edge of the weather, when the pill's row ends with one: the dot then sits just left of it instead of under it.
    ///
    /// # Errors
    /// Returns the failing painter call.
    pub fn draw(
        &self,
        cx: &dyn Canvas,
        place: (RectF, Option<f32>),
        state: &PrivacyIndicatorState,
    ) -> super::canvas::shim::Result<()> {
        let (area, keep_left_of) = place;
        self.update(state);
        if state.microphone_in_use && state.camera_in_use && !state.screen_recording_active {
            return draw_pair(cx, area, keep_left_of);
        }
        let Some(frame) = self.motion.borrow().frame(now_ms()) else {
            return Ok(());
        };
        let [r, g, b] = frame.rgb.map(|c| c.round().clamp(0.0, 255.0) as u8);
        let alpha = (frame.opacity * 255.0).round().clamp(0.0, 255.0) as u8;
        let radius = DIAMETER / 2.0 * frame.scale as f32 * cx.scale();
        let center = dot_center(cx.scale(), area, keep_left_of, GAP);
        glow(cx, center, radius, (frame.rgb, frame.opacity as f32))?;
        cx.circle(center, radius, Color(r, g, b, alpha))
    }
}

/// Draws the soft coloured halo of a dot centred on `center`, fading out over [`GLOW_RINGS`].
fn glow(
    cx: &dyn Canvas,
    center: (f32, f32),
    radius: f32,
    (rgb, opacity): ([f64; 3], f32),
) -> super::canvas::shim::Result<()> {
    let [r, g, b] = rgb.map(|c| c.round().clamp(0.0, 255.0) as u8);
    for (outset, alpha) in GLOW_RINGS {
        let a = (alpha * opacity * 255.0).round().clamp(0.0, 255.0) as u8;
        cx.circle(center, radius + outset * cx.scale(), Color(r, g, b, a))?;
    }
    Ok(())
}

/// Centre of the dot in window pixels: vertically centred like the rest of the pill's content, at the right margin
/// or, when `keep_left_of` names the weather's left edge, `gap` DIPs to its left.
fn dot_center(scale: f32, area: RectF, keep_left_of: Option<f32>, gap: f32) -> (f32, f32) {
    let radius = DIAMETER / 2.0 * scale;
    let at_margin = area.right - RIGHT_MARGIN * scale - radius;
    let x = keep_left_of.map_or(at_margin, |edge| at_margin.min(edge - gap * scale - radius));
    (x, f32::midpoint(area.top, area.bottom))
}

/// Draws the microphone (orange) and camera (green) dots side by side, as Island's pill does when both are in use.
fn draw_pair(
    cx: &dyn Canvas,
    area: RectF,
    keep_left_of: Option<f32>,
) -> super::canvas::shim::Result<()> {
    let radius = DIAMETER / 2.0 * cx.scale();
    let (right, y) = dot_center(cx.scale(), area, keep_left_of, PAIR_GAP);
    let y = y + PAIR_DROP_DIP * cx.scale();
    glow(
        cx,
        (right - PAIR_SPACING * cx.scale(), y),
        radius,
        (MICROPHONE, 1.0),
    )?;
    cx.circle(
        (right - PAIR_SPACING * cx.scale(), y),
        radius,
        solid(MICROPHONE),
    )?;
    glow(cx, (right, y), radius, (CAMERA, 1.0))?;
    cx.circle((right, y), radius, solid(CAMERA))
}

/// Opaque colour of an `[r, g, b]` palette entry.
fn solid(rgb: [f64; 3]) -> Color {
    let [r, g, b] = rgb.map(|c| c.round().clamp(0.0, 255.0) as u8);
    Color(r, g, b, 255)
}

fn now_ms() -> f64 {
    now_ticks() as f64 / 10_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: RectF = RectF {
        left: 0.0,
        top: 4.0,
        right: 300.0,
        bottom: 40.0,
    };

    #[test]
    fn the_dot_is_centred_vertically_in_the_pill() {
        assert!((dot_center(1.0, AREA, None, GAP).1 - 22.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_dot_stays_at_the_margin_when_no_temperature_is_shown() {
        let x = dot_center(1.0, AREA, None, GAP).0;
        assert!((x - (300.0 - RIGHT_MARGIN - DIAMETER / 2.0)).abs() < f32::EPSILON);
    }

    #[test]
    fn the_dot_clears_a_temperature_that_reaches_past_the_margin() {
        let edge = 300.0 - 16.0 - 24.0;
        let x = dot_center(1.0, AREA, Some(edge), GAP).0;
        assert!(
            x + DIAMETER / 2.0 + GAP <= edge + f32::EPSILON,
            "dot right edge {} vs {edge}",
            x + DIAMETER / 2.0
        );
    }

    #[test]
    fn a_distant_temperature_does_not_pull_the_dot_to_the_right() {
        let x = dot_center(1.0, AREA, Some(290.0), GAP).0;
        assert!((x - dot_center(1.0, AREA, None, GAP).0).abs() < f32::EPSILON);
    }
}
