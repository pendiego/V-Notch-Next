//! The drawing surface of the folded pill's and the status row's painters.
//!
//! The painters (`pill_readout`, `idle_pill`, `privacy_dot`, ...) draw through [`Canvas`]; the Slint notch
//! (`notch_ui::pill_cx::PillCx`) collects the primitives and Slint draws them.

use self::shim::{Matrix3x2, RectF, Result};

use crate::draw::{Anchor, Color, FitText, Stroke, TextOptions, Weight};
use crate::icons::{PathPaint, PathStroke, Viewbox};

/// Geometry and result types of the painters. Windows re-exports the `windows` crate's error and the
/// `windows_numerics` transforms; Linux defines same-shaped stand-ins so the portable painters compile unchanged.
pub(crate) mod shim {
    #[cfg(windows)]
    pub(crate) use windows::core::Result;
    #[cfg(windows)]
    pub(crate) use windows_numerics::{Matrix3x2, Vector2};

    /// Linux `Result`: nothing on Linux draws through native, so no error value ever exists.
    #[cfg(not(windows))]
    pub(crate) type Result<T, E = core::convert::Infallible> = core::result::Result<T, E>;

    /// A rectangle by its four edges.
    #[derive(Debug, Clone, Copy, Default, PartialEq)]
    pub(crate) struct RectF {
        pub left: f32,
        pub top: f32,
        pub right: f32,
        pub bottom: f32,
    }

    /// Linux stand-in for `windows_numerics::Vector2`.
    #[cfg(not(windows))]
    #[allow(non_snake_case)]
    #[derive(Debug, Clone, Copy, Default, PartialEq)]
    pub(crate) struct Vector2 {
        pub X: f32,
        pub Y: f32,
    }

    /// Linux stand-in for `windows_numerics::Matrix3x2`, with the same row-vector layout and rotation in degrees.
    #[cfg(not(windows))]
    #[allow(non_snake_case)]
    #[derive(Debug, Clone, Copy, Default, PartialEq)]
    pub(crate) struct Matrix3x2 {
        pub M11: f32,
        pub M12: f32,
        pub M21: f32,
        pub M22: f32,
        pub M31: f32,
        pub M32: f32,
    }

    #[cfg(not(windows))]
    impl Matrix3x2 {
        /// The identity transform.
        pub(crate) const fn identity() -> Self {
            Self {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: 0.0,
                M32: 0.0,
            }
        }

        /// Translation by `(x, y)`.
        pub(crate) const fn translation(x: f32, y: f32) -> Self {
            Self {
                M31: x,
                M32: y,
                ..Self::identity()
            }
        }

        /// Scale by `(x, y)` about the origin.
        pub(crate) const fn scale(x: f32, y: f32) -> Self {
            Self {
                M11: x,
                M22: y,
                ..Self::identity()
            }
        }

        /// Scale by `(x, y)` about `center`.
        pub(crate) fn scale_around(x: f32, y: f32, center: Vector2) -> Self {
            Self {
                M11: x,
                M22: y,
                M31: center.X - x * center.X,
                M32: center.Y - y * center.Y,
                ..Self::identity()
            }
        }

        /// Rotation by `degrees` about the origin.
        pub(crate) fn rotation(degrees: f32) -> Self {
            let (sin, cos) = degrees.to_radians().sin_cos();
            Self {
                M11: cos,
                M12: sin,
                M21: -sin,
                M22: cos,
                ..Self::identity()
            }
        }

        /// Rotation by `degrees` about `center`.
        pub(crate) fn rotation_around(degrees: f32, center: Vector2) -> Self {
            let (sin, cos) = degrees.to_radians().sin_cos();
            Self {
                M11: cos,
                M12: sin,
                M21: -sin,
                M22: cos,
                M31: center.X - cos * center.X + sin * center.Y,
                M32: center.Y - sin * center.X - cos * center.Y,
            }
        }
    }

