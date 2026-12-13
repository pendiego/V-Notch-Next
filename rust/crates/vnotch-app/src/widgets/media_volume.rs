//! The volume row of the expanded Media page: a speaker icon that toggles mute, and a 100 DIP bar that sets the
//! session volume on press and drag, and steps it with the wheel (C# `VolumeIcon_MouseDown`, `VolumeBar_MouseDown`,
//! `VolumeBar_MouseMove`, `VolumeBar_MouseWheel` and the `VolumeControlArea` of the music-expanded controls). The
//! session is read and written by the shell's [`VolumeHud`](super::volume_hud::VolumeHud), which the collapsed pill
//! shares.

use std::cell::{Cell, RefCell};

#[cfg(windows)]
use super::input::ratio_on_track;
use crate::easing::{Ease, Motion};

/// The row ends at the calendar card's right edge.
const RIGHT: f32 = 459.0;
/// The bar is 100 DIPs wide and 4 tall (C# `VolumeBarContainer`, `VolumeBarFront`).
const BAR_WIDTH: f32 = 100.0;
const BAR_LEFT: f32 = RIGHT - BAR_WIDTH;
/// The speaker grows on hover (C# `VolumeIcon_MouseEnter`: 1 to 1.2 in 150 ms).
const HOVER_SCALE: f64 = 1.2;
const HOVER_MS: f64 = 150.0;

/// The volume at `x` along the bar, in `0..=1` (C# `SetVolumeFromMousePosition`).
pub(crate) fn bar_value(x: f32) -> f32 {
    ratio_on_track(x, BAR_LEFT, BAR_WIDTH)
}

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
