//! What the capture overlay shows for a frozen monitor and its mouse state. Everything is in physical
//! pixels of the monitor; the window converts to DIPs. No Slint or Win32 here.

use super::Purpose;
use crate::capture::bitmap::Bitmap;
use crate::capture::color;
use crate::capture::geometry::{Rect, scale};
use crate::capture::session::{
    MAGNIFIER_RADIUS, Session, magnifier_box, magnifier_cell, sample_origin, swatch_at, swatch_rect,
};
use crate::i18n::tr;

/// Device-independent gap between the size label and the selection it describes.
const LABEL_GAP_DIP: i32 = 8;
/// Device-independent padding of a text label; the window pads the text the same way.
pub(super) const LABEL_PAD_DIP: i32 = 6;
/// Device-independent height of the overlay's text.
pub(super) const TEXT_DIP: i32 = 14;
/// Device-independent distance of the hint from the top edge.
pub(super) const HINT_TOP_DIP: i32 = 28;
/// Logical size of the fixture's screen.
const FIXTURE_DIP: (i32, i32) = (1280, 720);

/// A frozen monitor and what the overlay needs to show and resolve it.
pub(super) struct Shot {
    /// What the result is for.
    pub purpose: Purpose,
    /// The monitor's rectangle on the virtual screen.
    pub monitor: Rect,
    /// Effective DPI of the monitor.
    pub dpi: u32,
    /// The screen as it was when the overlay opened.
    pub frozen: Bitmap,
    /// The recent colours of the colour pick, oldest first.
    pub swatches: Vec<[u8; 3]>,
    /// The pointer position at opening, in monitor pixels.
    pub pointer: (i32, i32),
}

impl Shot {
    /// The monitor's size in pixels.
    pub const fn surface(&self) -> (i32, i32) {
        (self.monitor.width, self.monitor.height)
    }

    /// The whole screen as a rectangle at the origin.
    pub const fn screen(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            width: self.monitor.width,
            height: self.monitor.height,
        }
    }

    /// Physical pixels per DIP on this monitor.
    pub fn factor(&self) -> f32 {
        dip_factor(self.dpi)
    }

    /// A fresh mouse state for this shot, with the pointer where it was at opening.
    pub const fn session(&self) -> Session {
        Session::new(self.purpose.pick(), self.dpi, self.pointer)
    }
}

/// The overlay's content for one mouse state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Scene {
    /// The instruction line at the top centre.
    pub hint: String,
    /// Whether the frozen screen is dimmed behind the selection.
    pub dim: bool,
    /// The dragged rectangle, if a drag is under way; it may reach past the screen while the pointer is held
    /// outside the window.
    pub selection: Option<Rect>,
    /// The part of the selection that lies on the screen, shown at full brightness.
    pub lit: Option<Rect>,
    /// The size of the selection, below it.
    pub size_label: Option<Label>,
    /// The magnifier of a colour pick.
    pub magnifier: Option<Magnifier>,
    /// The recent-colour strip of a colour pick.
    pub swatches: Vec<Swatch>,
}

/// A text box at a physical anchor. The window keeps it on screen, since only the window knows the text size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Label {
    /// The text.
    pub text: String,
    /// The desired top-left corner.
    pub at: (i32, i32),
}

/// The magnifier of a colour pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Magnifier {
    /// The square the sampled pixels are drawn in.
    pub bounds: Rect,
    /// Top-left source pixel of the sampled grid.
    pub sample: (i32, i32),
    /// Side of the sampled grid in pixels.
    pub side: i32,
    /// The grid cell under the cursor.
    pub cell: Rect,
    /// The hex colour under the cursor, when the cursor is on the screen.
    pub hex: Option<Label>,
}

/// One swatch of the recent-colour strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Swatch {
    /// Where the swatch is.
    pub bounds: Rect,
    /// Its colour.
    pub rgb: [u8; 3],
}

/// The overlay's content for `shot` in the state of `session`.
pub(super) fn scene(shot: &Shot, session: &Session) -> Scene {
    if shot.purpose == Purpose::Color {
        Scene {
            hint: tr("capture.overlay.colorHint"),
            dim: false,
            selection: None,
            lit: None,
            size_label: None,
            magnifier: Some(magnifier(shot, session.cursor())),
            swatches: swatches(shot),
        }
    } else {
        let selection = session.selection();
        Scene {
            hint: tr("capture.overlay.hint"),
            dim: true,
            selection,
            lit: selection.and_then(|sel| sel.clip(shot.screen())),
            size_label: selection.map(|sel| size_label(shot, sel)),
            magnifier: None,
            swatches: Vec::new(),
        }
    }
}

