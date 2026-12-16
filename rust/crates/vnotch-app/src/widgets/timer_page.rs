//! The Timer page: clock, month calendar, countdown, white-noise pills and the volume row, plus the
//! countdown-complete overlay drawn on the collapsed pill.
//!
//! Layout measured from the C# build (`docs/reference/cs-page-timer.png`); colours and motion from the
//! C# `CountdownView`, `CountdownPresenter`, `WhiteNoiseStrip` and `MainWindow.Timer`. Coordinates are
//! DIPs from the notch's top-left corner. The countdown advances from [`TimerPage::tick`], which the
//! notch calls even while collapsed, so completion sounds and the overlay happen on time.

mod look;

pub(crate) use look::{ButtonLook, CompletionLook, Look, NOISE_KEYS};

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use vnotch_core::power::countdown::{
    CountdownEngine, CountdownSnapshot, parse_custom_duration_ticks,
};
#[cfg(windows)]
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONEXCLAMATION;

use super::completion_motion::{Button, Exit, Overlay, Part, button_at, button_center};
use super::input::{Key, KeyboardRequest, ratio_on_track};
use super::text_entry::{EntryEvent, TextEntry};
use super::timer_motion::{
    BORDER_EDITING, BORDER_ERROR, BORDER_FLASH, BORDER_IDLE, DIGITS_REST, Repeat, SWAP_MS,
    SwapLook, Tint, press_scale, shake_offset, swap_in, swap_out,
};
use super::timer_paint::PillShape;
use crate::easing::{Anim, Ease, Motion, TRAY_OUT, now_ms};
use crate::flow::FlowText;
use crate::log;
use crate::ticks::now_ticks;

const RESET_CENTER: (f32, f32) = (53.0, 265.0);
const START_CENTER: (f32, f32) = (103.6, 265.0);
const WELL_LEFT: f32 = 139.3;
const WELL_TOP: f32 = 242.0;
const WELL_WIDTH: f32 = 383.5;
const WELL_HEIGHT: f32 = 46.0;
const STEPPER: (f32, f32, f32, f32) = (532.6, 242.0, 34.3, 46.0);

const NOISE_Y: f32 = 315.0;
const NOISE_PILL: (f32, f32) = (66.0, 26.0);
const NOISE_PITCH: f32 = 70.0;
const NOISE_FIRST_X: f32 = 54.4;
const VOLUME_Y: f32 = 349.0;
const VOLUME_LEFT: f32 = 62.0;
const VOLUME_WIDTH: f32 = 389.0;
const SYNC_LEFT: f32 = 465.9;

const NOISES: [&str; 8] = [
    "whitenoise.white",
    "whitenoise.pink",
    "whitenoise.brown",
    "whitenoise.fan",
    "whitenoise.rain",
    "whitenoise.ocean",
    "whitenoise.wind",
    "whitenoise.brook",
];

/// Speaker hover in and out (C# `AnimateScale(scale, 1.12 | 1, 140)`).
const SPEAKER_HOVER: Anim = Anim::new(0.0, 1.0, 140.0, Ease::QuadOut);
const HOVER_SCALE: Anim = Anim::new(0.0, 1.0, 150.0, Ease::QuadOut);
/// Noise chip hover: the highlight fades and the label scales together (C# `WhiteNoiseStrip`).
const CHIP_FADE: Anim = Anim::new(0.0, 1.0, 180.0, Ease::QuadOut);
/// Hovering the completion pill (C# `AnimateCountdownCompleteHover`).
const PILL_HOVER_IN: Anim = Anim::new(0.0, 1.0, 160.0, Ease::QuadOut);
const PILL_HOVER_OUT: Anim = Anim::new(0.0, 1.0, 220.0, Ease::ExpOut(6.0));
const PILL_HOVER_SCALE: f64 = 1.004;
const QUAD_200: Anim = Anim::new(0.0, 1.0, 200.0, Ease::QuadOut);
const PROGRESS_MOVE: Anim = Anim::new(0.0, 1.0, 340.0, Ease::ExpOut(6.0));
const CHIP_SLIDE: Anim = Anim::new(0.0, 1.0, 280.0, TRAY_OUT);
const KNOB_SLIDE: Anim = Anim::new(0.0, 1.0, 180.0, Ease::CubicOut);
const FILL_SLIDE: Anim = Anim::new(0.0, 1.0, 160.0, Ease::CubicOut);
/// Volume bar thickness while hovered or dragged (C# `AnimateVolumeBarHover`: 1.5x in 200 ms, back in 160 ms).
const BAR_IN: Anim = Anim::new(0.0, 1.0, 200.0, Ease::CubicOut);
const BAR_OUT: Anim = Anim::new(0.0, 1.0, 160.0, Ease::CubicOut);
const BAR_HOVER: f64 = 1.5;
/// Caret blink half-period (Windows default).
const CARET_BLINK_MS: f64 = 530.0;
/// Step highlight opacity while hovered, and at the peak of a press flash.
const STEP_GLOW: u8 = 20;
const STEP_FLASH: u8 = 51;

