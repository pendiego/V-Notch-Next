//! Dragging a category chip to reorder the row (`ClipboardTray.Reorder.cs`, `ReorderMotion.cs`). A press on a chip
//! that moves past the drag distance lifts it: a ghost follows the pointer, the other chips slide aside and a marker
//! shows the free slot. Dropping inside the row saves the order and lands the ghost in its slot; a press on the row's
//! background still scrolls the row. Slint reports each chip's width; the maths is `vnotch_core::clipboard::tray_ui`.

use std::time::{Duration, Instant};

use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, ModelRc, VecModel};
use vnotch_core::clipboard::tray_ui::{
    CategoryDragPlan, category_drop_speed, plan_category_drag,
};

use super::{ClipboardBridge, Hit, NotchBridge, NotchWindow, Shared};

/// The row's width and the chip height (`ChipRow`).
const ROW_W: f32 = 620.0;
const CHIP_H: f32 = 24.0;
/// The row's top in the page (`ChipRow` y).
const ROW_TOP: f32 = 88.0;
/// Where the first chip starts and the gap between chips.
const LEFT: f32 = 20.0;
const SPACING: f32 = 8.0;
/// Movement that turns a press into a drag (`SystemParameters.MinimumHorizontalDragDistance`).
const DRAG_THRESHOLD: f32 = 4.0;
/// How long the ghost glides into its slot (`BeginCategoryReorderLanding`).
const LANDING: Duration = Duration::from_millis(160);
/// Edge auto-scroll while dragging: `category_drop_speed` times this per second.
const SCROLL_PER_SECOND: f32 = 50.0;

/// A press on the chip row.
pub(super) struct Press {
    /// Window x, the row's x and the row's scroll when it began.
    start_x: f32,
    row_x: f32,
    offset: f32,
    moved: bool,
    /// The chip pressed, `None` on the row's background.
    source: Option<usize>,
}

/// A chip held by the pointer.
struct Drag {
    src: usize,
    grip_x: f32,
    point: (f32, f32),
    plan: Option<CategoryDragPlan>,
    frame: Instant,
}

/// The ghost gliding into the slot it was dropped on.
struct Landing {
    /// The ghost's destination in the row's coordinates and the chip hidden under it.
    to_x: f32,
    hide: usize,
    width: f32,
    until: Instant,
    pushed: bool,
}

/// What the chip row keeps between events.
#[derive(Default)]
pub(super) struct Chips {
    widths: Vec<f32>,
    press: Option<Press>,
    drag: Option<Drag>,
    landing: Option<Landing>,
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// The slots of `widths` in the row's viewport at scroll `offset`.
fn origins(widths: &[f32], offset: f32) -> Vec<f64> {
    let mut x = LEFT - offset;
    widths
        .iter()
        .map(|w| {
            let at = x;
            x += w + SPACING;
            f64::from(at)
        })
        .collect()
}

/// Draws the row at rest: no ghost, marker or shift.
pub(super) fn clear_bridge(b: &ClipboardBridge<'_>) {
    b.set_chip_landing(false);
    b.set_chip_drag_src(-1);
    b.set_chip_hide(-1);
    b.set_chip_shifts(model(Vec::new()));
    b.set_chip_ghost_on(false);
    b.set_chip_gap_on(false);
}

impl Shared {
    /// Slint measured chip `index`.
    pub(super) fn chip_width(&self, index: i32, width: f32) {
        let Ok(i) = usize::try_from(index) else {
            return;
        };
        let mut local = self.local.borrow_mut();
        let widths = &mut local.chips.widths;
        if widths.len() <= i {
            widths.resize(i + 1, 0.0);
        }
        widths[i] = width;
    }

    /// A press on the row (`chip` -1) or on a chip.
    pub(super) fn chip_press(&self, b: &ClipboardBridge<'_>, start_x: f32, row_x: f32, chip: i32) {
        clear_bridge(b);
        let offset = self.page.slint_chip_pos();
        let mut local = self.local.borrow_mut();
        local.chips.drag = None;
        local.chips.landing = None;
        local.chips.press = Some(Press {
            start_x,
            row_x,
            offset,
            moved: false,
            source: usize::try_from(chip).ok(),
        });
    }

