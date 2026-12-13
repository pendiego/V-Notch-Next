//! Vector icons from XAML path data, cached as native geometries.

use crate::draw::Color;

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
