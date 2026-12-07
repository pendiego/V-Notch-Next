//! Hover tooltips of the expanded notch's status row: the battery, the update icon and the settings gear (the C#
//! `ToolTip`s of those controls). A tooltip shows after [`DELAY_MS`] of hover (C# `InitialShowDelay`), sits under its
//! target, and hides when a press starts or the pointer leaves. Frames run only while one waits for its delay.

use std::cell::RefCell;

#[cfg(windows)]
use windows::core::Result;

#[cfg(windows)]
use super::shell::{NotchSpace, text};
#[cfg(windows)]
use crate::draw::{Anchor, Color, DrawCx};
use crate::easing::now_ms;
#[cfg(windows)]
use crate::theme;

/// Hover time before a tooltip shows, in milliseconds (C# `ToolTipService.InitialShowDelay`).
const DELAY_MS: f64 = 500.0;
const TEXT_SIZE: f32 = 12.0;
/// Horizontal padding, height, and top edge below the notch's top, in DIPs.
const PAD_X: f32 = 10.0;
const HEIGHT: f32 = 22.0;
const TOP: f32 = 27.0;
/// The least gap kept to the notch's side edges.
const EDGE: f32 = 6.0;

/// A tooltip's text, and the x of its target's centre in DIPs from the notch's left edge.
#[derive(Debug, Clone, PartialEq)]
pub struct Tip {
    /// Centre of the target.
    pub center: f32,
    /// The text shown.
    pub text: String,
}

/// The tooltip under the pointer: its text, when the hover began, and whether a press hid it.
struct Hover {
    tip: Tip,
    since: f64,
    dismissed: bool,
}

impl Hover {
    fn visible(&self, now: f64) -> bool {
        !self.dismissed && now >= self.since + DELAY_MS
    }
}

/// The status row's tooltip.
#[derive(Default)]
pub struct Tooltip {
    hover: RefCell<Option<Hover>>,
}

impl Tooltip {
    /// The pointer is over `tip`, or over nothing when `None`. A target keeps its running delay while the pointer
    /// stays on it; a new target starts one. Returns whether what shows may have changed.
    pub fn hover(&self, tip: Option<Tip>) -> bool {
        let mut slot = self.hover.borrow_mut();
        let Some(tip) = tip else {
            return slot.take().is_some_and(|h| h.visible(now_ms()));
        };
        if let Some(current) = slot
            .as_mut()
            .filter(|h| h.tip.center.total_cmp(&tip.center).is_eq())
        {
            if current.tip.text == tip.text {
                return false;
            }
            current.tip.text = tip.text;
            return true;
        }
        *slot = Some(Hover {
            tip,
            since: now_ms(),
            dismissed: false,
        });
        true
    }

    /// A press hides the tooltip until the pointer moves to another target. Returns whether one was showing.
    pub fn dismiss(&self) -> bool {
        let now = now_ms();
        self.hover.borrow_mut().as_mut().is_some_and(|h| {
            let showing = h.visible(now);
            h.dismissed = true;
            showing
        })
    }

    /// Whether a tooltip still waits for its delay, so the window keeps painting until it shows.
    #[must_use]
    pub fn pending(&self) -> bool {
        let now = now_ms();
        self.hover
            .borrow()
            .as_ref()
            .is_some_and(|h| !h.dismissed && now < h.since + DELAY_MS)
    }

#[cfg(windows)]
    /// Draws the tooltip, once it is due, centred on its target and kept inside the notch `space`.
    ///
    /// # Errors
    /// Returns the failing Direct2D or `DirectWrite` call.
    pub fn draw(&self, cx: &DrawCx<'_>, space: &NotchSpace) -> Result<()> {
        let now = now_ms();
        let slot = self.hover.borrow();
        let Some(hover) = slot.as_ref().filter(|h| h.visible(now)) else {
            return Ok(());
        };
        let label = text(&hover.tip.text, TEXT_SIZE, Color::WHITE, cx);
        let width = cx.text_width(&label)? / cx.scale + 2.0 * PAD_X;
        let left = (hover.tip.center - width / 2.0)
            .min(space.width - EDGE - width)
            .max(EDGE);
        let box_rect = space.rect((left, TOP), (width, HEIGHT));
        cx.rounded_rect(box_rect, HEIGHT / 2.0 * cx.scale, theme::CARD_HOVER)?;
        let centre = (space.x(left + width / 2.0), space.y(TOP + HEIGHT / 2.0));
        cx.text_anchored(&label, centre, Anchor::Center)
    }
}