    /// The pointer moved with the button down: a chip is lifted, or the row scrolls.
    pub(super) fn chip_move(&self, b: &ClipboardBridge<'_>, x: f32, row_x: f32, row_y: f32) {
        enum Next {
            Nothing,
            Plan,
            Scroll(f32),
        }
        let next = {
            let mut local = self.local.borrow_mut();
            let chips = &mut local.chips;
            if let Some(drag) = chips.drag.as_mut() {
                drag.point = (row_x, row_y);
                Next::Plan
            } else if let Some(press) = chips.press.as_mut() {
                let dx = x - press.start_x;
                if !press.moved && dx.abs() < DRAG_THRESHOLD {
                    Next::Nothing
                } else {
                    press.moved = true;
                    let (offset, grip) = (press.offset, press.row_x);
                    let measured = chips.widths.len() >= self.page.slint_chip_count();
                    match press.source {
                        Some(src) if measured && src < chips.widths.len() => {
                            chips.drag = Some(Drag {
                                src,
                                grip_x: grip - origins(&chips.widths, offset)[src] as f32,
                                point: (row_x, row_y),
                                plan: None,
                                frame: Instant::now(),
                            });
                            Next::Plan
                        }
                        _ => Next::Scroll(offset - dx),
                    }
                }
            } else {
                Next::Nothing
            }
        };
        match next {
            Next::Plan => self.plan_drag(b),
            Next::Scroll(requested) => self.page.slint_drag_chips(requested),
            Next::Nothing => {}
        }
    }

    /// Evaluates the drag at the pointer's place and pushes the ghost, the shifts and the marker.
    fn plan_drag(&self, b: &ClipboardBridge<'_>) {
        let mut local = self.local.borrow_mut();
        // Measurements of chips that are gone must not take part in the plan.
        local.chips.widths.truncate(self.page.slint_chip_count());
        let widths: Vec<f64> = local.chips.widths.iter().map(|w| f64::from(*w)).collect();
        let origins = origins(&local.chips.widths, self.page.slint_chip_pos());
        let Some(drag) = local.chips.drag.as_mut() else {
            return;
        };
        let plan = plan_category_drag(
            &origins,
            &widths,
            f64::from(SPACING),
            drag.src,
            (f64::from(drag.point.0), f64::from(drag.point.1)),
            f64::from(drag.grip_x),
            (f64::from(ROW_W), f64::from(CHIP_H)),
        );
        let src = drag.src;
        let width = widths.get(src).copied().unwrap_or(0.0) as f32;
        b.set_chip_landing(false);
        b.set_chip_drag_src(i32::try_from(src).unwrap_or(-1));
        b.set_chip_hide(i32::try_from(src).unwrap_or(-1));
        b.set_chip_ghost_chip(i32::try_from(src).unwrap_or(-1));
        b.set_chip_ghost_w(width);
        if let Some(plan) = &plan {
            b.set_chip_ghost_x(plan.ghost_left as f32);
            b.set_chip_ghost_y(plan.ghost_top as f32);
            b.set_chip_ghost_opacity(plan.ghost_opacity as f32);
            b.set_chip_ghost_on(true);
            b.set_chip_gap_on(plan.valid);
            // Outside the row the chips keep their last preview, as in the original.
            if plan.valid {
                b.set_chip_gap_x(plan.gap_x as f32);
                b.set_chip_shifts(model(plan.shifts.iter().map(|s| *s as f32).collect()));
            }
        }
        // The last valid plan decides the drop; an invalid one cancels it.
        drag.plan = plan;
    }

    /// The button went up over chip `chip` (-1 for the row). A click picks the chip; a click on the row's background
    /// returns its window x so the caller hands it to the notch; a drag drops the chip.
    pub(super) fn chip_release(&self, chip: i32) -> Option<f32> {
        let mut local = self.local.borrow_mut();
        let press = local.chips.press.take()?;
        let Some(drag) = local.chips.drag.take() else {
            drop(local);
            if press.moved {
                return None;
            }
            return match usize::try_from(chip) {
                Ok(i) => {
                    self.press(Hit::Chip(i));
                    None
                }
                Err(_) => Some(press.start_x),
            };
        };
        let width = local.chips.widths.get(drag.src).copied().unwrap_or(0.0);
        let mut widths = local.chips.widths.clone();
        drop(local);
        let before = drag.plan.as_ref().filter(|p| p.valid).map(|p| p.before);
        // A drop inside the row moves the chip and lands in the new slot; otherwise the ghost returns to its own.
        let moved = before.and_then(|before| self.page.slint_move_chip(drag.src, before));
        let hide = moved.unwrap_or(drag.src);
        if let Some(new_index) = moved {
            let w = widths.remove(drag.src);
            widths.insert(new_index, w);
        }
        let to_x = origins(&widths, self.page.slint_chip_pos())[hide] as f32;
        let mut local = self.local.borrow_mut();
        local.chips.widths = widths;
        local.chips.landing = Some(Landing {
            to_x,
            hide,
            width,
            until: Instant::now() + LANDING,
            pushed: false,
        });
        None
    }