/// What a click on the countdown panel does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimerAction {
    /// Back to the full duration, stopped.
    Reset,
    /// Start, pause or resume.
    Toggle,
    /// One step longer.
    Longer,
    /// One step shorter.
    Shorter,
}

impl TimerAction {
    const fn direction(self) -> i32 {
        match self {
            Self::Longer => 1,
            Self::Shorter => -1,
            Self::Reset | Self::Toggle => 0,
        }
    }
}

/// What a click on the collapsed pill did to the completion overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionClick {
    /// No overlay is showing; the pill behaves as usual.
    Inactive,
    /// The overlay took the click without acting (it blocks the pill while visible).
    Swallowed,
    /// The countdown restarted: open the notch on the Timer page.
    Restart,
    /// The overlay is leaving; the notch stays collapsed.
    Dismissed,
}

/// Hover and press motion of the panel's buttons and the noise chips.
struct Controls {
    hovered: Option<TimerAction>,
    chip: Option<usize>,
    chip_hover: [Motion; NOISES.len()],
    chip_scale: [Motion; NOISES.len()],
    reset_scale: Motion,
    start_scale: Motion,
    /// The mute speaker: hover 1.12 in 140 ms (C# `WhiteNoiseStrip` control button), a press dips to 0.88.
    speaker_scale: Motion,
    speaker_pressed: Option<f64>,
    reset_pressed: Option<f64>,
    start_pressed: Option<f64>,
    plus_glow: Tint,
    minus_glow: Tint,
    stepper: Motion,
    start_touched: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            hovered: None,
            chip: None,
            chip_hover: [Motion::at(0.0); NOISES.len()],
            chip_scale: [Motion::at(1.0); NOISES.len()],
            reset_scale: Motion::at(1.0),
            start_scale: Motion::at(1.0),
            speaker_scale: Motion::at(1.0),
            speaker_pressed: None,
            reset_pressed: None,
            start_pressed: None,
            plus_glow: Tint::rest([0, 255, 255, 255]),
            minus_glow: Tint::rest([0, 255, 255, 255]),
            stepper: Motion::at(1.0),
            start_touched: false,
        }
    }
}

impl Controls {
    fn apply_chip_hover(&mut self, index: usize, on: bool, now: f64) {
        self.chip_hover[index].to(now, f64::from(u8::from(on)), CHIP_FADE);
        self.chip_scale[index].to(now, if on { 1.03 } else { 1.0 }, CHIP_FADE);
    }

    /// C# `TimerControlButton_MouseEnter/Leave` (scale 1.045) and `CountdownStepBtn_MouseEnter` /
    /// `CountdownBtn_MouseLeave` (step glow 0.08 in 120 ms, out in 200 ms).
    fn apply_hover(&mut self, action: TimerAction, on: bool, now: f64) {
        let scale = if on { 1.045 } else { 1.0 };
        match action {
            TimerAction::Reset => self.reset_scale.to(now, scale, HOVER_SCALE),
            TimerAction::Toggle => self.start_scale.to(now, scale, HOVER_SCALE),
            TimerAction::Longer | TimerAction::Shorter => {
                let glow = if action == TimerAction::Longer {
                    &mut self.plus_glow
                } else {
                    &mut self.minus_glow
                };
                let (alpha, ms) = if on { (STEP_GLOW, 120.0) } else { (0, 200.0) };
                glow.to(
                    now,
                    [alpha, 255, 255, 255],
                    Anim::new(0.0, 1.0, ms, Ease::QuadOut),
                );
            }
        }
    }
}

/// The countdown well's colours and motion.
struct WellMotion {
    border: Tint,
    digits: Tint,
    track: Motion,
    progress: Option<Motion>,
    edge: Motion,
    shake: Option<f64>,
    /// The last swap between digits and editor: when, and whether toward the editor.
    swap: Option<(f64, bool)>,
    /// Text the editor showed as it left.
    leaving_text: String,
    last_key: f64,
}

