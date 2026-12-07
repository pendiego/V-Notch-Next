//! The collapsed pill's agent glance: a coloured dot and the most urgent status of the coding agents, with the number of
//! busy sessions at the right when there are several.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Result};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

use vnotch_core::agents::board::Status;

use super::canvas::{Canvas, text};
use super::pill_layout::{GAP_DIP, SECONDARY_DIP, left_edge, mid_y, right_edge};
use crate::agents::glance::Glance;
use crate::draw::{Anchor, Color};
use crate::i18n;
use crate::theme;

const DOT_DIP: f32 = 3.0;
const AMBER: Color = Color(0xF5, 0xB8, 0x4B, 255);
const GREEN: Color = Color(0x30, 0xD1, 0x58, 255);

/// Draws `glance` inside the collapsed notch `area` (window pixels).
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub(crate) fn draw(cx: &dyn Canvas, area: D2D_RECT_F, glance: &Glance) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let (dot, key) = match glance.status {
        Status::NeedsAttention => (AMBER, "agents.needsYou"),
        Status::Working => (theme::accent(), "agents.working"),
        Status::Done => (GREEN, "agents.done"),
        Status::Idle => return Ok(()),
    };
    let left = left_edge(area, s);
    cx.circle((left + DOT_DIP * s, mid), DOT_DIP * s, dot)?;
    let label = i18n::tr(key);
    let block = text(&label, SECONDARY_DIP, theme::INK, cx);
    cx.text_anchored(
        &block,
        (left + (DOT_DIP * 2.0 + GAP_DIP) * s, mid),
        Anchor::Left,
    )?;
    if glance.active > 1 {
        let digits = glance.active.to_string();
        let count = text(&digits, SECONDARY_DIP, theme::INK_DIM, cx);
        let right = right_edge(area, s);
        cx.text_anchored(&count, (right, mid), Anchor::Right)?;
    }
    Ok(())
}
