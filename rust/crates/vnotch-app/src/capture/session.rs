//! The mouse model of a capture overlay: drag an area or pick a colour, plus the layout of the magnifier and of
//! the swatch strip. Coordinates are client pixels of the overlay, which covers one monitor.

use super::geometry::{Rect, scale};

/// Device-independent size of one magnified pixel.
const CELL_DIP: i32 = 12;
/// Pixels sampled on each side of the cursor for the magnifier; the grid is `2 * RADIUS + 1` wide.
pub const MAGNIFIER_RADIUS: i32 = 5;
/// Device-independent offset of the magnifier from the cursor.
const MAGNIFIER_GAP_DIP: i32 = 20;
/// Device-independent size of one swatch of the history strip.
const SWATCH_DIP: i32 = 22;
/// Device-independent gap between swatches.
const SWATCH_GAP_DIP: i32 = 6;
/// Device-independent distance of the swatch strip from the bottom edge.
const SWATCH_MARGIN_DIP: i32 = 36;

/// What the overlay picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// A rectangle dragged out with the mouse.
    Area,
    /// The colour under the cursor.
    Color,
}

/// What a finished overlay gesture asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// A selection rectangle, in overlay pixels.
    Area(Rect),
    /// The colour of the pixel at this overlay position.
    Color((i32, i32)),
    /// Index into the colour history the user clicked.
    Swatch(usize),
}

/// The mouse state of one overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pick: Pick,
    dpi: u32,
    anchor: Option<(i32, i32)>,
    cursor: (i32, i32),
}

impl Session {
    /// A fresh session with the cursor at `cursor` and nothing dragged yet.
    #[must_use]
    pub const fn new(pick: Pick, dpi: u32, cursor: (i32, i32)) -> Self {
        Self {
            pick,
            dpi,
            anchor: None,
            cursor,
        }
    }

    /// The last known cursor position.
    #[must_use]
    pub const fn cursor(&self) -> (i32, i32) {
        self.cursor
    }

    /// The rectangle being dragged, or `None` when no drag is under way.
    #[must_use]
    pub fn selection(&self) -> Option<Rect> {
        self.anchor
            .map(|anchor| Rect::from_corners(anchor, self.cursor))
    }

    /// Records a cursor move; while dragging, the selection follows.
    pub fn move_to(&mut self, point: (i32, i32)) {
        self.cursor = point;
    }

    /// A button press at `point`. A colour pick finishes at once; an area drag starts here.
    pub fn press(&mut self, point: (i32, i32), swatch: Option<usize>) -> Option<Outcome> {
        self.cursor = point;
        if let Some(index) = swatch {
            return Some(Outcome::Swatch(index));
        }
        match self.pick {
            Pick::Color => Some(Outcome::Color(point)),
            Pick::Area => {
                self.anchor = Some(point);
                None
            }
        }
    }

    /// A button release at `point`. Ends the drag; a rectangle large enough for `dpi` finishes the session,
    /// a smaller one is dropped and the overlay waits for another drag.
    pub fn release(&mut self, point: (i32, i32)) -> Option<Outcome> {
        self.cursor = point;
        let rect = self.selection()?;
        self.anchor = None;
        rect.is_selectable(self.dpi).then_some(Outcome::Area(rect))
    }
}

/// Where the magnifier box goes for a cursor at `cursor` on a surface of `width` x `height` pixels: right and
/// below the cursor, flipped to the other side where it would leave the surface.
#[must_use]
pub fn magnifier_box(cursor: (i32, i32), dpi: u32, size: (i32, i32), surface: (i32, i32)) -> Rect {
    let gap = scale(MAGNIFIER_GAP_DIP, dpi);
    let x = if cursor.0 + gap + size.0 <= surface.0 {
        cursor.0 + gap
    } else {
        cursor.0 - gap - size.0
    };
    let y = if cursor.1 + gap + size.1 <= surface.1 {
        cursor.1 + gap
    } else {
        cursor.1 - gap - size.1
    };
    Rect {
        x,
        y,
        width: size.0,
        height: size.1,
    }
}

/// Device-independent size of a magnified pixel on a monitor of `dpi`.
#[must_use]
pub fn magnifier_cell(dpi: u32) -> i32 {
    scale(CELL_DIP, dpi)
}

