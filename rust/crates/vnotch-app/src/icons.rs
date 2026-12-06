//! Vector icons from XAML path data, cached as Direct2D geometries.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_FILL_MODE_ALTERNATE, D2D1_FILL_MODE_WINDING,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_FLAT,
    D2D1_DASH_STYLE_SOLID, D2D1_LINE_JOIN_MITER, D2D1_LINE_JOIN_ROUND,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, ID2D1Factory, ID2D1GeometrySink, ID2D1PathGeometry,
    ID2D1StrokeStyle,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use crate::draw::{Color, DrawCx};
use crate::pathdata::{self, Path, Seg};

struct Icon {
    geometry: ID2D1PathGeometry,
    bounds: (f32, f32, f32, f32),
}

/// Geometries by path-data string, created on first use.
pub struct PathCache {
    factory: ID2D1Factory,
    icons: RefCell<HashMap<String, Option<Icon>>>,
}

impl PathCache {
    /// Creates an empty cache building geometries with `factory`.
    #[must_use]
    pub fn new(factory: ID2D1Factory) -> Self {
        Self {
            factory,
            icons: RefCell::new(HashMap::new()),
        }
    }

    /// The Direct2D factory the geometries were built with; widgets create stroke styles from it.
    #[must_use]
    pub const fn factory(&self) -> &ID2D1Factory {
        &self.factory
    }
}

fn point(p: [f32; 2]) -> Vector2 {
    Vector2 { X: p[0], Y: p[1] }
}

fn arc_segment(arc: pathdata::Arc) -> D2D1_ARC_SEGMENT {
    D2D1_ARC_SEGMENT {
        point: point(arc.to),
        size: D2D_SIZE_F {
            width: arc.rx,
            height: arc.ry,
        },
        rotationAngle: arc.rotation,
        sweepDirection: if arc.sweep {
            D2D1_SWEEP_DIRECTION_CLOCKWISE
        } else {
            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
        },
        arcSize: if arc.large {
            D2D1_ARC_SIZE_LARGE
        } else {
            D2D1_ARC_SIZE_SMALL
        },
    }
}

/// Adds `seg` to `sink`; returns whether a figure is open afterwards.
///
/// # Safety
/// `sink` must be a live geometry sink between `Open` and `Close`.
unsafe fn add_segment(sink: &ID2D1GeometrySink, seg: Seg, open: bool) -> bool {
    // SAFETY: forwarded caller contract; every struct passed by pointer outlives its call.
    unsafe {
        match seg {
            Seg::Move(x, y) => {
                if open {
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                }
                sink.BeginFigure(point([x, y]), D2D1_FIGURE_BEGIN_FILLED);
                true
            }
            Seg::Line(x, y) if open => {
                sink.AddLine(point([x, y]));
                true
            }
            Seg::Cubic(ctrl1, ctrl2, end) if open => {
                let bezier = D2D1_BEZIER_SEGMENT {
                    point1: point(ctrl1),
                    point2: point(ctrl2),
                    point3: point(end),
                };
                sink.AddBezier(&raw const bezier);
                true
            }
            Seg::Arc(arc) if open => {
                let segment = arc_segment(arc);
                sink.AddArc(&raw const segment);
                true
            }
            Seg::Close if open => {
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                false
            }
            _ => open,
        }
    }
}

fn build_geometry(factory: &ID2D1Factory, path: &Path) -> Result<ID2D1PathGeometry> {
    // SAFETY: plain COM calls on live objects; the sink is closed before the geometry is used.
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.SetFillMode(if path.non_zero {
            D2D1_FILL_MODE_WINDING
        } else {
            D2D1_FILL_MODE_ALTERNATE
        });
        let mut open = false;
        for seg in &path.segs {
            open = add_segment(&sink, *seg, open);
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(geometry)
    }
}

fn build_icon(factory: &ID2D1Factory, data: &str) -> Option<Icon> {
    let path = pathdata::parse(data)?;
    let geometry = build_geometry(factory, &path).ok()?;
    // SAFETY: `geometry` is a live Direct2D geometry; a null transform means identity.
    let rect = unsafe { geometry.GetBounds(None) }.ok()?;
    Some(Icon {
        geometry,
        bounds: (rect.left, rect.top, rect.right, rect.bottom),
    })
}