    /// One tick: edge auto-scroll while a chip is held, and the landing's push and end. True when a frame is needed.
    pub(super) fn tick_chips(&self, b: &ClipboardBridge<'_>, now: Instant) -> bool {
        let mut local = self.local.borrow_mut();
        if local.chips.drag.as_ref().is_some_and(|d| d.src >= self.page.slint_chip_count()) {
            // The chip under the pointer is gone (the row shrank): end the drag instead of ticking on.
            local.chips.drag = None;
            local.chips.press = None;
            drop(local);
            clear_bridge(b);
            return false;
        }
        if let Some(drag) = local.chips.drag.as_mut() {
            let dt = now.duration_since(drag.frame).as_secs_f32().min(0.05);
            drag.frame = now;
            let valid = drag.plan.as_ref().is_some_and(|p| p.valid);
            let speed = category_drop_speed(f64::from(drag.point.0), f64::from(ROW_W)) as f32;
            drop(local);
            if valid && speed != 0.0 {
                self.page.slint_scroll_chips(speed * SCROLL_PER_SECOND * dt);
                self.plan_drag(b);
            }
            return true;
        }
        let Some(landing) = local.chips.landing.as_mut() else {
            return false;
        };
        if now >= landing.until {
            local.chips.landing = None;
            drop(local);
            clear_bridge(b);
            return false;
        }
        if !landing.pushed {
            landing.pushed = true;
            // Order matters: the ghost's glide is only timed once `landing` is set.
            b.set_chip_landing(true);
            b.set_chip_ghost_x(landing.to_x);
            b.set_chip_ghost_y(0.0);
            b.set_chip_ghost_w(landing.width);
            b.set_chip_ghost_opacity(1.0);
            b.set_chip_hide(i32::try_from(landing.hide).unwrap_or(-1));
            b.set_chip_drag_src(-1);
            b.set_chip_gap_on(false);
            b.set_chip_shifts(model(Vec::new()));
        }
        true
    }
}

/// The chip at (`x`, `y`) in the row's own coordinates, `None` in the gaps and outside the row.
fn chip_index_at(widths: &[f32], offset: f32, x: f32, y: f32) -> Option<usize> {
    if !(0.0..CHIP_H).contains(&y) || !(0.0..ROW_W).contains(&x) {
        return None;
    }
    origins(widths, offset)
        .iter()
        .zip(widths)
        .position(|(at, w)| (*at as f32..*at as f32 + w).contains(&x))
}

impl Shared {
    /// The category chip under screen point `pt` (physical pixels), the lookup a drop on a chip resolves against
    /// (`Category_Drop`). `None` outside the row or while the row is being edited.
    pub(super) fn chip_at(&self, ui: &NotchWindow, pt: (i32, i32)) -> Option<String> {
        let window = ui.window();
        // The client area's origin: a native frame must not shift the row.
        let pos = window.with_winit_window(|w| w.inner_position().ok()).flatten()?;
        let scale = window.scale_factor();
        let notch = ui.global::<NotchBridge<'_>>();
        let x = (pt.0 - pos.x) as f32 / scale - notch.get_notch_x();
        let y = (pt.1 - pos.y) as f32 / scale - notch.get_notch_y() - ROW_TOP;
        let local = self.local.try_borrow().ok()?;
        let index = chip_index_at(&local.chips.widths, self.page.slint_chip_pos(), x, y)?;
        drop(local);
        self.page.slint_chip_key(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_follow_widths_spacing_and_scroll() {
        assert_eq!(origins(&[60.0, 40.0], 0.0), vec![20.0, 88.0]);
        assert_eq!(origins(&[60.0, 40.0], 12.0), vec![8.0, 76.0]);
    }

    #[test]
    fn a_point_finds_the_chip_under_it() {
        let widths = [60.0, 40.0];
        assert_eq!(chip_index_at(&widths, 0.0, 30.0, 10.0), Some(0));
        assert_eq!(chip_index_at(&widths, 0.0, 84.0, 10.0), None);
        assert_eq!(chip_index_at(&widths, 0.0, 100.0, 10.0), Some(1));
        assert_eq!(chip_index_at(&widths, 0.0, 100.0, 30.0), None);
        assert_eq!(chip_index_at(&widths, 50.0, 29.0, 10.0), Some(0));
    }
}