/// The size of `sel` as the label below it, anchored at the selection's bottom-left corner.
fn size_label(shot: &Shot, sel: Rect) -> Label {
    Label {
        text: format!("{} × {}", sel.width, sel.height),
        at: (sel.x, sel.y + sel.height + scale(LABEL_GAP_DIP, shot.dpi)),
    }
}

/// The magnifier for a cursor at `cursor`: the sampled grid, the cell under the cursor and the hex colour.
fn magnifier(shot: &Shot, cursor: (i32, i32)) -> Magnifier {
    let grid = magnifier_grid(shot.dpi);
    let cell = magnifier_cell(shot.dpi);
    let surface = shot.surface();
    let boxed = magnifier_box(cursor, shot.dpi, (grid, grid + grid / 4), surface);
    let bounds = Rect {
        x: boxed.x,
        y: boxed.y,
        width: grid,
        height: grid,
    };
    let sample = sample_origin(cursor, surface);
    let hex = shot.frozen.pixel(cursor.0, cursor.1).map(|rgb| Label {
        text: color::hex(rgb),
        at: (bounds.x, bounds.y + grid + scale(LABEL_PAD_DIP, shot.dpi)),
    });
    Magnifier {
        bounds,
        sample,
        side: 2 * MAGNIFIER_RADIUS + 1,
        cell: Rect {
            x: bounds.x + (cursor.0 - sample.0) * cell,
            y: bounds.y + (cursor.1 - sample.1) * cell,
            width: cell,
            height: cell,
        },
        hex,
    }
}

/// Side of the magnifier's grid in pixels.
fn magnifier_grid(dpi: u32) -> i32 {
    (2 * MAGNIFIER_RADIUS + 1) * magnifier_cell(dpi)
}

/// The recent colours laid out on the strip at the bottom of the screen.
fn swatches(shot: &Shot) -> Vec<Swatch> {
    let count = shot.swatches.len();
    shot.swatches
        .iter()
        .enumerate()
        .filter_map(|(index, rgb)| {
            swatch_rect(index, count, shot.dpi, shot.surface())
                .map(|bounds| Swatch { bounds, rgb: *rgb })
        })
        .collect()
}

/// Whether `point` lies on a swatch of `shot`'s strip, and which one.
pub(super) fn swatch_index(shot: &Shot, point: (i32, i32)) -> Option<usize> {
    swatch_at(point, shot.swatches.len(), shot.dpi, shot.surface())
}

/// The shot the fixture snapshot shows: a gradient screen at `factor` with an area drag under way.
pub(super) fn fixture(factor: f32) -> Option<(Shot, Session)> {
    let dpi = dpi_of_factor(factor);
    let (width, height) = (scale(FIXTURE_DIP.0, dpi), scale(FIXTURE_DIP.1, dpi));
    let shot = Shot {
        purpose: Purpose::Screenshot,
        monitor: Rect {
            x: 0,
            y: 0,
            width,
            height,
        },
        dpi,
        frozen: gradient(width, height)?,
        swatches: Vec::new(),
        pointer: (width / 2, height / 2),
    };
    let mut session = shot.session();
    let _ = session.press((width / 5, height / 4), None);
    session.move_to((width * 3 / 4, height * 2 / 3));
    Some((shot, session))
}

/// A BGRA screen of `width` x `height` pixels: a red ramp across, a green ramp down, a steady blue.
fn gradient(width: i32, height: i32) -> Option<Bitmap> {
    let (w, h) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    let mut bgra = Vec::with_capacity(usize::try_from(w * h * 4).ok()?);
    for y in 0..h {
        for x in 0..w {
            bgra.extend_from_slice(&[ramp(y, h), ramp(x, w), 96, u8::MAX]);
        }
    }
    Bitmap::from_bgra(w, h, bgra)
}

/// One channel of a ramp: `index` of `total` as a byte.
fn ramp(index: u32, total: u32) -> u8 {
    u8::try_from(u64::from(index) * 255 / u64::from(total.max(1))).unwrap_or(u8::MAX)
}

/// Physical pixels per DIP at `dpi`.
#[allow(
    clippy::cast_precision_loss,
    reason = "a DPI value is far below 2^24, so the conversion is exact"
)]
pub(super) fn dip_factor(dpi: u32) -> f32 {
    dpi as f32 / 96.0
}

/// The DPI of a window scale factor such as `1.25`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a scale factor times 96 is a small positive DPI"
)]
pub(super) fn dpi_of_factor(factor: f32) -> u32 {
    (factor * 96.0).round() as u32
}

/// A physical coordinate as DIPs at `factor` physical pixels per DIP.
#[allow(
    clippy::cast_precision_loss,
    reason = "screen coordinates are far below 2^24, so they are exact in f32"
)]
pub(super) fn dip(px: i32, factor: f32) -> f32 {
    px as f32 / factor
}