impl Default for WellMotion {
    fn default() -> Self {
        Self {
            border: Tint::rest(BORDER_IDLE),
            digits: Tint::rest(DIGITS_REST),
            track: Motion::at(1.0),
            progress: None,
            edge: Motion::at(0.0),
            shake: None,
            swap: None,
            leaving_text: String::new(),
            last_key: 0.0,
        }
    }
}

/// The noise strip's selection indicator, sync knob and volume fill.
struct StripMotion {
    selection_x: Motion,
    selection_alpha: Motion,
    selection_height: Motion,
    selected: Option<usize>,
    knob: Motion,
    sync: Option<bool>,
    fill: Motion,
    bar: Motion,
}

impl Default for StripMotion {
    fn default() -> Self {
        Self {
            selection_x: Motion::at(0.0),
            selection_alpha: Motion::at(0.0),
            selection_height: Motion::at(1.0),
            selected: None,
            knob: Motion::at(0.0),
            sync: None,
            fill: Motion::at(-1.0),
            bar: Motion::at(1.0),
        }
    }
}

/// A press held on a step button: steps repeat while it lasts (C# `StartCountdownRepeat`).
#[derive(Default)]
struct Hold {
    direction: Cell<i32>,
    repeat: Cell<Option<Repeat>>,
}

/// Timer page state: the countdown, the noise player, the custom-time editor, the completion overlay
/// and the panel's motion.
pub struct TimerPage {
    noise: crate::noise::NoisePlayer,
    countdown: RefCell<CountdownEngine>,
    entry: RefCell<Option<TextEntry>>,
    completion: Cell<Option<Overlay>>,
    pill: Cell<PillShape>,
    /// Scale of the completion overlay while the pointer is over the pill.
    pill_hover: Cell<Motion>,
    controls: RefCell<Controls>,
    well: RefCell<WellMotion>,
    strip: RefCell<StripMotion>,
    hold: Rc<Hold>,
    dragging_volume: Rc<Cell<bool>>,
    /// The calendar's month title, rolling to its new text.
    month_flow: FlowText,
    /// The countdown digits, rolling to their new text.
    digits_flow: FlowText,
    keyboard: Cell<Option<KeyboardRequest>>,
    collapse: Cell<bool>,
}

impl Default for TimerPage {
    fn default() -> Self {
        Self::new()
    }
}

/// The control under `(x, y)` (DIPs from the notch's top-left) in the countdown panel, if any.
fn countdown_hit(x: f32, y: f32) -> Option<TimerAction> {
    let within = |c: (f32, f32), r: f32| (x - c.0).hypot(y - c.1) <= r;
    let in_stepper = (STEPPER.0..=STEPPER.0 + STEPPER.2).contains(&x);
    let middle = STEPPER.1 + STEPPER.3 / 2.0;
    if within(RESET_CENTER, 20.0) {
        Some(TimerAction::Reset)
    } else if within(START_CENTER, 23.0) {
        Some(TimerAction::Toggle)
    } else if in_stepper && (STEPPER.1..=middle).contains(&y) {
        Some(TimerAction::Longer)
    } else if in_stepper && (middle..=STEPPER.1 + STEPPER.3).contains(&y) {
        Some(TimerAction::Shorter)
    } else {
        None
    }
}

fn noise_center(index: usize) -> f32 {
    NOISE_FIRST_X + NOISE_PITCH * index as f32
}

/// The noise pill under `(x, y)`, if any.
fn noise_at(x: f32, y: f32) -> Option<usize> {
    (0..NOISES.len()).find(|&i| {
        (x - noise_center(i)).abs() <= NOISE_PILL.0 / 2.0
            && (y - NOISE_Y).abs() <= NOISE_PILL.1 / 2.0
    })
}

fn in_display(x: f32, y: f32) -> bool {
    (WELL_LEFT..=WELL_LEFT + WELL_WIDTH).contains(&x)
        && (WELL_TOP..=WELL_TOP + WELL_HEIGHT).contains(&y)
}

fn in_speaker(x: f32, y: f32) -> bool {
    (26.6..=48.6).contains(&x) && (VOLUME_Y - 11.0..=VOLUME_Y + 11.0).contains(&y)
}

fn in_sync(x: f32, y: f32) -> bool {
    (SYNC_LEFT..=582.0).contains(&x) && (VOLUME_Y - 12.0..=VOLUME_Y + 12.0).contains(&y)
}

fn in_volume(x: f32, y: f32) -> bool {
    (VOLUME_LEFT - 4.0..=VOLUME_LEFT + VOLUME_WIDTH + 4.0).contains(&x)
        && (VOLUME_Y - 13.0..=VOLUME_Y + 13.0).contains(&y)
}

