//! The speaker of the expanded Media page's volume strip: it toggles mute and grows on hover (C#
//! `VolumeIcon_MouseDown`, `VolumeIcon_MouseEnter`). The session is read and written by the shell's
//! [`VolumeHud`](super::volume_hud::VolumeHud), which the collapsed pill shares.

use std::cell::{Cell, RefCell};

use crate::easing::{Ease, Motion};

/// The speaker grows on hover (C# `VolumeIcon_MouseEnter`: 1 to 1.2 in 150 ms).
const HOVER_SCALE: f64 = 1.2;
const HOVER_MS: f64 = 150.0;

/// The speaker's hover growth. The volume itself lives in the shell's volume HUD.
#[derive(Debug)]
pub struct MediaVolume {
    icon: RefCell<Motion>,
    hovered: Cell<bool>,
}

impl Default for MediaVolume {
    fn default() -> Self {
        Self {
            icon: RefCell::new(Motion::at(1.0)),
            hovered: Cell::new(false),
        }
    }
}

impl MediaVolume {
    /// The speaker's scale at `now`.
    pub(crate) fn icon_scale(&self, now: f64) -> f32 {
        self.icon.borrow().value(now) as f32
    }

    /// The pointer entered or left the speaker; returns whether the hover changed.
    pub(crate) fn hover_icon(&self, over: bool, now: f64) -> bool {
        if self.hovered.replace(over) == over {
            return false;
        }
        self.grow(now, over);
        true
    }

    /// Whether the speaker's growth is still running at `now`.
    pub(crate) fn animating(&self, now: f64) -> bool {
        !self.icon.borrow().done(now)
    }

    fn grow(&self, now: f64, over: bool) {
        let scale = if over { HOVER_SCALE } else { 1.0 };
        self.icon
            .borrow_mut()
            .retarget(now, scale, (HOVER_MS, Ease::QuadOut));
    }
}
