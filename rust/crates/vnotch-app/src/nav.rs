//! Geometry and reorder state of the navigation icon strip at the top-left of the expanded notch (DIPs).
//!
//! Follows C# `MainWindow.NavTabs.cs`: a press that moves more than 4 px, or holds for 160 ms and moves more than
//! 2 px, starts a reorder. The dragged icon lifts and follows the pointer, the others glide out of its way, and the
//! drop settles the icon into its slot and moves the key in the saved tab order.

use vnotch_core::platform::nav_tabs::{
    calculate_neighbor_offset, calculate_target_slot_hysteresis,
};
use vnotch_core::platform::shell_state::NotchView;

use crate::easing::{self, Motion};

/// Distance from the notch's left edge to the first icon slot.
pub const LEFT: f32 = 14.0;
/// Distance from the notch's top edge to the icon slots: centres them on the status row (`STATUS_TOP`).
pub const TOP: f32 = 0.3;
/// Width and height of one icon slot; the active tab's pill is as tall as a slot.
pub const SLOT: f32 = 28.0;
/// Space between two slots.
pub const GAP: f32 = 1.0;
pub const ICON: f32 = 18.0;
pub const PILL_GAP: f32 = 2.0;
pub const PILL_PAD: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub slot: f32,
    pub pitch: f32,
    pub icon: f32,
}

impl Layout {
    #[must_use]
    pub fn new(slot: f32, pitch: f32) -> Self {
        Self {
            slot,
            pitch,
            icon: ICON.min(slot * 0.78),
        }
    }

    #[must_use]
    pub fn normal() -> Self {
        Self::new(SLOT, SLOT + GAP)
    }
}

const MIN_LABEL_SLOT: f32 = 21.0;

#[must_use]
pub fn fit_layout(count: usize, available: f32, label_extra: f32) -> Layout {
    let normal = Layout::normal();
    if count == 0 {
        return normal;
    }
    let needed = count as f32 * SLOT + (count - 1) as f32 * GAP;
    if needed + label_extra <= available {
        return normal;
    }
    let label_slot = (available - label_extra) / count as f32;
    if label_slot >= MIN_LABEL_SLOT {
        let slot = (label_slot - 0.05).min(SLOT);
        return Layout::new(slot, slot);
    }
    if needed <= available {
        return normal;
    }
    let slot = (available / count as f32).clamp(1.0, SLOT);
    Layout::new(slot, slot)
}
/// A press that moves further than this starts a reorder (C# `movedPastThreshold`).
const MOVE_PX: f32 = 4.0;
/// A held press starts a reorder once it moves further than this (C# `heldPastThreshold`).
const HOLD_PX: f32 = 2.0;
/// Hold time that starts a reorder (C# `HoldToDragThresholdMs`).
const HOLD_MS: f64 = 160.0;
/// Lift of the dragged icon (C# `AnimateNavDragLift`).
const LIFT_MS: f64 = 200.0;
/// Glide of the displaced icons and of the drop settle (C# `AnimateElementToX`).
const SETTLE_MS: f64 = 240.0;
/// Extra scale of a fully lifted icon (C# 1.14).
const LIFT_SCALE: f64 = 0.14;
/// Rise of a fully lifted icon in DIPs (C# -2.5).
const LIFT_RISE: f64 = -2.5;
/// Offsets closer than this to their target are not glided again (C# 0.5 DIP tolerance).
const RETARGET_EPSILON: f64 = 0.5;

/// Left edge of slot `index` when every tab is a plain icon slot (the layout while a tab is pressed or glides).
#[must_use]
pub fn slot_left(index: usize, layout: Layout) -> f32 {
    LEFT + index as f32 * layout.pitch
}

/// Plain layout of `count` tabs as `(left, width)` cells.
#[must_use]
pub fn uniform_cells(count: usize, layout: Layout) -> Vec<(f32, f32)> {
    (0..count)
        .map(|i| (slot_left(i, layout), layout.slot))
        .collect()
}

