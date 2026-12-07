//! The volume row of the expanded Media page: a speaker icon that toggles mute, and a 100 DIP bar that sets the
//! session volume on press and drag, and steps it with the wheel (C# `VolumeIcon_MouseDown`, `VolumeBar_MouseDown`,
//! `VolumeBar_MouseMove`, `VolumeBar_MouseWheel` and the `VolumeControlArea` of the music-expanded controls). The
//! session is read and written by the shell's [`VolumeHud`](super::volume_hud::VolumeHud), which the collapsed pill
//! shares.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::Result;
use std::cell::{Cell, RefCell};

#[cfg(windows)]
use windows::core::Result;

#[cfg(windows)]
use super::Shell;
use super::input::{Drag, ratio_on_track};
use super::shell::NotchSpace;
use crate::draw::Color;
#[cfg(windows)]
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::easing::{Ease, Motion, now_ms};
use crate::icon_data;
use crate::theme;

/// Centre of the row, in DIPs from the notch's top: below the calendar card and the widget square.
const ROW_CENTER: f32 = 139.0;
/// The row ends at the calendar card's right edge.
const RIGHT: f32 = 459.0;
/// The bar is 100 DIPs wide and 4 tall (C# `VolumeBarContainer`, `VolumeBarFront`).
const BAR_WIDTH: f32 = 100.0;
const BAR_HEIGHT: f32 = 4.0;
const BAR_LEFT: f32 = RIGHT - BAR_WIDTH;
/// The speaker is 14 DIPs, with a 4 DIP gap to the bar (C# `VolumeIcon` margin).
const ICON_SIZE: f32 = 14.0;
const ICON_GAP: f32 = 4.0;
const ICON_CENTER_X: f32 = BAR_LEFT - ICON_GAP - ICON_SIZE / 2.0;
/// Half-width of the speaker's pointer target.
const ICON_HIT: f32 = 11.0;
/// Half-height of the row's pointer target (C# `AccessibleVolumePanel` is 20 DIPs tall).
const HIT_HALF: f32 = 8.0;
/// The speaker grows on hover (C# `VolumeIcon_MouseEnter`: 1 to 1.2 in 150 ms).
const HOVER_SCALE: f64 = 1.2;
const HOVER_MS: f64 = 150.0;
/// The speaker's opacity while muted.
const MUTED_ALPHA: f32 = 0.5;
const TRACK: Color = Color(0x33, 0x33, 0x33, 255);
const ICON_INK: Color = theme::INK_DIM;

/// The part of the row under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// The speaker: a press toggles mute.
    Icon,
    /// The bar: a press or drag sets the volume.
    Bar,
}

/// The part of the row under `(x, y)` (DIPs from the notch's top-left).
pub(crate) fn hit(x: f32, y: f32) -> Option<Part> {
    if !((ROW_CENTER - HIT_HALF)..=(ROW_CENTER + HIT_HALF)).contains(&y) {
        None
    } else if (BAR_LEFT..=RIGHT).contains(&x) {
        Some(Part::Bar)
    } else if (ICON_CENTER_X - ICON_HIT..=ICON_CENTER_X + ICON_HIT).contains(&x) {
        Some(Part::Icon)
    } else {
        None
    }
}

/// The volume at `x` along the bar, in `0..=1` (C# `SetVolumeFromMousePosition`).
pub(crate) fn bar_value(x: f32) -> f32 {
    ratio_on_track(x, BAR_LEFT, BAR_WIDTH)
}

/// The gesture a press on the row starts. A press on the bar sets the volume as the pointer moves, and a release
/// is never a click, so the page's click handling does not see it.
pub(crate) struct VolumeDrag {
    part: Part,
}

impl VolumeDrag {
    /// The gesture for a press on `part`.
    pub(crate) const fn new(part: Part) -> Self {
        Self { part }
    }
}

impl Drag for VolumeDrag {
    #[cfg(windows)]
    fn update(&mut self, shell: &Shell, x: f32, _y: f32) -> bool {
        self.part == Part::Bar && shell.media_volume_drag(x)
    }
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
    /// The pointer moved to `(x, y)`: grows the speaker while it is on it. Returns whether the hover changed.
    pub(crate) fn hover(&self, x: f32, y: f32, now: f64) -> bool {
        let over = hit(x, y) == Some(Part::Icon);
        if self.hovered.replace(over) == over {
            return false;
        }
        self.grow(now, over);
        true
    }

    /// The pointer left the notch: the speaker shrinks back. Returns whether it had grown.
    pub(crate) fn leave(&self, now: f64) -> bool {
        if !self.hovered.replace(false) {
            return false;
        }
        self.grow(now, false);
        true
    }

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

    #[cfg(windows)]
    /// Draws the row for `level` (`0..=1`) and `muted`: the track, the fill, and the speaker.
    ///
    /// # Errors
    /// Returns the failing Direct2D call.
    pub(crate) fn draw(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        (level, muted): (f32, bool),
    ) -> Result<()> {
        let top = ROW_CENTER - BAR_HEIGHT / 2.0;
        let track = space.rect((BAR_LEFT, top), (BAR_WIDTH, BAR_HEIGHT));
        cx.rounded_rect(track, BAR_HEIGHT / 2.0 * cx.scale, TRACK)?;
        let fill = if muted { 0.0 } else { level.clamp(0.0, 1.0) };
        let width = BAR_WIDTH * fill;
        if width > 0.01 {
            let bar = space.rect((BAR_LEFT, top), (width, BAR_HEIGHT));
            let radius = (BAR_HEIGHT / 2.0).min(width / 2.0) * cx.scale;
            cx.rounded_rect(bar, radius, theme::accent())?;
        }
        self.draw_icon(cx, space, muted)
    }

    #[cfg(windows)]
    fn draw_icon(&self, cx: &DrawCx<'_>, space: &NotchSpace, muted: bool) -> Result<()> {
        let scale = self.icon.borrow().value(now_ms()) as f32;
        let alpha = if muted { MUTED_ALPHA } else { 1.0 };
        let faded = cx.faded(alpha);
        let center = (space.x(ICON_CENTER_X), space.y(ROW_CENTER));
        let rect = space.centered((ICON_CENTER_X, ROW_CENTER), (ICON_SIZE, ICON_SIZE));
        faded.scaled(scale, center, || {
            faded.icon(icon_data::AUDIO_OUTPUT, rect, ICON_INK)
        })
    }
}