fn swap_digits(swap: Option<(f64, bool)>, now: f64) -> Option<SwapLook> {
    match swap {
        None => Some(SwapLook {
            alpha: 1.0,
            dy: 0.0,
            scale: 1.0,
        }),
        Some((start, true)) => {
            Some(swap_out(start, now, (-11.0, 0.94))).filter(|l| l.alpha > 0.001)
        }
        Some((start, false)) => Some(swap_in(start, now, (-11.0, 0.94))),
    }
}

fn swap_editor(swap: Option<(f64, bool)>, now: f64) -> Option<SwapLook> {
    match swap {
        None => None,
        Some((start, true)) => Some(swap_in(start, now, (12.0, 0.97))),
        Some((start, false)) => {
            Some(swap_out(start, now, (12.0, 0.97))).filter(|l| l.alpha > 0.001)
        }
    }
}

impl TimerPage {
    /// Creates the page with the default 25-minute countdown, stopped, and opens the noise session.
    #[must_use]
    pub fn new() -> Self {
        Self {
            noise: crate::noise::NoisePlayer::new(),
            countdown: RefCell::new(CountdownEngine::new()),
            entry: RefCell::new(None),
            completion: Cell::new(None),
            pill: Cell::new(PillShape {
                radius: 12.0,
                island: false,
            }),
            pill_hover: Cell::new(Motion::at(1.0)),
            controls: RefCell::default(),
            well: RefCell::default(),
            strip: RefCell::default(),
            hold: Rc::default(),
            dragging_volume: Rc::new(Cell::new(false)),
            month_flow: FlowText::default(),
            digits_flow: FlowText::default(),
            keyboard: Cell::new(None),
            collapse: Cell::new(false),
        }
    }

    /// The pointer is over `(x, y)` (DIPs from the notch's top-left) on the Timer page; returns
    /// whether a hovered control changed.
    pub fn hover(&self, x: f32, y: f32) -> bool {
        let bar = self.hover_bar(in_volume(x, y));
        let speaker = self.hover_speaker(in_speaker(x, y));
        self.set_hover(countdown_hit(x, y), noise_at(x, y)) || bar || speaker
    }

    /// Eases the speaker toward its hovered or rest scale; returns whether it moved.
    fn hover_speaker(&self, over: bool) -> bool {
        let target = if over { 1.12 } else { 1.0 };
        let mut c = self.controls.borrow_mut();
        if (c.speaker_scale.target() - target).abs() < 1e-9 {
            return false;
        }
        c.speaker_scale.to(now_ms(), target, SPEAKER_HOVER);
        true
    }

    /// Eases the volume bar's thickness toward its hovered (or dragged) or rest value; returns whether it moved.
    fn hover_bar(&self, over: bool) -> bool {
        let target = if over || self.dragging_volume.get() { BAR_HOVER } else { 1.0 };
        let mut s = self.strip.borrow_mut();
        if (s.bar.target() - target).abs() < 1e-9 {
            return false;
        }
        let timing = if target > 1.0 { BAR_IN } else { BAR_OUT };
        s.bar.to(now_ms(), target, timing);
        true
    }

    /// The pointer left the page; returns whether a hover was cleared.
    pub fn leave(&self) -> bool {
        let page = self.set_hover(None, None) | self.hover_bar(false) | self.hover_speaker(false);
        let scaled = self.hover_pill_scale(false);
        self.hover_completion_button(None) || page || scaled
    }

    /// The pointer is over `(x, y)` on the collapsed pill; returns whether the hovered completion
    /// button changed.
    pub fn hover_completion(&self, x: f32, y: f32, size: (f32, f32)) -> bool {
        let over = self.completion.get().is_some_and(|o| !o.leaving());
        let scaled = self.hover_pill_scale(over);
        self.hover_completion_button(button_at(x, y, size)) || scaled
    }

    /// Eases the overlay's hover scale toward its hovered or rest value; returns whether it moved.
    fn hover_pill_scale(&self, hovered: bool) -> bool {
        let target = if hovered { PILL_HOVER_SCALE } else { 1.0 };
        let mut motion = self.pill_hover.get();
        if (motion.target() - target).abs() < 1e-9 {
            return false;
        }
        let timing = if hovered {
            PILL_HOVER_IN
        } else {
            PILL_HOVER_OUT
        };
        motion.to(now_ms(), target, timing);
        self.pill_hover.set(motion);
        true
    }

