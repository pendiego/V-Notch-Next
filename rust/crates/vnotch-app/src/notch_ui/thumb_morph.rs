//! The artwork's flight between the folded music pill and the expanded Media page (`AnimateThumbnailExpandOverlay`,
//! `AnimateThumbnailCollapseOverlay`): one overlay image moves, grows and rounds over 500 ms on the spring curve
//! (the radius on `_easeExpOut6`) while the pill's thumbnail and the page's cover stay hidden. Pure timeline; the
//! shell pushes the [`Look`] and holds the two covers.

use slint::Image;

use crate::easing::Ease;
use crate::visualizer_math::{THUMB_RADIUS, THUMB_SIZE, compact_placement};

/// `_dur500`.
pub(crate) const MS: f64 = 500.0;
/// The Media page's cover box and corner radius, in page DIPs (`media.slint`).
const COVER: Look = Look { x: 20.0, y: 44.0, size: 92.0, radius: 14.0 };

const fn cover(radius_scale: f32) -> Look {
    Look {
        x: COVER.x,
        y: COVER.y,
        size: COVER.size,
        radius: COVER.radius * radius_scale,
    }
}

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
    /// The flight's length at the settings' animation speed.
    ms: f64,
    expanding: bool,
    pub image: Image,
    /// The thumbnail's rest box in the folded pill.
    rest: Look,
    from: Look,
}

impl ThumbMorph {
    pub(crate) fn new(now: f64, ms: f64, expanding: bool, image: Image, pill_h: f32) -> Self {
        let place = compact_placement(pill_h);
        let rest = Look { x: place.thumb_left, y: place.thumb_top, size: THUMB_SIZE, radius: THUMB_RADIUS };
        let cover_box = cover(crate::theme::look().radius_scale);
        Self { start: now, ms, expanding, image, rest, from: if expanding { rest } else { cover_box } }
    }

    pub(crate) const fn expanding(&self) -> bool {
        self.expanding
    }

    /// The flight back (or on) from where this one is at `now`, so a reversal does not jump to the cover; `None`
    /// once this one landed.
    pub(crate) fn reversed(&self, now: f64, ms: f64, expanding: bool) -> Option<Self> {
        let from = self.look(now)?;
        Some(Self { start: now, ms, expanding, image: self.image.clone(), rest: self.rest, from })
    }

    /// The artwork's box at `now`; `None` once it landed.
    pub(crate) fn look(&self, now: f64) -> Option<Look> {
        let t = (now - self.start) / self.ms;
        if t >= 1.0 {
            return None;
        }
        let t = t.max(0.0);
        let to = if self.expanding {
            cover(crate::theme::look().radius_scale)
        } else {
            self.rest
        };
        let e = Ease::Spring.apply(t);
        let r = Ease::ExpOut(6.0).apply(t);
        Some(Look {
            x: lerp32(self.from.x, to.x, e),
            y: lerp32(self.from.y, to.y, e),
            size: lerp32(self.from.size, to.size, e),
            radius: lerp32(self.from.radius, to.radius, r),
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
        let m = ThumbMorph::new(0.0, MS, true, Image::default(), 32.0);
        let start = m.look(0.0).expect("running");
        assert!((start.size - THUMB_SIZE).abs() < 0.01 && (start.radius - THUMB_RADIUS).abs() < 0.01);
        let late = m.look(499.0).expect("running");
        assert!((late.size - COVER.size).abs() < 1.5 && (late.x - COVER.x).abs() < 1.5);
        assert!(m.look(500.0).is_none());
    }

    #[test]
    fn collapsing_runs_the_same_path_backwards() {
        let m = ThumbMorph::new(0.0, MS, false, Image::default(), 32.0);
        let start = m.look(0.0).expect("running");
        assert!((start.size - COVER.size).abs() < 0.01 && (start.radius - COVER.radius).abs() < 0.01);
        let late = m.look(499.0).expect("running");
        assert!((late.size - THUMB_SIZE).abs() < 1.5);
    }

    #[test]
    fn the_cover_radius_follows_the_radius_scale() {
        assert_eq!(cover(1.0), COVER);
        assert!((cover(1.5).radius - COVER.radius * 1.5).abs() < 1e-6);
        assert!((cover(0.4).radius - COVER.radius * 0.4).abs() < 1e-6);
    }

    #[test]
    fn the_flight_length_follows_the_given_duration() {
        let m = ThumbMorph::new(0.0, 250.0, true, Image::default(), 32.0);
        assert!(m.look(249.0).is_some() && m.look(250.0).is_none());
    }

    #[test]
    fn a_collapse_mid_flight_starts_from_where_the_flight_is() {
        let open = ThumbMorph::new(0.0, MS, true, Image::default(), 32.0);
        let mid = open.look(150.0).expect("running");
        let back = open.reversed(150.0, MS, false).expect("still flying");
        let start = back.look(150.0).expect("running");
        assert_eq!(start, mid);
        assert!(start.size < COVER.size);
        assert!(open.reversed(500.0, MS, false).is_none());
    }
}
