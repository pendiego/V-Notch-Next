//! What the Slint Timer page reads from [`TimerPage`]: one sampled [`Look`] of the panel, the completion overlay's
//! [`CompletionLook`], and the pointer entry points that have no `Shell` to hang a `Drag` on.

use super::{
    Button, CARET_BLINK_MS, KNOB_SLIDE, Motion, NOISES, Part, Repeat, SwapLook, TimerAction,
    TimerPage, VOLUME_LEFT, VOLUME_WIDTH, button_center, countdown_hit, in_volume, now_ms,
    press_scale, ratio_on_track, shake_offset, swap_digits, swap_editor,
};

/// The noise chips' locale keys, in chip order.
pub(crate) const NOISE_KEYS: [&str; NOISES.len()] = NOISES;

/// What the Slint Timer page draws from at one instant, as plain numbers (`[a, r, g, b]` colours, DIPs, `0..=1`
/// opacities). Built by [`TimerPage::look`] from the same motion state the former painter reads.
#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "a snapshot of independent on/off looks, one field per Slint property"
)]
pub(crate) struct Look {
    /// The countdown runs: the start button shows pause on red.
    pub running: bool,
    /// Reset button scale (hover and press).
    pub reset_scale: f32,
    /// Start button scale (hover and press).
    pub start_scale: f32,
    /// Mute speaker scale (hover 1.12, press dip 0.88).
    pub speaker_scale: f32,
    /// Step capsule opacity.
    pub stepper_alpha: f32,
    /// Glow of the capsule's upper half.
    pub plus_glow: [u8; 4],
    /// Glow of the capsule's lower half.
    pub minus_glow: [u8; 4],
    /// The countdown text.
    pub digits_text: String,
    /// The digits' opacity, rise (DIPs) and scale while they swap with the editor; `None` when hidden.
    pub digits: Option<(f32, f32, f32)>,
    /// The editor's opacity, rise (DIPs) and scale; `None` when hidden.
    pub editor: Option<(f32, f32, f32)>,
    /// The editor's text.
    pub editor_text: String,
    /// Whether all of the editor's text is selected.
    pub selected: bool,
    /// Whether the caret is in its visible phase.
    pub caret: bool,
    /// Rejected-entry shake offset in DIPs.
    pub shake: f32,
    /// Shown progress, `0..=1`.
    pub progress: f32,
    /// Noise chip hover fades.
    pub chip_fade: [f32; NOISES.len()],
    /// Noise chip label scales.
    pub chip_scale: [f32; NOISES.len()],
    /// The playing noise, `-1` for none.
    pub playing: i32,
    /// The sliding accent pill: centre x, opacity, height fraction.
    pub selection: (f32, f32, f32),
    /// Whether the noise is muted.
    pub muted: bool,
    /// Volume fill fraction.
    pub fill: f32,
    /// Whether the sync switch is on.
    pub sync_on: bool,
    /// The sync knob's travel in DIPs.
    pub knob: f32,
    /// Volume bar thickness factor, `1..=1.5`.
    pub bar: f32,
}

/// The countdown-complete overlay at one instant, in DIPs relative to the pill's top-left.
#[derive(Debug, Clone)]
pub(crate) struct CompletionLook {
    /// Whole overlay opacity.
    pub alpha: f32,
    /// Whole overlay drop in DIPs.
    pub dy: f32,
    /// Opacity of the black surface.
    pub surface: f32,
    /// Scale of the overlay while the pointer is over the pill.
    pub pill_scale: f32,
    /// The flashing "00:00": opacity, rise, scale.
    pub text: (f32, f32, f32),
    /// The restart button.
    pub restart: ButtonLook,
    /// The dismiss button.
    pub dismiss: ButtonLook,
}

/// One completion button.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ButtonLook {
    /// Centre in DIPs from the pill's top-left.
    pub center: (f32, f32),
    /// Opacity.
    pub alpha: f32,
    /// Pop-in times hover-swing scale.
    pub scale: f32,
    /// Rotation in degrees, clockwise.
    pub degrees: f32,
}

impl TimerPage {
    /// The sync switch knob's travel: jumps on first sight, then slides.
    pub(super) fn knob_offset(&self, on: bool, now: f64) -> f32 {
        let mut s = self.strip.borrow_mut();
        match s.sync {
            None => s.knob.set(if on { 12.0 } else { 0.0 }),
            Some(was) if was != on => s.knob.to(now, if on { 12.0 } else { 0.0 }, KNOB_SLIDE),
            Some(_) => {}
        }
        s.sync = Some(on);
        s.knob.value(now) as f32
    }

