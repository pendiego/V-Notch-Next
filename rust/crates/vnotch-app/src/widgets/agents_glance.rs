//! The collapsed pill's agent glance: a coloured dot and the most urgent status of the coding agents, with the number of
//! busy sessions at the right when there are several.

use crate::widgets::canvas::shim::{RectF, Result};

use vnotch_core::agents::board::Status;

use super::canvas::{Canvas, text};
use super::pill_layout::{GAP_DIP, INSET_DIP, SECONDARY_DIP, font_dip, left_edge, mid_y, right_edge};
use crate::agents::glance::Glance;
use crate::draw::{Anchor, Color};
use crate::i18n;
use crate::theme;

const DOT_DIP: f32 = 3.0;
fn amber() -> Color {
    theme::warn()
}
fn green() -> Color {
    theme::ok()
}

/// Width of the folded pill for `glance`: the dot and status at the left, the busy count at the right, symmetric
/// insets and no empty middle.
///
/// # Errors
/// Returns the failing text measurement.
pub(crate) fn width(cx: &dyn Canvas, glance: &Glance) -> Result<f32> {
    let key = match glance.status {
        Status::NeedsAttention => "agents.needsYou",
        Status::Working => "agents.working",
        Status::Done => "agents.done",
        Status::Idle => return Ok(0.0),
    };
    let s = cx.scale();
    let label = i18n::tr(key);
    let block = text(&label, font_dip(SECONDARY_DIP), theme::ink(), cx);
    let mut content = DOT_DIP * 2.0 + GAP_DIP + cx.text_width(&block)? / s;
    if glance.active > 1 {
        let digits = super::pill_layout::stable(&glance.active.to_string());
        let count = text(&digits, font_dip(SECONDARY_DIP), theme::ink_dim(), cx);
        content += GAP_DIP + cx.text_width(&count)? / s;
    }
    Ok(2.0 * INSET_DIP + content)
}

/// Draws `glance` inside the collapsed notch `area` (window pixels).
///
/// # Errors
/// Returns the failing painter call.
pub(crate) fn draw(cx: &dyn Canvas, area: RectF, glance: &Glance) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let (dot, key) = match glance.status {
        Status::NeedsAttention => (amber(), "agents.needsYou"),
        Status::Working => (theme::accent(), "agents.working"),
        Status::Done => (green(), "agents.done"),
        Status::Idle => return Ok(()),
    };
    let left = left_edge(area, s);
    cx.circle((left + DOT_DIP * s, mid), DOT_DIP * s, dot)?;
    let label = i18n::tr(key);
    let block = text(&label, font_dip(SECONDARY_DIP), theme::ink(), cx);
    cx.text_anchored(
        &block,
        (left + (DOT_DIP * 2.0 + GAP_DIP) * s, mid),
        Anchor::Left,
    )?;
    if glance.active > 1 {
        let digits = glance.active.to_string();
        let count = text(&digits, font_dip(SECONDARY_DIP), theme::ink_dim(), cx);
        let right = right_edge(area, s);
        cx.text_anchored(&count, (right, mid), Anchor::Right)?;
    }
    Ok(())
}
