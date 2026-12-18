//! WPF bitmap effects on a group of drawings: `DropShadowEffect` and `BlurEffect`, applied with native
//! effects on a command list the group is recorded into.

use crate::widgets::canvas::shim::Result;

use crate::draw::Color;
use crate::theme;

/// Where the folded pill's inner line runs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PillLine {
    /// The pill's bottom edge.
    pub edge: crate::pill_motion::PillEdge,
    /// Bottom of the pill in pixels.
    pub bottom: f32,
    /// Ink.
    pub color: Color,
}

/// [`pill_line`] on a [`Canvas`] as one polyline (the Slint notch), so the wave is a single path rather than a
/// segment per step.
///
/// # Errors
/// Returns the failing canvas call.
pub(crate) fn pill_line_path(cx: &dyn super::canvas::Canvas, line: &PillLine) -> Result<()> {
    use std::fmt::Write as _;
    const STEP_DIP: f32 = 2.0;
    let s = cx.scale();
    let edge = line.edge;
    let inset = if edge.motion.ripple.is_some() {
        edge.line_corner_inset(theme::PILL_LINE_STROKE * s / 2.0)
    } else {
        edge.radius * 1.75
    };
    let (x0, x1) = (edge.left + inset, edge.left + edge.width - inset);
    let mut data = String::new();
    let mut x = x0;
    let _ = write!(data, "M{x:.2},{:.2}", line.bottom - edge.line_rise(x));
    while x < x1 {
        x = (x + STEP_DIP * s).min(x1);
        let _ = write!(data, " L{x:.2},{:.2}", line.bottom - edge.line_rise(x));
    }
    let paint = crate::icons::PathPaint {
        fill: None,
        stroke: Some(crate::icons::PathStroke {
            width: theme::PILL_LINE_STROKE * s,
            color: line.color,
            round_join: true,
        }),
    };
    cx.path(&data, super::canvas::shim::Matrix3x2::identity(), &paint)
}
