//! The collapsed pill's keyboard notice: a dot, lit or not, and the Caps Lock state or the layout in use.

use super::canvas::shim::{RectF, Result};
use super::canvas::{Canvas, text};
use super::pill_layout::{GAP_DIP, INSET_DIP, SECONDARY_DIP, font_dip, left_edge, mid_y};
use crate::draw::Anchor;
use crate::key_notice::Notice;
use crate::{i18n, theme};

const DOT_DIP: f32 = 3.0;

fn label(notice: &Notice) -> (bool, String) {
    match notice {
        Notice::Caps(true) => (true, i18n::tr("pillKeys.capsOn")),
        Notice::Caps(false) => (false, i18n::tr("pillKeys.capsOff")),
        Notice::Layout(tag) => (true, tag.clone()),
    }
}

/// Width of the folded pill for `notice`, in DIPs.
///
/// # Errors
/// Returns the failing text measurement.
pub(crate) fn width(cx: &dyn Canvas, notice: &Notice) -> Result<f32> {
    let (_, label) = label(notice);
    let block = text(&label, font_dip(SECONDARY_DIP), theme::ink(), cx);
    Ok(2.0 * INSET_DIP + DOT_DIP * 2.0 + GAP_DIP + cx.text_width(&block)? / cx.scale())
}

/// Draws `notice` inside the collapsed notch `area` (window pixels).
///
/// # Errors
/// Returns the failing painter call.
pub(crate) fn draw(cx: &dyn Canvas, area: RectF, notice: &Notice) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let (lit, label) = label(notice);
    let dot = if lit {
        theme::accent()
    } else {
        theme::ink_faint()
    };
    let left = left_edge(area, s);
    cx.circle((left + DOT_DIP * s, mid), DOT_DIP * s, dot)?;
    let block = text(&label, font_dip(SECONDARY_DIP), theme::ink(), cx);
    cx.text_anchored(
        &block,
        (left + (DOT_DIP * 2.0 + GAP_DIP) * s, mid),
        Anchor::Left,
    )
}