/// Tab under the point `(x, y)` given relative to the notch's top-left corner, among `cells` as `(left, width)`.
#[must_use]
pub fn cell_hit(cells: &[(f32, f32)], x: f32, y: f32) -> Option<usize> {
    if !(TOP..TOP + SLOT).contains(&y) {
        return None;
    }
    cells
        .iter()
        .position(|&(left, width)| (left..left + width).contains(&x))
}

/// The `nav.*` key of the C# navigation button for `view` (C# `MainWindow.Accessibility.cs` lines 37-38). The AI usage
/// tab has no C# button; its key is the one the locale files carry for it.
#[must_use]
pub const fn tab_key(view: NotchView) -> &'static str {
    match view {
        NotchView::Media | NotchView::Compact => "nav.media",
        NotchView::Secondary => "nav.clipboard",
        NotchView::Timer => "nav.timer",
        NotchView::AudioMixer => "nav.audio",
        NotchView::AiUsage => "nav.aiUsage",
        NotchView::Notes => "nav.notes",
        NotchView::Controls => "nav.controls",
        NotchView::Battery => "nav.battery",
        NotchView::LocalSend => "nav.localsend",
        NotchView::Calendar => "nav.calendar",
        NotchView::Agents => "nav.agents",
        NotchView::Obs => "nav.obs",
        NotchView::Prompter => "nav.prompter",
    }
}

/// The tab order after the key `dragged` is dropped where `target` was: the key leaves its place and is inserted
/// at the target's index, as C# `CommitFinalTabOrder` does on the full panel (hidden tabs included).
#[must_use]
pub fn moved_order(order: &[String], dragged: &str, target: &str) -> Vec<String> {
    let mut out = order.to_vec();
    let from = out.iter().position(|key| key.eq_ignore_ascii_case(dragged));
    let to = out.iter().position(|key| key.eq_ignore_ascii_case(target));
    if let (Some(from), Some(to)) = (from, to) {
        let key = out.remove(from);
        out.insert(to, key);
    }
    out
}

/// Slot index as the `i32` the core tab helpers take.
fn as_slot(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX)
}

/// Horizontal position of slot `index` relative to the first slot, in DIPs.
fn pos(index: usize, pitch: f32) -> f64 {
    f64::from(as_slot(index)) * f64::from(pitch)
}

/// A press on one tab, until it is released.
#[derive(Clone, Copy)]
struct Press {
    index: usize,
    start_x: f32,
    pressed_ms: f64,
    dx: f32,
    target: usize,
    dragging: bool,
}

/// Press, reorder and glide state of the tab strip.
pub struct Reorder {
    press: Option<Press>,
    /// Horizontal offset of the icon in each slot, in DIPs.
    offsets: Vec<Motion>,
    /// Lift of the icon at `lifted`: 0 at rest, 1 fully lifted.
    lift: Motion,
    lifted: usize,
}