/// How [`DrawCx::path`] paints a path.
#[derive(Debug, Clone, Copy)]
pub struct PathPaint {
    /// Fill ink, if filled.
    pub fill: Option<Color>,
    /// Outline, if stroked.
    pub stroke: Option<PathStroke>,
}

/// A path outline with flat caps (the XAML `Path` default).
#[derive(Debug, Clone, Copy)]
pub struct PathStroke {
    /// Width in path units; the transform scales it like the geometry.
    pub width: f32,
    /// Ink.
    pub color: Color,
    /// `StrokeLineJoin="Round"`; otherwise mitred.
    pub round_join: bool,
}

/// A XAML `Canvas` of `canvas` size inside a `Viewbox` filling `dest`.
#[derive(Debug, Clone, Copy)]
pub struct Viewbox {
    /// The canvas size in path units.
    pub canvas: (f32, f32),
    /// Where the canvas lands, `(left, top, width, height)` in pixels.
    pub dest: (f32, f32, f32, f32),
}

/// The uniform scale-and-centre transform of `bounds` into `dest` (a `Viewbox` with `Stretch="Uniform"`).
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

impl DrawCx<'_> {
    /// The cached geometry and bounds of `data`, built on first use; `None` for malformed data.
    fn cached_path(&self, data: &str) -> Option<(ID2D1PathGeometry, (f32, f32, f32, f32))> {
        let mut icons = self.paths.icons.borrow_mut();
        if !icons.contains_key(data) {
            icons.insert(data.to_owned(), build_icon(&self.paths.factory, data));
        }
        icons
            .get(data)?
            .as_ref()
            .map(|icon| (icon.geometry.clone(), icon.bounds))
    }

    /// Bounds `(min_x, min_y, max_x, max_y)` of the path `data` in its own units.
    #[must_use]
    pub fn path_bounds(&self, data: &str) -> Option<(f32, f32, f32, f32)> {
        self.cached_path(data).map(|(_, bounds)| bounds)
    }

    /// Fills the path `data` scaled uniformly to fit `dest` `(left, top, width, height)` and centered
    /// in it, like a XAML `Viewbox` with `Stretch="Uniform"`.
    ///
    /// Malformed path data draws nothing.
    ///
    /// # Errors
    /// Returns the failing brush creation.
    pub fn icon(&self, data: &str, dest: (f32, f32, f32, f32), color: Color) -> Result<()> {
        let Some(matrix) = self.path_bounds(data).and_then(|b| fit_matrix(b, dest)) else {
            return Ok(());
        };
        let paint = PathPaint {
            fill: Some(color),
            stroke: None,
        };
        self.path(data, matrix, &paint)
    }

    /// Like [`Self::icon`], then moved by `post` (window pixels), e.g. a rotation or scale around the
    /// center of `dest`.
    ///
    /// # Errors
    /// Returns the failing brush creation.
    pub fn icon_with(
        &self,
        (data, color): (&str, Color),
        dest: (f32, f32, f32, f32),
        post: &Matrix3x2,
    ) -> Result<()> {
        let Some(matrix) = self.path_bounds(data).and_then(|b| fit_matrix(b, dest)) else {
            return Ok(());
        };
        let paint = PathPaint {
            fill: Some(color),
            stroke: None,
        };
        self.path(data, matrix * post, &paint)
    }

    /// Fills `data` drawn on a `canvas`-sized XAML `Canvas` inside a `Viewbox` filling `dest`: the canvas,
    /// not the path's bounds, is what scales and centres.
    ///
    /// # Errors
    /// Returns the failing brush creation.
    pub fn icon_canvas(&self, data: &str, view: &Viewbox, color: Color) -> Result<()> {
        let Some(matrix) = fit_matrix((0.0, 0.0, view.canvas.0, view.canvas.1), view.dest) else {
            return Ok(());
        };
        let paint = PathPaint {
            fill: Some(color),
            stroke: None,
        };
        self.path(data, matrix, &paint)
    }

    /// Strokes `data` like a XAML `Path` with `Stretch="Uniform"` and `StrokeThickness` = `stroke.0`
    /// pixels (`stroke.1` is the ink): the geometry fits `dest` inset by half the stroke, and the stroke
    /// itself is not scaled.
    ///
    /// # Errors
    /// Returns the failing brush or stroke-style creation.
    pub fn icon_stroke(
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

    /// Paints `data` mapped to window pixels by `transform`. Malformed path data draws nothing.
    ///
    /// # Errors
    /// Returns the failing brush or stroke-style creation.
    pub fn path(&self, data: &str, transform: Matrix3x2, paint: &PathPaint) -> Result<()> {
        let Some((geometry, _)) = self.cached_path(data) else {
            return Ok(());
        };
        let fill = paint.fill.map(|c| self.brush(c)).transpose()?;
        let stroke = match paint.stroke {
            Some(s) => Some((
                s,
                self.brush(s.color)?,
                self.flat_stroke_style(s.round_join)?,
            )),
            None => None,
        };
        let identity = Matrix3x2::identity();
        // SAFETY: drawing between BeginDraw/EndDraw on a live context; the transform is restored.
        unsafe {
            self.dc.SetTransform(&raw const transform);
            if let Some((s, brush, style)) = &stroke {
                self.dc.DrawGeometry(&geometry, brush, s.width, style);
            }
            if let Some(brush) = &fill {
                self.dc.FillGeometry(&geometry, brush, None);
            }
            self.dc.SetTransform(&raw const identity);
        }
        Ok(())
    }

    /// Strokes the arc of a ring `(center, radius, width)` in pixels, `fraction` (0 to 1) of the circle
    /// from the top, clockwise. The geometry is a 100 unit circle in 0.5% steps, so the path cache stays small.
    ///
    /// # Errors
    /// Returns the failing brush or stroke-style creation.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the step count is clamped to 0..=200"
    )]
    pub fn ring_arc(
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

    /// Fills the path `data` stretched to exactly fill `dest` `(left, top, width, height)`, like a XAML
    /// `Path` with `Stretch="Fill"`.
    ///
    /// # Errors
    /// Returns the failing brush creation.
    pub fn icon_stretched(
        &self,
        data: &str,
        dest: (f32, f32, f32, f32),
        color: Color,
    ) -> Result<()> {
        let Some((min_x, min_y, max_x, max_y)) = self.path_bounds(data) else {
            return Ok(());
        };
        let (width, height) = (max_x - min_x, max_y - min_y);
        if width <= 0.0 || height <= 0.0 {
            return Ok(());
        }
        let (sx, sy) = (dest.2 / width, dest.3 / height);
        let matrix = Matrix3x2 {
            M11: sx,
            M22: sy,
            M31: dest.0 - min_x * sx,
            M32: dest.1 - min_y * sy,
            ..Matrix3x2::identity()
        };
        self.fill_path(data, matrix, color)
    }

    /// Fills the path `data` in a XAML `Canvas` placed at `(left, top, unit)`: its origin in pixels and the
    /// pixels of one canvas unit. The path's own coordinates are kept, only scaled and moved.
    ///
    /// # Errors
    /// Returns the failing brush creation.
    pub fn icon_in_canvas(&self, data: &str, place: (f32, f32, f32), color: Color) -> Result<()> {
        let matrix = Matrix3x2 {
            M11: place.2,
            M22: place.2,
            M31: place.0,
            M32: place.1,
            ..Matrix3x2::identity()
        };
        self.fill_path(data, matrix, color)
    }

    fn fill_path(&self, data: &str, matrix: Matrix3x2, color: Color) -> Result<()> {
        let paint = PathPaint {
            fill: Some(color),
            stroke: None,
        };
        self.path(data, matrix, &paint)
    }

    fn flat_stroke_style(&self, round_join: bool) -> Result<ID2D1StrokeStyle> {
        let props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_FLAT,
            endCap: D2D1_CAP_STYLE_FLAT,
            dashCap: D2D1_CAP_STYLE_FLAT,
            lineJoin: if round_join {
                D2D1_LINE_JOIN_ROUND
            } else {
                D2D1_LINE_JOIN_MITER
            },
            miterLimit: 10.0,
            dashStyle: D2D1_DASH_STYLE_SOLID,
            dashOffset: 0.0,
        };
        // SAFETY: `props` outlives the call; no dash array is passed.
        unsafe { self.paths.factory.CreateStrokeStyle(&raw const props, None) }
    }
}