/// Top-left source pixel of the magnifier's sample grid around `cursor`, kept inside a surface of `width` x
/// `height` pixels.
#[must_use]
pub fn sample_origin(cursor: (i32, i32), surface: (i32, i32)) -> (i32, i32) {
    let side = 2 * MAGNIFIER_RADIUS + 1;
    (
        (cursor.0 - MAGNIFIER_RADIUS).clamp(0, (surface.0 - side).max(0)),
        (cursor.1 - MAGNIFIER_RADIUS).clamp(0, (surface.1 - side).max(0)),
    )
}

/// The rectangle of swatch `index` out of `count` in the strip at the bottom centre of a surface of `width` x
/// `height` pixels. `None` when `index` is past the strip.
#[must_use]
pub fn swatch_rect(index: usize, count: usize, dpi: u32, surface: (i32, i32)) -> Option<Rect> {
    if index >= count {
        return None;
    }
    let size = scale(SWATCH_DIP, dpi);
    let gap = scale(SWATCH_GAP_DIP, dpi);
    let margin = scale(SWATCH_MARGIN_DIP, dpi);
    let count_px = i32::try_from(count).ok()?;
    let index_px = i32::try_from(index).ok()?;
    let strip = count_px * size + (count_px - 1) * gap;
    let left = (surface.0 - strip) / 2;
    Some(Rect {
        x: left + index_px * (size + gap),
        y: surface.1 - margin - size,
        width: size,
        height: size,
    })
}

/// The index of the swatch under `point`, if any.
#[must_use]
pub fn swatch_at(point: (i32, i32), count: usize, dpi: u32, surface: (i32, i32)) -> Option<usize> {
    (0..count).find(|&i| {
        swatch_rect(i, count, dpi, surface).is_some_and(|r| {
            point.0 >= r.x && point.0 < r.x + r.width && point.1 >= r.y && point.1 < r.y + r.height
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{
        Outcome, Pick, Rect, Session, magnifier_box, sample_origin, swatch_at, swatch_rect,
    };

    #[test]
    fn drag_produces_the_normalised_rectangle() {
        let mut s = Session::new(Pick::Area, 96, (0, 0));
        assert_eq!(s.press((50, 60), None), None);
        s.move_to((10, 20));
        assert_eq!(
            s.selection(),
            Some(Rect {
                x: 10,
                y: 20,
                width: 40,
                height: 40
            })
        );
        assert!(matches!(s.release((10, 20)), Some(Outcome::Area(_))));
        assert_eq!(s.selection(), None);
    }

    #[test]
    fn a_click_without_drag_selects_nothing() {
        let mut s = Session::new(Pick::Area, 96, (0, 0));
        s.press((5, 5), None);
        assert_eq!(s.release((5, 5)), None);
        s.press((5, 5), None);
        assert_eq!(s.release((7, 7)), None, "below the minimum at 96 dpi");
    }

    #[test]
    fn colour_pick_finishes_on_press() {
        let mut s = Session::new(Pick::Color, 96, (0, 0));
        assert_eq!(s.press((3, 4), None), Some(Outcome::Color((3, 4))));
        assert_eq!(s.press((3, 4), Some(2)), Some(Outcome::Swatch(2)));
    }

    #[test]
    fn magnifier_stays_on_the_surface() {
        let surface = (1000, 800);
        let b = magnifier_box((100, 100), 96, (120, 120), surface);
        assert_eq!((b.x, b.y), (120, 120));
        let edge = magnifier_box((990, 790), 96, (120, 120), surface);
        assert_eq!((edge.x, edge.y), (850, 650));
    }

    #[test]
    fn magnifier_samples_are_clamped_to_the_surface() {
        assert_eq!(sample_origin((0, 0), (100, 100)), (0, 0));
        assert_eq!(sample_origin((50, 50), (100, 100)), (45, 45));
        assert_eq!(sample_origin((99, 99), (100, 100)), (89, 89));
    }

    #[test]
    fn swatches_are_centred_and_hit_tested() {
        let surface = (1000, 800);
        let first = swatch_rect(0, 3, 96, surface).expect("in strip");
        let last = swatch_rect(2, 3, 96, surface).expect("in strip");
        assert_eq!(last.x + last.width, 1000 - first.x);
        assert_eq!(swatch_rect(3, 3, 96, surface), None);
        let centre = (first.x + 1, first.y + 1);
        assert_eq!(swatch_at(centre, 3, 96, surface), Some(0));
        assert_eq!(swatch_at((0, 0), 3, 96, surface), None);
        assert_eq!(swatch_at(centre, 0, 96, surface), None);
    }
}