    /// Samples the whole page at `now` for the Slint painter.
    #[allow(
        clippy::too_many_lines,
        reason = "one field per line of the sampled look"
    )]
    pub(crate) fn look(&self, now: f64) -> Look {
        let snapshot = self.countdown.borrow().snapshot(false);
        let state = self.noise.state();
        self.follow_selection(now);
        let level = if state.muted {
            0.0
        } else {
            state.volume.clamp(0.0, 1.0)
        };
        let fill = self.fill_level(f64::from(level), now) as f32;
        let knob = self.knob_offset(state.sync_with_timer, now);
        let selection = {
            let s = self.strip.borrow();
            (
                s.selection_x.value(now) as f32,
                s.selection_alpha.value(now) as f32,
                s.selection_height.value(now) as f32,
            )
        };
        let c = self.controls.borrow();
        let w = self.well.borrow();
        let entry = self.entry.borrow();
        let press = |hover: Motion, pressed: Option<f64>| {
            (hover.value(now) * pressed.map_or(1.0, |t| press_scale(now - t))) as f32
        };
        let triple = |l: SwapLook| (l.alpha as f32, l.dy as f32, l.scale as f32);
        let (editor_text, selected) = entry.as_ref().map_or((w.leaving_text.clone(), false), |e| {
            (e.text().to_owned(), e.is_selected())
        });
        let blink_on = (((now - w.last_key) / CARET_BLINK_MS) as u64).is_multiple_of(2);
        let shown = w
            .progress
            .filter(|p| !p.done(now))
            .map_or(snapshot.progress, |p| p.value(now));
        Look {
            running: snapshot.is_running,
            reset_scale: press(c.reset_scale, c.reset_pressed),
            start_scale: press(c.start_scale, c.start_pressed),
            speaker_scale: (c.speaker_scale.value(now)
                * c.speaker_pressed.map_or(1.0, |t| speaker_press(now - t)))
                as f32,
            stepper_alpha: c.stepper.value(now) as f32,
            plus_glow: c.plus_glow.at(now),
            minus_glow: c.minus_glow.at(now),
            digits_text: snapshot.display_text,
            digits: swap_digits(w.swap, now).map(triple),
            editor: swap_editor(w.swap, now).map(triple),
            editor_text,
            selected,
            caret: entry.is_some() && !selected && blink_on,
            shake: w.shake.map_or(0.0, |t| shake_offset(now - t)) as f32,
            progress: shown.clamp(0.0, 1.0) as f32,
            chip_fade: std::array::from_fn(|i| c.chip_hover[i].value(now) as f32),
            chip_scale: std::array::from_fn(|i| c.chip_scale[i].value(now) as f32),
            playing: state.playing_kind,
            selection,
            muted: state.muted,
            fill,
            sync_on: state.sync_with_timer,
            knob,
            bar: self.strip.borrow().bar.value(now) as f32,
        }
    }

    /// The completion overlay on a pill of `size` DIPs at `now`; `None` without one.
    pub(crate) fn completion_look(&self, now: f64, size: (f32, f32)) -> Option<CompletionLook> {
        let overlay = self.completion.get()?;
        let look = overlay.overlay(now);
        let button = |part: Part, button: Button| {
            let p = overlay.part(part, now);
            let (swing, degrees) = overlay.button(button, now);
            let (x, y) = button_center(button, size);
            ButtonLook {
                center: (x, y + p.dy),
                alpha: p.alpha,
                scale: p.scale * swing,
                degrees,
            }
        };
        let text = overlay.part(Part::Text, now);
        Some(CompletionLook {
            alpha: look.alpha,
            dy: look.dy,
            surface: overlay.surface(now),
            pill_scale: self.pill_hover.get().value(now) as f32,
            text: (text.alpha, text.dy, text.scale),
            restart: button(Part::Restart, Button::Restart),
            dismiss: button(Part::Dismiss, Button::Dismiss),
        })
    }

    /// Whether the overlay has anything still moving besides its endless flash.
    pub(crate) fn completion_busy(&self, now: f64) -> bool {
        self.completion.get().is_some_and(|o| o.busy(now)) || !self.pill_hover.get().done(now)
    }

    /// Whether the editor holds the keyboard.
    pub(crate) fn is_editing(&self) -> bool {
        self.entry.borrow().is_some()
    }

    /// A press on a step button: one step now, then repeats while held. Ignored while the countdown runs.
    pub(crate) fn step_press(&self, longer: bool) {
        if self.countdown.borrow().snapshot(false).is_running {
            return;
        }
        let action = if longer {
            TimerAction::Longer
        } else {
            TimerAction::Shorter
        };
        self.flash_step(action);
        self.step(action);
        self.hold.direction.set(action.direction());
        self.hold.repeat.set(Some(Repeat::new(now_ms())));
    }

    /// The step button was released: the repeat stops.
    pub(crate) fn step_release(&self) {
        self.hold.repeat.set(None);
    }

    /// Whether `(x, y)` (DIPs from the notch's top-left) is on the noise volume slider.
    pub(crate) fn on_volume(x: f32, y: f32) -> bool {
        in_volume(x, y)
    }

    /// Which step button is at `(x, y)`: `Some(true)` for longer, `Some(false)` for shorter.
    pub(crate) fn step_at(x: f32, y: f32) -> Option<bool> {
        match countdown_hit(x, y) {
            Some(TimerAction::Longer) => Some(true),
            Some(TimerAction::Shorter) => Some(false),
            _ => None,
        }
    }

    /// The volume slider is pressed (`true`) or released (`false`); while pressed the fill follows the pointer.
    pub(crate) fn volume_drag(&self, active: bool) {
        self.dragging_volume.set(active);
    }

    /// The slider's pointer is at page x `x`.
    pub(crate) fn volume_to(&self, x: f32) {
        let ratio = ratio_on_track(x, VOLUME_LEFT, VOLUME_WIDTH);
        if (self.noise.state().volume - ratio).abs() > 0.001 {
            self.noise.set_volume(ratio);
        }
    }
}

/// Speaker press: down to 0.88 in 80 ms, back in 180 ms (C# `AnimateScale(scale, 0.88, 80)` then `1 | 1.12, 180`).
fn speaker_press(elapsed: f64) -> f64 {
    if elapsed < 80.0 {
        1.0 - 0.12 * (elapsed / 80.0)
    } else {
        (0.88 + 0.12 * ((elapsed - 80.0) / 180.0)).min(1.0)
    }
}