    /// Composes two transforms as `windows_numerics::Matrix3x2` does: `self` applies first, then `rhs`.
    #[cfg(not(windows))]
    impl core::ops::Mul for Matrix3x2 {
        type Output = Self;
        fn mul(self, rhs: Self) -> Self {
            Self {
                M11: self.M11 * rhs.M11 + self.M12 * rhs.M21,
                M12: self.M11 * rhs.M12 + self.M12 * rhs.M22,
                M21: self.M21 * rhs.M11 + self.M22 * rhs.M21,
                M22: self.M21 * rhs.M12 + self.M22 * rhs.M22,
                M31: self.M31 * rhs.M11 + self.M32 * rhs.M21 + rhs.M31,
                M32: self.M31 * rhs.M12 + self.M32 * rhs.M22 + rhs.M32,
            }
        }
    }
}

/// A soft halo: `rgb` at `alpha` in the middle, 70% of it at 40% of `radius`, clear at `radius`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Glow {
    /// Centre in pixels.
    pub center: (f32, f32),
    /// Radius in pixels.
    pub radius: f32,
    /// Colour.
    pub rgb: [u8; 3],
    /// Opacity in the middle.
    pub alpha: f32,
}

/// Everything a pill painter draws with. Lengths are in the surface's pixels (`scale` per DIP).
pub(crate) trait Canvas {
    /// Pixels per DIP.
    fn scale(&self) -> f32;
    /// Strokes a line with round caps.
    fn line(&self, from: (f32, f32), to: (f32, f32), stroke: Stroke) -> Result<()>;
    /// Fills a rounded rectangle `(left, top, width, height)`.
    fn rounded_rect(&self, rect: (f32, f32, f32, f32), radius: f32, color: Color) -> Result<()>;
    /// Fills a circle.
    fn circle(&self, center: (f32, f32), radius: f32, color: Color) -> Result<()>;
    /// Fills an ellipse.
    fn ellipse(&self, center: (f32, f32), radii: (f32, f32), color: Color) -> Result<()>;
    /// Draws `block` with its vertical centre on `at.1`, placed horizontally by `anchor`.
    fn text_anchored(&self, block: &FitText<'_>, at: (f32, f32), anchor: Anchor) -> Result<()>;
    /// Draws `block` like [`Self::text_anchored`], placed and trimmed by `options`; returns the drawn width.
    fn text_with(&self, block: &FitText<'_>, at: (f32, f32), options: TextOptions) -> Result<f32>;
    /// Advance width of `block` in pixels.
    fn text_width(&self, block: &FitText<'_>) -> Result<f32>;
    /// Runs `f` with drawing clipped to `rect`.
    fn clipped(&self, rect: RectF, f: &mut dyn FnMut() -> Result<()>) -> Result<()>;
    /// Paints the path `data` mapped by `transform`.
    fn path(&self, data: &str, transform: Matrix3x2, paint: &PathPaint) -> Result<()>;
    /// Bounds `(min_x, min_y, max_x, max_y)` of the path `data` in its own units.
    fn path_bounds(&self, data: &str) -> Option<(f32, f32, f32, f32)>;
    /// Strokes a rounded rectangle `(left, top, width, height)` centred on its edge with `width` pixels.
    fn stroke_rounded_rect(
        &self,
        rect: (f32, f32, f32, f32),
        radius: f32,
        stroke: (f32, Color),
    ) -> Result<()>;
    /// Fills `data` (absolute pixels, non-zero) with a vertical gradient over its bounds, from the `top` to the
    /// `bottom` colour (`r, g, b, a` in `0..=1`), at `alpha` opacity.
    fn gradient_path(&self, data: &str, stops: ([f32; 4], [f32; 4]), alpha: f32) -> Result<()>;
    /// A soft halo: `rgb` at `alpha` in the middle, 70% of it at 40% of `radius`, clear at `radius`.
    fn glow(&self, glow: Glow) -> Result<()>;

    /// Fills `data` scaled uniformly to fit `dest` and centred in it.
    fn icon(&self, data: &str, dest: (f32, f32, f32, f32), color: Color) -> Result<()> {
        let Some(matrix) = self.path_bounds(data).and_then(|b| fit_matrix(b, dest)) else {
            return Ok(());
        };
        self.path(data, matrix, &fill_only(color))
    }

    /// Fills `data` drawn on a `canvas`-sized canvas inside a viewbox filling `dest`.
    fn icon_canvas(&self, data: &str, view: &Viewbox, color: Color) -> Result<()> {
        let Some(matrix) = fit_matrix((0.0, 0.0, view.canvas.0, view.canvas.1), view.dest) else {
            return Ok(());
        };
        self.path(data, matrix, &fill_only(color))
    }

    /// Strokes `data` fitted to `dest` inset by half the stroke; the stroke itself is not scaled.
    fn icon_stroke(
        &self,
        data: &str,
        dest: (f32, f32, f32, f32),
        (width, color): (f32, Color),
    ) -> Result<()> {
        let inset = (
            dest.0 + width / 2.0,
            dest.1 + width / 2.0,
            (dest.2 - width).max(0.0),
            (dest.3 - width).max(0.0),
        );
        let Some(matrix) = self.path_bounds(data).and_then(|b| fit_matrix(b, inset)) else {
            return Ok(());
        };
        let paint = PathPaint {
            fill: None,
            stroke: Some(PathStroke {
                width: width / matrix.M11,
                color,
                round_join: false,
            }),
        };
        self.path(data, matrix, &paint)
    }

    /// Strokes the arc of a ring `(center, radius, width)`, `fraction` (0 to 1) of the circle from the top, clockwise.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the step count is clamped to 0..=200"
    )]
    fn ring_arc(
        &self,
        (center, radius, width): ((f32, f32), f32, f32),
        fraction: f32,
        color: Color,
    ) -> Result<()> {
        let steps = (fraction.clamp(0.0, 1.0) * 200.0).round() as u32;
        if steps == 0 {
            return Ok(());
        }
        let data = if steps >= 200 {
            "M0,-100 A100,100 0 1 1 0,100 A100,100 0 1 1 0,-100 Z".to_owned()
        } else {
            let angle = f64::from(steps) / 200.0 * std::f64::consts::TAU;
            format!(
                "M0,-100 A100,100 0 {} 1 {:.3},{:.3}",
                u8::from(steps > 100),
                100.0 * angle.sin(),
                -100.0 * angle.cos()
            )
        };
        let scale = radius / 100.0;
        let matrix = Matrix3x2 {
            M11: scale,
            M22: scale,
            M31: center.0,
            M32: center.1,
            ..Matrix3x2::identity()
        };
        let paint = PathPaint {
            fill: None,
            stroke: Some(PathStroke {
                width: width / scale,
                color,
                round_join: false,
            }),
        };
        self.path(&data, matrix, &paint)
    }
}

const fn fill_only(color: Color) -> PathPaint {
    PathPaint {
        fill: Some(color),
        stroke: None,
    }
}

/// The uniform scale-and-centre transform of `bounds` into `dest`.
fn fit_matrix(bounds: (f32, f32, f32, f32), dest: (f32, f32, f32, f32)) -> Option<Matrix3x2> {
    let (min_x, min_y, max_x, max_y) = bounds;
    let (width, height) = (max_x - min_x, max_y - min_y);
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let scale = (dest.2 / width).min(dest.3 / height);
    Some(Matrix3x2 {
        M11: scale,
        M12: 0.0,
        M21: 0.0,
        M22: scale,
        M31: dest.0 + (dest.2 - width * scale) / 2.0 - min_x * scale,
        M32: dest.1 + (dest.3 - height * scale) / 2.0 - min_y * scale,
    })
}

/// The pill's bold figure: `size_dip` DIPs of Bold, 1.3 line height (the status row's text).
pub(crate) fn text<'a>(
    value: &'a str,
    size_dip: f32,
    color: Color,
    cx: &dyn Canvas,
) -> FitText<'a> {
    FitText {
        text: value,
        size: size_dip * cx.scale(),
        line_height: size_dip * 1.3 * cx.scale(),
        weight: Weight::Bold,
        color,
        centered: false,
    }
}

