//! Window geometry in content DIPs: the page column, the footer, hit rectangles and the palette.

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::draw::Color;
use crate::theme;

/// Window width in DIPs.
pub const WIDTH: f32 = 560.0;
/// Window height in DIPs, title bar included.
pub const HEIGHT: f32 = 440.0;
/// Top of the footer strip in content DIPs.
pub const FOOTER_Y: f32 = 336.0;
/// Height of the footer strip.
pub const FOOTER_H: f32 = 64.0;
/// Left edge of the page column.
pub const COL_X: f32 = 170.0;
/// Top edge of the page column.
pub const COL_Y: f32 = 24.0;
/// Width of the page column.
pub const COL_W: f32 = 378.0;
/// Height of a footer button.
pub const BUTTON_H: f32 = 34.0;
/// Gap between footer buttons.
pub const BUTTON_GAP: f32 = 8.0;
/// Width of the primary footer button.
pub const PRIMARY_W: f32 = 132.0;
/// Width of a secondary footer button.
pub const SECONDARY_W: f32 = 116.0;

/// Headline ink.
pub const INK: Color = theme::INK;
/// Body text.
pub const TEXT: Color = Color(255, 255, 255, 204);
/// Secondary text.
pub const MUTED: Color = theme::INK_DIM;
/// Captions and inactive marks.
pub const DIM: Color = theme::INK_FAINT;
/// Success and progress fill.
pub const GREEN: Color = Color(48, 209, 88, 255);
/// Errors and failures.
pub const RED: Color = Color(255, 69, 58, 255);
/// Accent of the Browse button and checked boxes.
pub const ACCENT: Color = theme::ACCENT_DEFAULT;
/// Sidebar panel.
pub const PANEL: Color = Color(13, 13, 15, 255);
/// Hairlines and outlines.
pub const LINE: Color = Color(255, 255, 255, 36);
/// Raised surfaces and tracks.
pub const SURFACE: Color = Color(26, 26, 26, 255);

/// A rectangle in content DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// A rectangle from its origin and size.
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Right edge.
    #[must_use]
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    /// Bottom edge.
    #[must_use]
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    /// Whether the point `(x, y)` lies inside.
    #[must_use]
    pub fn contains(self, x: f32, y: f32) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }

    /// The rectangle moved in by `amount` on every side.
    #[must_use]
    pub fn inset(self, amount: f32) -> Self {
        Self::new(
            self.x + amount,
            self.y + amount,
            self.w - 2.0 * amount,
            self.h - 2.0 * amount,
        )
    }
}

/// Maps content DIPs to window pixels.
#[derive(Debug, Clone, Copy)]
pub struct View {
    /// Pixels per DIP.
    pub scale: f32,
    /// Pixel x of the content area's left edge.
    pub left: f32,
    /// Pixel y of the content area's top edge.
    pub top: f32,
}

impl View {
    /// The view of the content area `area` (pixels) at `scale` pixels per DIP.
    #[must_use]
    pub fn new(area: D2D_RECT_F, scale: f32) -> Self {
        Self {
            scale,
            left: area.left,
            top: area.top,
        }
    }

    /// `(left, top, width, height)` in pixels of `rect`.
    #[must_use]
    pub fn px_rect(self, rect: Rect) -> (f32, f32, f32, f32) {
        (
            self.left + rect.x * self.scale,
            self.top + rect.y * self.scale,
            rect.w * self.scale,
            rect.h * self.scale,
        )
    }

    /// `rect` as a Direct2D rectangle in pixels.
    #[must_use]
    pub fn d2d(self, rect: Rect) -> D2D_RECT_F {
        let (left, top, width, height) = self.px_rect(rect);
        D2D_RECT_F {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    /// Pixel point of the DIP point `(x, y)`.
    #[must_use]
    pub fn point(self, x: f32, y: f32) -> (f32, f32) {
        (self.left + x * self.scale, self.top + y * self.scale)
    }

    /// Pixels of a DIP length.
    #[must_use]
    pub fn px(self, dip: f32) -> f32 {
        dip * self.scale
    }
}

/// Footer rectangles for buttons of `widths` (DIPs), right-aligned, returned in the order given.
#[must_use]
pub fn footer_slots(widths: &[f32]) -> Vec<Rect> {
    let y = FOOTER_Y + (FOOTER_H - BUTTON_H) / 2.0;
    let mut right = COL_X + COL_W;
    let mut slots = Vec::with_capacity(widths.len());
    for &width in widths.iter().rev() {
        slots.push(Rect::new(right - width, y, width, BUTTON_H));
        right -= width + BUTTON_GAP;
    }
    slots.reverse();
    slots
}