impl Default for Reorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Reorder {
    /// No press and no motion.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            press: None,
            offsets: Vec::new(),
            lift: Motion::at(0.0),
            lifted: 0,
        }
    }

    /// Whether the held tab has become a reorder drag: only then does the strip drop its label for the fixed slots,
    /// so a plain click releases over the same cell it pressed.
    #[must_use]
    pub fn dragging(&self) -> bool {
        self.press.is_some_and(|press| press.dragging)
    }

    /// A press on the tab in slot `index` at `x` (DIPs from the notch's left edge) at `now` ms.
    pub fn press(&mut self, index: usize, x: f32, now: f64) {
        self.press = Some(Press {
            index,
            start_x: x,
            pressed_ms: now,
            dx: 0.0,
            target: index,
            dragging: false,
        });
    }

    /// The pointer at `x` while a tab is held. Starts the reorder once the press passed its thresholds, then
    /// follows the pointer. `count` is the number of visible tabs. Returns whether the strip changed.
    pub fn move_to(&mut self, x: f32, now: f64, count: usize, pitch: f32) -> bool {
        let Some(mut press) = self.press else {
            return false;
        };
        if !press.dragging {
            let moved = (x - press.start_x).abs();
            let held = now - press.pressed_ms >= HOLD_MS && moved > HOLD_PX;
            if moved <= MOVE_PX && !held {
                return false;
            }
            press.dragging = true;
            press.start_x = x;
            self.lifted = press.index;
            self.lift.retarget(now, 1.0, (LIFT_MS, easing::APPLE_OUT));
        }
        press.dx = x - press.start_x;
        self.follow(&mut press, now, count, pitch);
        self.press = Some(press);
        true
    }

    /// Moves the dragged icon with the pointer and glides the others to open a gap at the target slot.
    fn follow(&mut self, press: &mut Press, now: f64, count: usize, pitch: f32) {
        self.fit(count);
        self.offsets[press.index].set(f64::from(press.dx));
        let visual = pos(press.index, pitch) + f64::from(press.dx);
        if let Ok(target) = calculate_target_slot_hysteresis(
            as_slot(press.target),
            visual,
            f64::from(pitch),
            as_slot(count),
        ) {
            press.target = usize::try_from(target).unwrap_or(press.target);
        }
        for (i, offset) in self.offsets.iter_mut().enumerate() {
            if i == press.index {
                continue;
            }
            let desired = calculate_neighbor_offset(
                as_slot(i),
                as_slot(press.index),
                as_slot(press.target),
                f64::from(pitch),
            )
            .unwrap_or(0.0);
            if (offset.target() - desired).abs() >= RETARGET_EPSILON {
                offset.retarget(now, desired, (SETTLE_MS, easing::APPLE_OUT));
            }
        }
    }

    /// Ends the press. Returns `Some((from, to))` for a reorder, which the caller applies to its tabs, and `None`
    /// for a click or a press that never became a reorder.
    pub fn release(&mut self, now: f64, count: usize, pitch: f32) -> Option<(usize, usize)> {
        let press = self.press.take()?;
        if !press.dragging {
            return None;
        }
        self.fit(count);
        // The icon settles from where it is under the pointer into its new slot.
        let shown = f64::from(press.dx) + pos(press.index, pitch) - pos(press.target, pitch);
        for offset in &mut self.offsets {
            *offset = Motion::at(0.0);
        }
        self.offsets[press.target] = Motion::at(shown);
        self.offsets[press.target].retarget(now, 0.0, (SETTLE_MS, easing::APPLE_OUT));
        self.lift.retarget(now, 0.0, (LIFT_MS, easing::APPLE_OUT));
        self.lifted = press.target;
        Some((press.index, press.target))
    }

    /// Drops a press that was cancelled: the icon and the others return to rest at once.
    pub fn cancel(&mut self) {
        self.press = None;
        for offset in &mut self.offsets {
            *offset = Motion::at(0.0);
        }
        self.lift = Motion::at(0.0);
        self.lifted = 0;
    }

    /// Horizontal offset in DIPs, vertical offset in DIPs, and scale of the icon in slot `index` at `now`.
    #[must_use]
    pub fn visual(&self, index: usize, now: f64) -> (f64, f64, f64) {
        let dx = self
            .offsets
            .get(index)
            .map_or(0.0, |offset| offset.value(now));
        let lift = if index == self.lifted {
            self.lift.value(now)
        } else {
            0.0
        };
        (dx, LIFT_RISE * lift, 1.0 + LIFT_SCALE * lift)
    }

    /// Whether a lift or a glide is still running at `now`, so the strip needs frames.
    #[must_use]
    pub fn animating(&self, now: f64) -> bool {
        !self.lift.done(now) || self.offsets.iter().any(|offset| !offset.done(now))
    }

    /// Keeps one offset per visible tab.
    fn fit(&mut self, count: usize) {
        if self.offsets.len() != count {
            self.offsets.resize_with(count, || Motion::at(0.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[&str]) -> Vec<String> {
        list.iter().map(|key| (*key).to_owned()).collect()
    }

    #[test]
    fn hits_each_slot_and_misses_the_gaps() {
        let layout = Layout::normal();
        let cells = uniform_cells(6, layout);
        assert_eq!(cell_hit(&cells, 25.0, 14.0), Some(0));
        assert_eq!(cell_hit(&cells, 51.0, 14.0), Some(1));
        assert_eq!(
            cell_hit(&cells, slot_left(0, layout) + SLOT + GAP / 2.0, 14.0),
            None
        );
        assert_eq!(cell_hit(&cells, slot_left(5, layout) + 10.0, 14.0), Some(5));
    }

    #[test]
    fn misses_outside_the_strip() {
        let layout = Layout::normal();
        let cells = uniform_cells(6, layout);
        assert_eq!(cell_hit(&cells, 5.0, 14.0), None);
        assert_eq!(cell_hit(&cells, 25.0, 40.0), None);
        assert_eq!(cell_hit(&cells, slot_left(6, layout) + 5.0, 14.0), None);
    }

    #[test]
    fn narrow_strip_squeezes_into_available_width() {
        let compact = fit_layout(11, 212.0, 45.0);
        assert!(compact.pitch < Layout::normal().pitch);
        assert!(compact.icon < ICON);
        let cells = uniform_cells(11, compact);
        let last = cells[10];
        assert!(last.0 + last.1 <= LEFT + 212.0 + 0.01);
    }

    #[test]
    fn normal_width_squeezes_slots_to_keep_the_active_label() {
        let layout = fit_layout(11, 364.8, 72.0);
        assert!(layout.pitch < Layout::normal().pitch);
        assert!(layout.pitch >= MIN_LABEL_SLOT);
        assert!(11.0 * layout.pitch + 72.0 <= 364.8);
        assert_eq!(layout.icon, ICON);
    }

    #[test]
    fn drag_uses_the_fitted_label_pitch() {
        let layout = fit_layout(9, 364.8, 114.0);
        assert!(layout.pitch < Layout::normal().pitch);
        let mut reorder = Reorder::new();
        let start = LEFT + 2.0 * layout.pitch;
        reorder.press(2, start, 0.0);
        assert!(reorder.move_to(start + 10.0, 200.0, 9, layout.pitch));
        assert!(reorder.dragging());
        assert!(reorder.animating(200.0));
        assert!(reorder.release(300.0, 9, layout.pitch).is_some());
    }

    #[test]
    fn cancel_resets_a_dragged_tab_and_its_lift() {
        let layout = Layout::normal();
        let mut reorder = Reorder::new();
        let start = LEFT + 2.0 * layout.pitch;
        reorder.press(2, start, 0.0);
        assert!(reorder.move_to(start + 10.0, 200.0, 9, layout.pitch));
        reorder.cancel();
        assert!(!reorder.dragging());
        assert!(!reorder.animating(200.0));
        assert_eq!(reorder.visual(2, 200.0), (0.0, 0.0, 1.0));
        assert!(reorder.release(300.0, 9, layout.pitch).is_none());
    }

    #[test]
    fn hits_a_widened_active_pill_over_its_label() {
        let cells = [(14.0, 80.0), (98.0, SLOT)];
        assert_eq!(cell_hit(&cells, 90.0, 14.0), Some(0));
        assert_eq!(cell_hit(&cells, 100.0, 14.0), Some(1));
    }

    #[test]
    fn moves_the_key_to_the_target_index() {
        let order = keys(&["Media", "Timer", "Secondary", "Notes"]);
        let moved = moved_order(&order, "Media", "Notes");
        // C# `CommitFinalTabOrder`: remove the dragged key, then insert at the target's pre-removal index.
        assert_eq!(moved, keys(&["Timer", "Secondary", "Notes", "Media"]));
    }
}