    fn hover_completion_button(&self, button: Option<Button>) -> bool {
        let Some(mut overlay) = self.completion.get() else {
            return false;
        };
        if overlay.hovered() == button {
            return false;
        }
        overlay.hover(button, now_ms());
        self.completion.set(Some(overlay));
        true
    }

    /// The mouse went down on the collapsed pill; returns whether a completion button was pressed.
    pub fn press_completion(&self, x: f32, y: f32, size: (f32, f32)) -> bool {
        let Some(mut overlay) = self.completion.get() else {
            return false;
        };
        let Some(button) = button_at(x, y, size).filter(|_| !overlay.leaving()) else {
            return false;
        };
        overlay.press(button, now_ms());
        self.completion.set(Some(overlay));
        true
    }

    fn set_hover(&self, hit: Option<TimerAction>, chip: Option<usize>) -> bool {
        let mut c = self.controls.borrow_mut();
        if c.hovered == hit && c.chip == chip {
            return false;
        }
        let now = now_ms();
        let before = std::mem::replace(&mut c.hovered, hit);
        let chip_before = std::mem::replace(&mut c.chip, chip);
        if chip_before != chip {
            if let Some(index) = chip_before {
                c.apply_chip_hover(index, false, now);
            }
            if let Some(index) = chip {
                c.apply_chip_hover(index, true, now);
            }
        }
        if before != hit {
            if let Some(action) = before {
                c.apply_hover(action, false, now);
            }
            if let Some(action) = hit {
                c.apply_hover(action, true, now);
            }
        }
        true
    }

    /// Puts the countdown into the state the snapshot tool asks for: `running`, `edit` (the custom-time
    /// editor) or `complete` (the completion overlay, settled). Any other value leaves it stopped.
    pub fn prepare_snapshot(&self, state: Option<&str>) {
        match state {
            Some("running") => {
                let now = now_ticks();
                self.countdown.borrow_mut().start(now);
                self.controls.borrow_mut().start_touched = true;
            }
            Some("edit") => {
                self.begin_edit();
                self.well.borrow_mut().swap = Some((now_ms() - SWAP_MS, true));
            }
            Some("complete") => self.completion.set(Some(Overlay::new(now_ms() - 2_000.0))),
            _ => {}
        }
    }

    /// Advances the countdown to `now` (ticks), repeats a held step, refreshes the noise state and
    /// retires a completion overlay that has left. Called by the notch's timer.
    pub fn tick(&self, now: i64) {
        self.advance(now);
        self.noise.refresh();
        self.repeat_held_step();
        if self.completion.get().is_some_and(|o| o.finished(now_ms())) {
            self.completion.set(None);
        }
    }

    fn repeat_held_step(&self) {
        let Some(mut repeat) = self.hold.repeat.get() else {
            return;
        };
        let due = repeat.due(now_ms());
        self.hold.repeat.set(Some(repeat));
        let action = if self.hold.direction.get() > 0 {
            TimerAction::Longer
        } else {
            TimerAction::Shorter
        };
        for _ in 0..due {
            if self.countdown.borrow().snapshot(false).is_running {
                self.hold.repeat.set(None);
                return;
            }
            self.apply_step(action);
        }
    }

    fn advance(&self, now: i64) -> CountdownSnapshot {
        let snapshot = self.countdown.borrow_mut().advance(now);
        if snapshot.completed_edge {
            self.on_completed();
        }
        snapshot
    }

    /// The countdown reached zero: fade the noise if it syncs with the timer, play the exclamation
    /// sound, collapse the notch and show the completion overlay on the pill.
    fn on_completed(&self) {
        self.noise.timer_completed();
        self.set_start_visual();
        if self.entry.borrow().is_some() {
            self.finish_edit();
        }
        self.completion.set(Some(Overlay::new(now_ms())));
        self.collapse.set(true);
        // SAFETY: MessageBeep takes only a sound id; it has no other preconditions.
        #[cfg(windows)]
        unsafe {
            MessageBeep(MB_ICONEXCLAMATION);
        }
        log::info("TIMER", "countdown completed");
    }

    /// Whether the page asked the notch to collapse since the last call (the countdown completed).
    #[must_use]
    pub fn take_collapse(&self) -> bool {
        self.collapse.replace(false)
    }

    /// Whether the completion overlay is on the pill, including its exit (C#
    /// `IsCountdownCompletionVisualActive`): the pill then ignores clicks and hover, and banners wait.
    #[must_use]
    pub fn completion_visual_active(&self) -> bool {
        self.completion.get().is_some_and(|o| !o.finished(now_ms()))
    }

