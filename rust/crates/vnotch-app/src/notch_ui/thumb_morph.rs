//! The artwork's flight between the folded music pill and the expanded Media page (`AnimateThumbnailExpandOverlay`,
//! `AnimateThumbnailCollapseOverlay`): one overlay image moves, grows and rounds over 500 ms on the spring curve
//! (the radius on `_easeExpOut6`) while the pill's thumbnail and the page's cover stay hidden. Pure timeline; the
//! shell pushes the [`Look`] and holds the two covers.

use slint::Image;

use crate::easing::Ease;
use crate::visualizer_math::{THUMB_RADIUS, THUMB_SIZE, compact_placement};

/// `_dur500`.
const MS: f64 = 500.0;
/// The Media page's cover box and corner radius, in page DIPs (`media.slint`).
const COVER: (f32, f32, f32) = (20.0, 44.0, 92.0);
const COVER_RADIUS: f32 = 18.0;

/// Where the artwork is, in notch-local DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Look {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub radius: f32,
}

/// One flight, from the pill's thumbnail to the cover (`expanding`) or back.
pub(crate) struct ThumbMorph {
    start: f64,
    expanding: bool,
    pub image: Image,
    /// The thumbnail's rest box in the folded pill of height `pill_h`.
    rest: (f32, f32),
}

impl ThumbMorph {
    pub(crate) fn new(now: f64, expanding: bool, image: Image, pill_h: f32) -> Self {
        let place = compact_placement(pill_h);
        Self { start: now, expanding, image, rest: (place.thumb_left, place.thumb_top) }
    }

    pub(crate) const fn expanding(&self) -> bool {
        self.expanding
    }

    /// The artwork's box at `now`; `None` once it landed.
    pub(crate) fn look(&self, now: f64) -> Option<Look> {
        let t = (now - self.start) / MS;
        if t >= 1.0 {
            return None;
        }
        let t = t.max(0.0);
        let (from, to) = if self.expanding { (0.0, 1.0) } else { (1.0, 0.0) };
        let e = lerp(from, to, Ease::Spring.apply(t));
        let r = lerp(from, to, Ease::ExpOut(6.0).apply(t));
        Some(Look {
            x: lerp32(self.rest.0, COVER.0, e),
            y: lerp32(self.rest.1, COVER.1, e),
            size: lerp32(THUMB_SIZE, COVER.2, e),
            radius: lerp32(THUMB_RADIUS, COVER_RADIUS, r),
        })
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[allow(clippy::cast_possible_truncation, reason = "DIP values fit in f32")]
fn lerp32(a: f32, b: f32, t: f64) -> f32 {
    lerp(f64::from(a), f64::from(b), t) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanding_flies_from_the_thumbnail_to_the_cover() {
        let m = ThumbMorph::new(0.0, true, Image::default(), 32.0);
        let start = m.look(0.0).expect("running");
        assert!((start.size - THUMB_SIZE).abs() < 0.01 && (start.radius - THUMB_RADIUS).abs() < 0.01);
        let late = m.look(499.0).expect("running");
        assert!((late.size - COVER.2).abs() < 1.5 && (late.x - COVER.0).abs() < 1.5);
        assert!(m.look(500.0).is_none());
    }

    #[test]
    fn collapsing_runs_the_same_path_backwards() {
        let m = ThumbMorph::new(0.0, false, Image::default(), 32.0);
        let start = m.look(0.0).expect("running");
        assert!((start.size - COVER.2).abs() < 0.01 && (start.radius - COVER_RADIUS).abs() < 0.01);
        let late = m.look(499.0).expect("running");
        assert!((late.size - THUMB_SIZE).abs() < 1.5);
    }
}