/// `color` with its alpha multiplied by `factor`.
fn fade(color: Color, factor: f32) -> Color {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the product is clamped to 0..=255"
    )]
    let alpha = (f32::from(color.3) * factor).round().clamp(0.0, 255.0) as u8;
    Color(color.0, color.1, color.2, alpha)
}

/// A canvas whose ink is scaled by `factor` on top of the one it wraps.
pub(crate) struct Faded<'a> {
    inner: &'a dyn Canvas,
    factor: f32,
}

impl<'a> Faded<'a> {
    /// Wraps `inner` so everything drawn is `factor` as opaque.
    pub(crate) fn new(inner: &'a dyn Canvas, factor: f32) -> Self {
        Self { inner, factor }
    }
}

impl Canvas for Faded<'_> {
    fn scale(&self) -> f32 {
        self.inner.scale()
    }
    fn line(&self, from: (f32, f32), to: (f32, f32), stroke: Stroke) -> Result<()> {
        let color = fade(stroke.color, self.factor);
        self.inner.line(from, to, Stroke { color, ..stroke })
    }
    fn rounded_rect(&self, rect: (f32, f32, f32, f32), radius: f32, color: Color) -> Result<()> {
        self.inner
            .rounded_rect(rect, radius, fade(color, self.factor))
    }
    fn circle(&self, center: (f32, f32), radius: f32, color: Color) -> Result<()> {
        self.inner.circle(center, radius, fade(color, self.factor))
    }
    fn ellipse(&self, center: (f32, f32), radii: (f32, f32), color: Color) -> Result<()> {
        self.inner.ellipse(center, radii, fade(color, self.factor))
    }
    fn text_anchored(&self, block: &FitText<'_>, at: (f32, f32), anchor: Anchor) -> Result<()> {
        let block = FitText {
            color: fade(block.color, self.factor),
            ..*block
        };
        self.inner.text_anchored(&block, at, anchor)
    }
    fn text_with(&self, block: &FitText<'_>, at: (f32, f32), options: TextOptions) -> Result<f32> {
        let block = FitText {
            color: fade(block.color, self.factor),
            ..*block
        };
        self.inner.text_with(&block, at, options)
    }
    fn text_width(&self, block: &FitText<'_>) -> Result<f32> {
        self.inner.text_width(block)
    }
    fn clipped(&self, rect: RectF, f: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        self.inner.clipped(rect, f)
    }
    fn path(&self, data: &str, transform: Matrix3x2, paint: &PathPaint) -> Result<()> {
        let paint = PathPaint {
            fill: paint.fill.map(|c| fade(c, self.factor)),
            stroke: paint.stroke.map(|s| PathStroke {
                color: fade(s.color, self.factor),
                ..s
            }),
        };
        self.inner.path(data, transform, &paint)
    }
    fn path_bounds(&self, data: &str) -> Option<(f32, f32, f32, f32)> {
        self.inner.path_bounds(data)
    }
    fn stroke_rounded_rect(
        &self,
        rect: (f32, f32, f32, f32),
        radius: f32,
        (width, color): (f32, Color),
    ) -> Result<()> {
        self.inner
            .stroke_rounded_rect(rect, radius, (width, fade(color, self.factor)))
    }
    fn glow(&self, glow: Glow) -> Result<()> {
        self.inner.glow(Glow {
            alpha: glow.alpha * self.factor,
            ..glow
        })
    }
    fn gradient_path(&self, data: &str, stops: ([f32; 4], [f32; 4]), alpha: f32) -> Result<()> {
        self.inner.gradient_path(data, stops, alpha * self.factor)
    }
}