    /// Whether a countdown is running (C# `_isCountdownRunning`), which keeps the notch from idling away.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.countdown.borrow().snapshot(false).is_running
    }

    /// The countdown's text (`24:59`) while it runs, for the folded pill's timer row; `None` when it is stopped.
    #[must_use]
    pub fn running_text(&self) -> Option<String> {
        let snapshot = self.countdown.borrow().snapshot(false);
        snapshot.is_running.then_some(snapshot.display_text)
    }

    /// Removes the completion overlay at once (C# `DismissCountdownCompletion`, used when the notch is
    /// opened another way).
    pub fn dismiss_completion(&self) {
        if self.completion.get().is_some_and(|o| !o.leaving()) {
            self.completion.set(None);
            self.hover_pill_scale(false);
            self.countdown.borrow_mut().reset(now_ticks());
        }
    }

    /// Whether any of the page's own motion is running and needs frames.
    #[must_use]
    pub fn animating(&self) -> bool {
        let now = now_ms();
        let completion = self.completion.get().is_some_and(|o| o.busy(now));
        completion
            || !self.pill_hover.get().done(now)
            || self.controls_busy(now)
            || self.well_busy(now)
            || self.strip_busy(now)
    }

    fn controls_busy(&self, now: f64) -> bool {
        let c = self.controls.borrow();
        let pressed = |at: Option<f64>| at.is_some_and(|t| now - t < 330.0);
        !c.reset_scale.done(now)
            || !c.start_scale.done(now)
            || !c.speaker_scale.done(now)
            || pressed(c.speaker_pressed)
            || pressed(c.reset_pressed)
            || pressed(c.start_pressed)
            || c.plus_glow.busy(now)
            || c.minus_glow.busy(now)
            || !c.stepper.done(now)
            || c.chip_hover.iter().any(|m| !m.done(now))
            || c.chip_scale.iter().any(|m| !m.done(now))
    }

    fn well_busy(&self, now: f64) -> bool {
        let w = self.well.borrow();
        w.border.busy(now)
            || w.digits.busy(now)
            || !w.track.done(now)
            || w.progress.is_some_and(|p| !p.done(now))
            || !w.edge.done(now)
            || w.shake.is_some_and(|t| now - t < 380.0)
            || w.swap.is_some_and(|(t, _)| now - t < SWAP_MS)
            || self.entry.borrow().is_some()
    }

    fn strip_busy(&self, now: f64) -> bool {
        let s = self.strip.borrow();
        [
            s.selection_x,
            s.selection_alpha,
            s.selection_height,
            s.knob,
            s.fill,
            s.bar,
        ]
        .iter()
        .any(|a| !a.done(now))
    }
}

impl TimerPage {
    fn follow_selection(&self, now: f64) {
        let playing = usize::try_from(self.noise.state().playing_kind)
            .ok()
            .filter(|&i| i < NOISES.len());
        let mut s = self.strip.borrow_mut();
        if s.selected == playing {
            return;
        }
        let first_show = s.selection_alpha.value(now) <= 0.02;
        if let Some(i) = playing {
            let x = f64::from(noise_center(i));
            if first_show {
                s.selection_x.set(x);
                s.selection_height.run(now, (0.88, 1.0), CHIP_SLIDE);
            } else {
                s.selection_x.to(now, x, CHIP_SLIDE);
            }
            s.selection_alpha
                .to(now, 1.0, Anim::new(0.0, 1.0, 180.0, Ease::CubicOut));
        } else {
            s.selection_alpha
                .to(now, 0.0, Anim::new(0.0, 1.0, 170.0, Ease::CubicOut));
            s.selection_height
                .to(now, 0.88, Anim::new(0.0, 1.0, 170.0, TRAY_OUT));
        }
        s.selected = playing;
    }

    /// The volume fill eases to a new level in 160 ms, except while the slider is dragged.
    fn fill_level(&self, level: f64, now: f64) -> f64 {
        let mut s = self.strip.borrow_mut();
        if s.fill.target() < 0.0 || self.dragging_volume.get() {
            s.fill.set(level);
        } else if (s.fill.target() - level).abs() > 1e-4 {
            s.fill.to(now, level, FILL_SLIDE);
        }
        s.fill.value(now)
    }
}

impl TimerPage {
    /// Handles a click (a press released without a drag). Returns whether the page used it.
    #[must_use]
    pub fn click(&self, x: f32, y: f32) -> bool {
        if self.entry.borrow().is_some() {
            if in_display(x, y) {
                return true;
            }
            if countdown_hit(x, y) == Some(TimerAction::Reset) {
                self.finish_edit();
            } else {
                self.commit(false);
            }
        }
        self.click_controls(x, y)
    }