#[cfg(test)]
mod tests {
    use super::{Shot, dip, fixture, scene};
    use crate::capture::bitmap::Bitmap;
    use crate::capture::color;
    use crate::capture::geometry::Rect;
    use crate::capture::overlay::Purpose;
    use crate::capture::session::{Pick, Session};

    /// A 20 x 20 colour screen at (100, 50) whose pixel (x, y) is RGB [x * 10, y * 10, 7].
    fn colour_shot(cursor: (i32, i32)) -> Shot {
        let mut bgra = Vec::new();
        for y in 0..20_u8 {
            for x in 0..20_u8 {
                bgra.extend_from_slice(&[7, y * 10, x * 10, 255]);
            }
        }
        Shot {
            purpose: Purpose::Color,
            monitor: Rect {
                x: 100,
                y: 50,
                width: 20,
                height: 20,
            },
            dpi: 96,
            frozen: Bitmap::from_bgra(20, 20, bgra).expect("sized"),
            swatches: vec![[1, 2, 3], [4, 5, 6]],
            pointer: cursor,
        }
    }

    #[test]
    fn area_drag_is_a_physical_selection_with_its_size_below() {
        let (shot, session) = fixture(1.0).expect("fixture");
        let scene = scene(&shot, &session);
        let sel = scene.selection.expect("a drag is under way");
        assert_eq!(
            sel,
            Rect {
                x: 256,
                y: 180,
                width: 704,
                height: 300
            }
        );
        let label = scene.size_label.expect("label follows the selection");
        assert_eq!(label.text, "704 × 300");
        assert_eq!(label.at, (256, 180 + 300 + 8));
        assert!(scene.dim && scene.magnifier.is_none() && scene.swatches.is_empty());
    }

    #[test]
    fn no_drag_means_no_selection_and_no_label() {
        let (shot, _) = fixture(1.0).expect("fixture");
        let session = Session::new(Pick::Area, 96, (5, 5));
        let scene = scene(&shot, &session);
        assert_eq!(scene.selection, None);
        assert_eq!(scene.size_label, None);
    }

    #[test]
    fn fixture_follows_the_window_scale() {
        let (shot, _) = fixture(1.25).expect("fixture");
        assert_eq!(shot.dpi, 120);
        assert_eq!(shot.surface(), (1600, 900));
    }

    #[test]
    fn colour_pick_shows_the_hex_under_the_cursor() {
        let shot = colour_shot((4, 6));
        let session = shot.session();
        let scene = scene(&shot, &session);
        let hex = scene
            .magnifier
            .and_then(|m| m.hex)
            .expect("cursor is on the screen");
        assert_eq!(hex.text, color::hex([40, 60, 7]));
        assert!(!scene.dim && scene.selection.is_none());
    }

    #[test]
    fn magnifier_cell_lies_inside_the_magnifier() {
        let shot = colour_shot((0, 0));
        let session = shot.session();
        let magnifier = scene(&shot, &session).magnifier.expect("magnifier");
        assert_eq!(magnifier.sample, (0, 0));
        let b = magnifier.bounds;
        let c = magnifier.cell;
        assert!(c.x >= b.x && c.y >= b.y);
        assert!(c.x + c.width <= b.x + b.width && c.y + c.height <= b.y + b.height);
    }

    #[test]
    fn swatches_are_only_on_a_colour_pick() {
        let shot = colour_shot((4, 6));
        let session = shot.session();
        let swatches = scene(&shot, &session).swatches;
        assert_eq!(swatches.len(), 2);
        assert_eq!(swatches[1].rgb, [4, 5, 6]);
        let (mut area, session) = fixture(1.0).expect("fixture");
        area.swatches = vec![[1, 2, 3]];
        assert_eq!(scene(&area, &session).swatches, Vec::new());
    }

    #[test]
    fn dip_converts_physical_pixels_at_a_scale() {
        assert_eq!(dip(150, 1.25), 120.0);
    }

    #[test]
    fn a_drag_past_the_screen_lights_only_the_part_on_it() {
        let (shot, mut session) = fixture(1.0).expect("fixture");
        session.move_to((-40, 5000));
        let scene = scene(&shot, &session);
        let sel = scene.selection.expect("a drag is under way");
        assert_eq!((sel.x, sel.width), (-40, 256 + 40));
        assert_eq!(
            scene.lit,
            Some(Rect {
                x: 0,
                y: 180,
                width: 256,
                height: 720 - 180
            })
        );
    }

    #[test]
    fn a_drag_from_the_far_corner_is_normalised() {
        let (shot, mut session) = fixture(1.0).expect("fixture");
        session.move_to((10, 10));
        let sel = scene(&shot, &session)
            .selection
            .expect("a drag is under way");
        assert_eq!(
            sel,
            Rect {
                x: 10,
                y: 10,
                width: 246,
                height: 170
            }
        );
    }
}
