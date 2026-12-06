//! Pixel geometry of the capture overlays: rectangles from two corners, DPI scaling and the smallest selection.

/// Dots per inch that one device-independent pixel stands for.
const BASE_DPI: i64 = 96;

/// The smallest selection, in device-independent pixels, that counts as an area; smaller drags are ignored.
const MIN_SELECTION_DIP: i32 = 4;

/// An integer rectangle in physical pixels: `x`, `y` is the top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
}

impl Rect {
    /// The normalised rectangle spanned by two corners, whichever order they come in.
    #[must_use]
    pub fn from_corners(a: (i32, i32), b: (i32, i32)) -> Self {
        Self {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            width: (a.0 - b.0).abs(),
            height: (a.1 - b.1).abs(),
        }
    }

    /// The part of the rectangle inside `bounds`, or `None` when the two do not overlap.
    #[must_use]
    pub fn clip(self, bounds: Self) -> Option<Self> {
        let left = self.x.max(bounds.x);
        let top = self.y.max(bounds.y);
        let right = (self.x + self.width).min(bounds.x + bounds.width);
        let bottom = (self.y + self.height).min(bounds.y + bounds.height);
        (right > left && bottom > top).then_some(Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }

    /// Whether the rectangle is large enough to be a selection on a monitor of `dpi`.
    #[must_use]
    pub fn is_selectable(self, dpi: u32) -> bool {
        let min = scale(MIN_SELECTION_DIP, dpi);
        self.width >= min && self.height >= min
    }
}

/// `dip` device-independent pixels in physical pixels at `dpi`, rounded half up.
#[must_use]
pub fn scale(dip: i32, dpi: u32) -> i32 {
    let px = (i64::from(dip) * i64::from(dpi) + BASE_DPI / 2).div_euclid(BASE_DPI);
    i32::try_from(px).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::{Rect, scale};

    #[test]
    fn corners_normalise_in_any_order() {
        let r = Rect::from_corners((30, 40), (10, 5));
        assert_eq!(
            r,
            Rect {
                x: 10,
                y: 5,
                width: 20,
                height: 35
            }
        );
        assert_eq!(r, Rect::from_corners((10, 5), (30, 40)));
    }

    #[test]
    fn clip_keeps_only_the_overlap() {
        let screen = Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 50,
        };
        let r = Rect {
            x: -20,
            y: 10,
            width: 60,
            height: 100,
        };
        assert_eq!(
            r.clip(screen),
            Some(Rect {
                x: 0,
                y: 10,
                width: 40,
                height: 40
            })
        );
        let outside = Rect {
            x: 200,
            y: 0,
            width: 10,
            height: 10,
        };
        assert_eq!(outside.clip(screen), None);
    }

    #[test]
    fn dpi_scaling_rounds_half_up() {
        assert_eq!(scale(96, 96), 96);
        assert_eq!(scale(13, 144), 20);
        assert_eq!(scale(10, 120), 13);
        assert_eq!(scale(4, 192), 8);
    }

    #[test]
    fn selection_threshold_follows_dpi() {
        let tiny = Rect::from_corners((0, 0), (5, 5));
        assert!(tiny.is_selectable(96));
        let two = Rect::from_corners((0, 0), (3, 3));
        assert!(!two.is_selectable(96));
        assert!(!Rect::from_corners((0, 0), (5, 5)).is_selectable(192));
        assert!(Rect::from_corners((0, 0), (8, 8)).is_selectable(192));
    }
}