    fn click_controls(&self, x: f32, y: f32) -> bool {
        if let Some(action) = countdown_hit(x, y) {
            self.countdown_action(action);
            return true;
        }
        if in_display(x, y) {
            self.begin_edit();
            return true;
        }
        if let Some(index) = noise_at(x, y) {
            self.noise.toggle(index);
            let playing = self.noise.state().playing_kind == index as i32;
            log::info("NOISE", &format!("{} playing={playing}", NOISES[index]));
            return true;
        }
        self.click_volume_row(x, y)
    }

    fn click_volume_row(&self, x: f32, y: f32) -> bool {
        if in_speaker(x, y) {
            self.controls.borrow_mut().speaker_pressed = Some(now_ms());
            let muted = self.noise.state().muted;
            self.noise.set_muted(!muted);
            log::info("NOISE", &format!("muted={}", !muted));
            return true;
        }
        if in_sync(x, y) {
            let sync = self.noise.state().sync_with_timer;
            self.noise.set_sync_with_timer(!sync);
            log::info("NOISE", &format!("sync_with_timer={}", !sync));
            return true;
        }
        false
    }

    fn countdown_action(&self, action: TimerAction) {
        let now = now_ticks();
        let state = self.advance(now);
        match action {
            TimerAction::Reset => {
                self.press(action);
                self.countdown.borrow_mut().reset(now);
                self.set_start_visual();
                self.animate_progress();
                self.flash_border();
            }
            TimerAction::Toggle => {
                self.press(action);
                let mut engine = self.countdown.borrow_mut();
                if state.is_running {
                    engine.pause(now);
                } else if state.remaining_ticks <= 0
                    || state.remaining_ticks == state.duration_ticks
                {
                    engine.start(now);
                } else {
                    engine.resume(now);
                }
                drop(engine);
                self.set_start_visual();
            }
            TimerAction::Longer | TimerAction::Shorter => {}
        }
        let after = self.countdown.borrow().snapshot(false);
        log::info(
            "TIMER",
            &format!(
                "{action:?} -> {} running={}",
                after.display_text, after.is_running
            ),
        );
    }

    /// One step of the duration, when stopped (C# `ApplyCountdownStep`).
    fn step(&self, action: TimerAction) {
        if self.entry.borrow().is_some() {
            self.commit(false);
        }
        self.apply_step(action);
    }

    fn apply_step(&self, action: TimerAction) {
        let (_, changed) = self
            .countdown
            .borrow_mut()
            .adjust_duration(action.direction(), now_ticks());
        if changed {
            self.animate_progress();
            self.flash_border();
        }
    }

    /// The start button's look and the step capsule follow the running state (C# `SetStartVisual`).
    fn set_start_visual(&self) {
        let running = self.countdown.borrow().snapshot(false).is_running;
        if running {
            self.hold.repeat.set(None);
        }
        let mut c = self.controls.borrow_mut();
        c.start_touched = true;
        c.stepper
            .to(now_ms(), if running { 0.4 } else { 1.0 }, QUAD_200);
    }

    fn press(&self, action: TimerAction) {
        let mut c = self.controls.borrow_mut();
        match action {
            TimerAction::Reset => c.reset_pressed = Some(now_ms()),
            TimerAction::Toggle => c.start_pressed = Some(now_ms()),
            TimerAction::Longer | TimerAction::Shorter => {}
        }
    }

    fn flash_step(&self, action: TimerAction) {
        let now = now_ms();
        let mut c = self.controls.borrow_mut();
        let glow = if action == TimerAction::Longer {
            &mut c.plus_glow
        } else {
            &mut c.minus_glow
        };
        glow.flash(
            now,
            (
                [STEP_FLASH, 255, 255, 255],
                Anim::new(0.0, 1.0, 80.0, Ease::QuadOut),
            ),
            (
                [STEP_GLOW, 255, 255, 255],
                Anim::new(0.0, 1.0, 260.0, Ease::QuadOut),
            ),
        );
    }

    fn animate_progress(&self) {
        let now = now_ms();
        let progress = self.countdown.borrow().snapshot(false).progress;
        let mut w = self.well.borrow_mut();
        let current = w.progress.map_or(progress, |p| p.value(now));
        let mut anim = Motion::at(current);
        anim.to(now, progress, PROGRESS_MOVE);
        w.progress = Some(anim);
    }

    fn flash_border(&self) {
        let now = now_ms();
        self.well.borrow_mut().border.flash(
            now,
            (BORDER_FLASH, Anim::new(0.0, 1.0, 70.0, Ease::QuadOut)),
            (BORDER_IDLE, QUAD_200),
        );
    }

    /// Handles a click on the collapsed pill when the completion overlay is visible.
    #[must_use]
    pub fn click_completion(&self, x: f32, y: f32, size: (f32, f32)) -> CompletionClick {
        let Some(mut overlay) = self.completion.get() else {
            return CompletionClick::Inactive;
        };
        let now = now_ms();
        if overlay.finished(now) {
            self.completion.set(None);
            return CompletionClick::Inactive;
        }
        if overlay.leaving() {
            return CompletionClick::Swallowed;
        }
        let Some(button) = button_at(x, y, size) else {
            return CompletionClick::Swallowed;
        };
        self.hover_pill_scale(false);
        overlay.release(button, now);
        let exit = if button == Button::Restart {
            Exit::Restart
        } else {
            Exit::Dismiss
        };
        overlay.leave(now, exit);
        self.completion.set(Some(overlay));
        if button == Button::Restart {
            self.restart_countdown();
            CompletionClick::Restart
        } else {
            self.countdown.borrow_mut().reset(now_ticks());
            log::info("TIMER", "completion dismissed");
            CompletionClick::Dismissed
        }
    }

    fn restart_countdown(&self) {
        let ticks = now_ticks();
        let mut engine = self.countdown.borrow_mut();
        engine.reset(ticks);
        engine.start(ticks);
        drop(engine);
        self.set_start_visual();
        log::info("TIMER", "restarted from completion");
    }

    /// Opens the custom-time editor, pausing a running countdown as the C# app does.
    fn begin_edit(&self) {
        let now = now_ticks();
        let snapshot = self.advance(now);
        let display = {
            let mut engine = self.countdown.borrow_mut();
            if snapshot.is_running {
                engine.pause(now);
            }
            engine.snapshot(false).display_text
        };
        *self.entry.borrow_mut() = Some(TextEntry::selected(&display));
        let now = now_ms();
        let mut w = self.well.borrow_mut();
        w.swap = Some((now, true));
        w.border.to(now, BORDER_EDITING, QUAD_200);
        self.keyboard.set(Some(KeyboardRequest::Acquire));
    }

    /// Applies a key to the editor. Returns whether the editor was open to take it.
    #[must_use]
    pub fn key(&self, key: Key) -> bool {
        let event = {
            let mut entry = self.entry.borrow_mut();
            let Some(entry) = entry.as_mut() else {
                return false;
            };
            entry.key(key)
        };
        match event {
            EntryEvent::Editing => {
                self.well
                    .borrow_mut()
                    .border
                    .to(now_ms(), BORDER_EDITING, QUAD_200);
            }
            EntryEvent::Submit => self.commit(true),
            EntryEvent::Cancel => self.finish_edit(),
        }
        true
    }

    /// The notch lost focus while the editor was open: keep a valid entry, drop anything else.
    pub fn focus_lost(&self) {
        if self.entry.borrow().is_some() {
            self.commit(false);
        }
    }

    /// Applies the typed time if it parses. A rejected Enter keeps the editor open with the text
    /// selected; any other rejected exit closes it without change.
    fn commit(&self, allow_retry: bool) {
        let input = match self.entry.borrow().as_ref() {
            Some(entry) => entry.text().to_owned(),
            None => return,
        };
        if let Some(ticks) = parse_custom_duration_ticks(&input) {
            let snapshot = self
                .countdown
                .borrow_mut()
                .set_custom_duration(ticks, now_ticks());
            log::info(
                "TIMER",
                &format!("custom time {input} -> {}", snapshot.display_text),
            );
            self.finish_edit();
            self.animate_progress();
            self.flash_border();
        } else if allow_retry && !input.trim().is_empty() {
            let now = now_ms();
            let mut w = self.well.borrow_mut();
            w.shake = Some(now);
            w.border.to(now, BORDER_ERROR, QUAD_200);
            *self.entry.borrow_mut() = Some(TextEntry::selected(&input));
        } else {
            self.finish_edit();
        }
    }

    fn finish_edit(&self) {
        *self.entry.borrow_mut() = None;
        let now = now_ms();
        let mut w = self.well.borrow_mut();
        w.swap = Some((now, false));
        w.border.to(now, BORDER_IDLE, QUAD_200);
        self.keyboard.set(Some(KeyboardRequest::Release));
    }
}
