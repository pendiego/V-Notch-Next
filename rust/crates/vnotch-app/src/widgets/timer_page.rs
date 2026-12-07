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
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;
#[cfg(windows)]
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONEXCLAMATION;
#[cfg(not(windows))]
use super::canvas::shim::D2D_RECT_F;

#[cfg(windows)]
use super::Shell;
#[cfg(windows)]
use super::audio_paint::outline;
use super::completion_motion::{Button, Exit, Overlay, Part, button_at, button_center};
use super::input::{Drag, Key, KeyboardRequest, ratio_on_track};
#[cfg(windows)]
use super::shell::{NotchSpace, text};
use super::text_entry::{EntryEvent, TextEntry};
use super::timer_motion::{
    BORDER_EDITING, BORDER_ERROR, BORDER_FLASH, BORDER_IDLE, DIGITS_REST, Repeat, SWAP_MS,
    SwapLook, Tint, press_scale, shake_offset, swap_in, swap_out,
};
use super::timer_paint::{PillShape};
#[cfg(windows)]
use super::timer_paint::{self as paint, Direction, ICON_INK, argb};
#[cfg(windows)]
use crate::calendar::{days_in_month, first_weekday};
use crate::draw::Color;
#[cfg(windows)]
use crate::draw::LocalTime;
#[cfg(windows)]
use crate::draw::{Anchor, Stroke};
#[cfg(windows)]
use crate::draw::{DrawCx, Widget};
use crate::easing::{Anim, Ease, Motion, TRAY_OUT, now_ms};
use crate::flow::{FlowText};
#[cfg(windows)]
use crate::flow::{Place};
use crate::theme;
use crate::ticks::now_ticks;
use crate::{log};
#[cfg(windows)]
use crate::{i18n};

const RED: Color = theme::DANGER;
/// `AccentBrush` (default accent).
/// `AccentBrushStrong`.
const ACCENT_STRONG: Color = Color(0xE4, 0xE6, 0xEB, 255);
/// `AccentForegroundBrush`: text on the accent.
const ACCENT_INK: Color = Color(0x22, 0x25, 0x2D, 255);
const BAR_FILL: Color = theme::CARD;
const BAR_BORDER: Color = theme::HAIRLINE;
const WELL_FILL: Color = theme::FIELD;
const TRACK: Color = Color(255, 255, 255, 0x14);
const STRIP_TRACK: Color = Color(255, 255, 255, 0x22);
const CHIP_IDLE: Color = theme::FIELD;
const CHIP_HOVER: Color = theme::TAB_ACTIVE;
const TOGGLE_OFF: Color = Color(255, 255, 255, 0x2A);
const START_TOP: Color = Color(0xFF, 0xA0, 0x33, 255);
const START_BOTTOM: Color = Color(0xFF, 0x7A, 0x00, 255);
const START_RUNNING: Color = Color(0xE3, 0x56, 0x49, 255);
const SELECTION: Color = Color(0xFF, 0x8C, 0x00, 0x66);
const CARET: Color = Color(0xFF, 0x8C, 0x00, 255);

/// Presenter play and pause paths (Stretch Uniform into 17 × 17).
const PLAY_PATH: &str = "M133,440a35.37,35.37,0,0,1-17.5-4.67c-12-6.8-17.46-20-17.46-41.73V118.4c0-21.74,5.48-34.93,17.46-41.73a35.13,35.13,0,0,1,35.77.45L399.68,225.11a38.19,38.19,0,0,1,0,61.78L151.23,435a35.77,35.77,0,0,1-18.27,5Z";
const PAUSE_PATH: &str =
    "M224,320a16,16,0,0,1-32,0V192a16,16,0,0,1,32,0Zm96,0a16,16,0,0,1-32,0V192a16,16,0,0,1,32,0Z";
/// `WhiteNoiseStrip` speaker and muted speaker.
const SPEAKER_PATH: &str =
    "M3,9 H7 L12,5 V19 L7,15 H3 Z M14.2,8.2 A5,5 0 0 1 14.2,15.8 L13,14.4 A3.2,3.2 0 0 0 13,9.6 Z";
const MUTED_PATH: &str = "M3,9 H7 L12,5 V19 L7,15 H3 Z M14,9.4 L15.4,8 L17.5,10.1 L19.6,8 L21,9.4 L18.9,11.5 L21,13.6 L19.6,15 L17.5,12.9 L15.4,15 L14,13.6 L16.1,11.5 Z";

const GRID_LEFT_CENTER: f32 = 223.5;
const COLUMN_PITCH: f32 = 54.8;
const WEEKDAY_Y: f32 = 64.8;
const FIRST_ROW_Y: f32 = 92.0;
const ROW_PITCH: f32 = 24.3;

const BAR: (f32, f32, f32, f32) = (20.0, 236.5, 560.0, 57.0);
const RESET_CENTER: (f32, f32) = (53.0, 265.0);
const START_CENTER: (f32, f32) = (103.6, 265.0);
const WELL_LEFT: f32 = 139.3;
const WELL_TOP: f32 = 242.0;
const WELL_WIDTH: f32 = 383.5;
const WELL_HEIGHT: f32 = 46.0;
const TIME_CENTER: (f32, f32) = (331.0, 260.0);
const DIGITS_SIZE: f32 = 32.0;
/// The editor's 26-DIP font against the digits' 28, at the digits' measured size.
const EDITOR_SIZE: f32 = 29.7;
const STEPPER: (f32, f32, f32, f32) = (532.6, 242.0, 34.3, 46.0);
const PROGRESS_INSET: f32 = 14.0;
const PROGRESS_TOP: f32 = WELL_TOP + WELL_HEIGHT - 7.0 - 3.0;

const NOISE_Y: f32 = 315.0;
const NOISE_PILL: (f32, f32) = (66.0, 26.0);
const NOISE_PITCH: f32 = 70.0;
const NOISE_FIRST_X: f32 = 54.4;
const VOLUME_Y: f32 = 349.0;
const VOLUME_LEFT: f32 = 62.0;
const VOLUME_WIDTH: f32 = 389.0;
const SYNC_LEFT: f32 = 465.9;
const SYNC_SIZE: (f32, f32) = (28.0, 16.0);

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
/// Caret blink half-period (Windows default).
const CARET_BLINK_MS: f64 = 530.0;
/// Step highlight opacity while hovered, and at the peak of a press flash.
const STEP_GLOW: u8 = 20;
const STEP_FLASH: u8 = 51;

/// What the page draws from: the wall-clock face and the current time.
#[cfg(windows)]
pub(super) struct TimerFrame<'a> {
    pub clock: &'a dyn Widget,
    pub time: &'a LocalTime,
}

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

/// A drag of the noise volume slider; the fill follows the pointer without easing while it lasts.
struct NoiseVolumeDrag {
    dragging: Rc<Cell<bool>>,
}

impl Drag for NoiseVolumeDrag {
    #[cfg(windows)]
    fn update(&mut self, shell: &Shell, x: f32, _y: f32) -> bool {
        let ratio = ratio_on_track(x, VOLUME_LEFT, VOLUME_WIDTH);
        let noise = &shell.timer.noise;
        if (noise.state().volume - ratio).abs() > 0.001 {
            noise.set_volume(ratio);
        }
        true
    }
}

impl Drop for NoiseVolumeDrag {
    fn drop(&mut self) {
        self.dragging.set(false);
    }
}

/// A press on a step button: one step at once, then repeats while held.
struct StepDrag {
    action: TimerAction,
    stepped: bool,
    hold: Rc<Hold>,
}

impl Drag for StepDrag {
    #[cfg(windows)]
    fn update(&mut self, shell: &Shell, _x: f32, _y: f32) -> bool {
        if !std::mem::replace(&mut self.stepped, true) {
            shell.timer.step(self.action);
            self.hold.direction.set(self.action.direction());
            self.hold.repeat.set(Some(Repeat::new(now_ms())));
        }
        true
    }
}

impl Drop for StepDrag {
    fn drop(&mut self) {
        self.hold.repeat.set(None);
    }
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

    /// The collapsed pill's corner shape, for the completion overlay's surface.
    pub fn set_pill_shape(&self, shape: PillShape) {
        self.pill.set(shape);
    }

    /// The pointer is over `(x, y)` (DIPs from the notch's top-left) on the Timer page; returns
    /// whether a hovered control changed.
    pub fn hover(&self, x: f32, y: f32) -> bool {
        self.set_hover(countdown_hit(x, y), noise_at(x, y))
    }

    /// The pointer left the page; returns whether a hover was cleared.
    pub fn leave(&self) -> bool {
        let page = self.set_hover(None, None);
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

    /// Takes the keyboard request the page made since the last call.
    #[must_use]
    pub fn take_keyboard(&self) -> Option<KeyboardRequest> {
        self.keyboard.take()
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
        ]
        .iter()
        .any(|a| !a.done(now))
    }
}

impl TimerPage {
    /// Draws the page.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    #[cfg(windows)]
    pub(super) fn draw(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        frame: &TimerFrame<'_>,
    ) -> Result<()> {
        let now = now_ms();
        let (left, top, width, height) = space.centered((94.6, 128.3), (150.0, 150.0));
        let area = D2D_RECT_F {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        frame.clock.draw(cx, area, frame.time)?;
        draw_calendar(cx, space, frame.time, &self.month_flow)?;
        let snapshot = self.countdown.borrow().snapshot(false);
        self.draw_bar(cx, space, (&snapshot, now))?;
        self.draw_well(cx, space, (&snapshot, now))?;
        self.draw_noises(cx, space, now)?;
        self.draw_volume(cx, space, now)
    }

    /// The control bar, the reset and start buttons and the step capsule.
    #[cfg(windows)]
    fn draw_bar(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        (snapshot, now): (&CountdownSnapshot, f64),
    ) -> Result<()> {
        let r = cx.scale;
        cx.rounded_rect(
            space.rect((BAR.0, BAR.1), (BAR.2, BAR.3)),
            22.0 * r,
            BAR_FILL,
        )?;
        outline(
            cx,
            space.rect((BAR.0 + 0.5, BAR.1 + 0.5), (BAR.2 - 1.0, BAR.3 - 1.0)),
            21.5 * r,
            (r, BAR_BORDER),
        )?;
        let c = self.controls.borrow();
        let scale = |hover: Motion, pressed: Option<f64>| {
            (hover.value(now) * pressed.map_or(1.0, |t| press_scale(now - t))) as f32
        };
        let reset = scale(c.reset_scale, c.reset_pressed);
        draw_reset(cx, space, reset)?;
        let start = scale(c.start_scale, c.start_pressed);
        draw_start(cx, space, (snapshot.is_running, start, c.start_touched))?;
        draw_stepper(cx, space, (&c, now))
    }

    /// The time well: border, the digits and/or the editor while one swaps for the other, and the
    /// progress track.
    #[cfg(windows)]
    fn draw_well(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        (snapshot, now): (&CountdownSnapshot, f64),
    ) -> Result<()> {
        let r = cx.scale;
        let rect = space.rect((WELL_LEFT, WELL_TOP), (WELL_WIDTH, WELL_HEIGHT));
        cx.rounded_rect(rect, 23.0 * r, WELL_FILL)?;
        let w = self.well.borrow();
        let ring = space.rect(
            (WELL_LEFT + 0.5, WELL_TOP + 0.5),
            (WELL_WIDTH - 1.0, WELL_HEIGHT - 1.0),
        );
        outline(cx, ring, 12.5 * r, (r, argb(w.border.at(now))))?;
        let clip = paint_rect(rect);
        cx.clipped(clip, || {
            if let Some(look) = swap_digits(w.swap, now) {
                self.draw_digits(cx, space, (snapshot, look, argb(w.digits.at(now))))?;
            }
            if let Some(look) = swap_editor(w.swap, now) {
                self.draw_editor(cx, space, (&w, look, now))?;
            }
            Ok(())
        })?;
        draw_progress(cx, space, (&w, snapshot.progress, now))
    }

    #[cfg(windows)]
    fn draw_digits(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        (snapshot, look, ink): (&CountdownSnapshot, SwapLook, Color),
    ) -> Result<()> {
        let cx = cx.faded(look.alpha as f32);
        let time = text(
            &snapshot.display_text,
            DIGITS_SIZE * look.scale as f32,
            ink,
            &cx,
        );
        let place = Place {
            at: (
                space.x(TIME_CENTER.0),
                space.y(TIME_CENTER.1 + look.dy as f32),
            ),
            anchor: Anchor::Center,
        };
        self.digits_flow.show(&cx, &time, place)
    }

    #[cfg(windows)]
    fn draw_editor(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        (w, look, now): (&WellMotion, SwapLook, f64),
    ) -> Result<()> {
        let entry = self.entry.borrow();
        let (content, selected) = entry
            .as_ref()
            .map_or((w.leaving_text.as_str(), false), |e| {
                (e.text(), e.is_selected())
            });
        let r = cx.scale;
        let cx = cx.faded(look.alpha as f32);
        let shown = text(content, EDITOR_SIZE * look.scale as f32, Color::WHITE, &cx);
        let width = cx.text_width(&shown)?;
        let shake = w.shake.map_or(0.0, |t| shake_offset(now - t)) as f32;
        let center = (
            space.x(TIME_CENTER.0 + shake),
            space.y(TIME_CENTER.1 + look.dy as f32),
        );
        if selected && width > 0.0 {
            let highlight = (
                center.0 - width / 2.0 - 2.0 * r,
                center.1 - 18.0 * r,
                width + 4.0 * r,
                36.0 * r,
            );
            cx.rounded_rect(highlight, 3.0 * r, SELECTION)?;
        }
        cx.text_anchored(&shown, center, Anchor::Center)?;
        let blink_on = (((now - w.last_key) / CARET_BLINK_MS) as u64).is_multiple_of(2);
        if entry.is_some() && !selected && blink_on {
            let x = center.0 + width / 2.0 + 1.5 * r;
            let stroke = Stroke {
                width: 1.5 * r,
                color: CARET,
            };
            cx.line((x, center.1 - 15.0 * r), (x, center.1 + 15.0 * r), stroke)?;
        }
        Ok(())
    }

    #[cfg(windows)]
    fn draw_noises(&self, cx: &DrawCx<'_>, space: &NotchSpace, now: f64) -> Result<()> {
        let r = cx.scale;
        let playing = self.noise.state().playing_kind;
        for i in 0..NOISES.len() {
            let pill = space.centered((noise_center(i), NOISE_Y), NOISE_PILL);
            cx.rounded_rect(pill, 13.0 * r, CHIP_IDLE)?;
            let fade = self.controls.borrow().chip_hover[i].value(now) as f32;
            if fade > 0.001 {
                let hover = if playing == i as i32 {
                    Color(255, 255, 255, 0x1A)
                } else {
                    CHIP_HOVER
                };
                cx.faded(fade).rounded_rect(pill, 13.0 * r, hover)?;
            }
        }
        self.draw_selection(cx, space, now)?;
        for (i, key) in NOISES.iter().enumerate() {
            let ink = if playing == i as i32 {
                ACCENT_INK
            } else {
                ACCENT_STRONG
            };
            let name = i18n::tr(key);
            let grow = self.controls.borrow().chip_scale[i].value(now) as f32;
            let label = text(&name, 12.0 * grow, ink, cx);
            cx.text_anchored(
                &label,
                (space.x(noise_center(i)), space.y(NOISE_Y)),
                Anchor::Center,
            )?;
        }
        Ok(())
    }

    /// The accent pill under the playing noise, sliding between chips (C# `SyncChipSelection`).
    #[cfg(windows)]
    fn draw_selection(&self, cx: &DrawCx<'_>, space: &NotchSpace, now: f64) -> Result<()> {
        self.follow_selection(now);
        let s = self.strip.borrow();
        let alpha = s.selection_alpha.value(now) as f32;
        if alpha <= 0.001 {
            return Ok(());
        }
        let height = NOISE_PILL.1 * s.selection_height.value(now) as f32;
        let center = s.selection_x.value(now) as f32;
        let rect = space.centered((center, NOISE_Y), (NOISE_PILL.0, height));
        cx.faded(alpha)
            .rounded_rect(rect, height / 2.0 * cx.scale, theme::accent())
    }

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

    #[cfg(windows)]
    fn draw_volume(&self, cx: &DrawCx<'_>, space: &NotchSpace, now: f64) -> Result<()> {
        let r = cx.scale;
        let state = self.noise.state();
        let (path, alpha) = if state.muted {
            (MUTED_PATH, 0.55)
        } else {
            (SPEAKER_PATH, 1.0)
        };
        let speaker = space.centered((37.6, VOLUME_Y), (15.0, 15.0));
        cx.faded(alpha).icon(path, speaker, Color::WHITE)?;
        let track = space.rect((VOLUME_LEFT, VOLUME_Y - 2.0), (VOLUME_WIDTH, 4.0));
        cx.rounded_rect(track, 2.0 * r, STRIP_TRACK)?;
        let level = if state.muted {
            0.0
        } else {
            state.volume.clamp(0.0, 1.0)
        };
        let shown = self.fill_level(f64::from(level), now) as f32;
        if shown > 0.0 {
            let fill = space.rect((VOLUME_LEFT, VOLUME_Y - 2.0), (VOLUME_WIDTH * shown, 4.0));
            cx.rounded_rect(fill, 2.0 * r, theme::accent())?;
        }
        self.draw_sync(cx, space, (state.sync_with_timer, now))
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

    #[cfg(windows)]
    fn draw_sync(&self, cx: &DrawCx<'_>, space: &NotchSpace, (on, now): (bool, f64)) -> Result<()> {
        let r = cx.scale;
        let offset = self.knob_offset(on, now);
        let track = space.rect((SYNC_LEFT, VOLUME_Y - SYNC_SIZE.1 / 2.0), SYNC_SIZE);
        cx.rounded_rect(
            track,
            8.0 * r,
            if on { theme::accent() } else { TOGGLE_OFF },
        )?;
        cx.circle(
            (space.x(SYNC_LEFT + 8.0 + offset), space.y(VOLUME_Y)),
            6.0 * r,
            Color::WHITE,
        )?;
        let sync_label = i18n::tr("whitenoise.sync");
        let label = text(&sync_label, 11.5, Color::WHITE, cx);
        cx.text_anchored(&label, (space.x(578.0), space.y(VOLUME_Y)), Anchor::Right)
    }
}

fn paint_rect(r: (f32, f32, f32, f32)) -> D2D_RECT_F {
    super::audio_paint::rect(r)
}

impl TimerPage {
    /// Starts a drag if the press lands on the noise volume slider or a step button (which steps at
    /// once and repeats while held).
    #[must_use]
    pub fn press_drag(&self, x: f32, y: f32) -> Option<Box<dyn Drag>> {
        if in_volume(x, y) {
            self.dragging_volume.set(true);
            return Some(Box::new(NoiseVolumeDrag {
                dragging: Rc::clone(&self.dragging_volume),
            }));
        }
        let action = countdown_hit(x, y)
            .filter(|a| matches!(a, TimerAction::Longer | TimerAction::Shorter))?;
        if self.countdown.borrow().snapshot(false).is_running {
            return None;
        }
        self.flash_step(action);
        Some(Box::new(StepDrag {
            action,
            stepped: false,
            hold: Rc::clone(&self.hold),
        }))
    }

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

    /// Draws the countdown-complete overlay on the collapsed pill, if one is active.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    #[cfg(windows)]
    pub fn draw_completion(&self, cx: &DrawCx<'_>, area: D2D_RECT_F) -> Result<()> {
        let Some(overlay) = self.completion.get() else {
            return Ok(());
        };
        let now = now_ms();
        let scale = self.pill_hover.get().value(now) as f32;
        let center = (
            f32::midpoint(area.left, area.right),
            f32::midpoint(area.top, area.bottom),
        );
        cx.scaled(scale, center, || {
            paint::completion(cx, area, (&overlay, now), self.pill.get())
        })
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

#[cfg(windows)]
fn draw_reset(cx: &DrawCx<'_>, space: &NotchSpace, reset: f32) -> Result<()> {
    let r = cx.scale;
    let ring = 20.0 * reset;
    cx.circle(
        (space.x(RESET_CENTER.0), space.y(RESET_CENTER.1)),
        ring * r,
        Color(255, 255, 255, 0x10),
    )?;
    let ring_rect = space.centered(RESET_CENTER, (2.0 * ring - 1.0, 2.0 * ring - 1.0));
    outline(
        cx,
        ring_rect,
        (ring - 0.5) * r,
        (r, Color(255, 255, 255, 0x26)),
    )?;
    let stop = space.centered(RESET_CENTER, (11.0 * reset, 11.0 * reset));
    cx.rounded_rect(stop, 2.5 * reset * r, Color(255, 255, 255, 0xE8))
}

#[cfg(windows)]
fn draw_start(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    (running, scale, touched): (bool, f32, bool),
) -> Result<()> {
    let r = cx.scale;
    let radius = 23.0 * scale;
    let center = (space.x(START_CENTER.0), space.y(START_CENTER.1));
    paint::glow(
        cx,
        (center, radius * r),
        Color(0xFF, 0x8C, 0x00, 0x66),
        8.0 * r,
    )?;
    let disc = space.centered(START_CENTER, (2.0 * radius, 2.0 * radius));
    if running {
        cx.circle(center, radius * r, START_RUNNING)?;
    } else if touched {
        cx.circle(center, radius * r, START_TOP)?;
    } else {
        paint::gradient(
            cx,
            (disc, radius * r),
            (START_TOP, START_BOTTOM),
            Direction::Down,
        )?;
    }
    draw_start_icon(cx, space, (running, scale))
}

#[cfg(windows)]
fn draw_start_icon(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    (running, scale): (bool, f32),
) -> Result<()> {
    let r = cx.scale;
    let radius = 23.0 * scale;
    let ring = space.centered(START_CENTER, (2.0 * radius - 1.0, 2.0 * radius - 1.0));
    outline(
        cx,
        ring,
        (radius - 0.5) * r,
        (r, Color(255, 255, 255, 0x2E)),
    )?;
    let (path, nudge) = if running {
        (PAUSE_PATH, 0.0)
    } else {
        (PLAY_PATH, 1.4)
    };
    let icon = space.centered(
        (START_CENTER.0 + nudge, START_CENTER.1),
        (17.0 * scale, 17.0 * scale),
    );
    cx.icon(path, icon, ICON_INK)
}

#[cfg(windows)]
fn draw_stepper(cx: &DrawCx<'_>, space: &NotchSpace, (c, now): (&Controls, f64)) -> Result<()> {
    let r = cx.scale;
    let cx = cx.faded(c.stepper.value(now) as f32);
    let capsule = space.rect((STEPPER.0, STEPPER.1), (STEPPER.2, STEPPER.3));
    cx.rounded_rect(capsule, 13.0 * r, Color(255, 255, 255, 0x0E))?;
    let middle = STEPPER.1 + STEPPER.3 / 2.0;
    for (glow, top) in [
        (c.plus_glow.at(now), STEPPER.1),
        (c.minus_glow.at(now), middle),
    ] {
        if glow[0] > 0 {
            let half = paint_rect(space.rect((STEPPER.0, top), (STEPPER.2, STEPPER.3 / 2.0)));
            cx.clipped(half, || cx.rounded_rect(capsule, 12.0 * r, argb(glow)))?;
        }
    }
    let ring = space.rect(
        (STEPPER.0 + 0.5, STEPPER.1 + 0.5),
        (STEPPER.2 - 1.0, STEPPER.3 - 1.0),
    );
    outline(&cx, ring, 12.5 * r, (r, Color(255, 255, 255, 0x20)))?;
    let divider = space.rect((STEPPER.0 + 8.0, middle - 0.5), (STEPPER.2 - 16.0, 1.0));
    cx.rounded_rect(divider, 0.0, Color(255, 255, 255, 0x1A))?;
    draw_stepper_signs(&cx, space, middle)
}

#[cfg(windows)]
fn draw_stepper_signs(cx: &DrawCx<'_>, space: &NotchSpace, middle: f32) -> Result<()> {
    let stroke = Stroke {
        width: 1.7 * cx.scale,
        color: Color(255, 255, 255, 0xE6),
    };
    let x = STEPPER.0 + STEPPER.2 / 2.0;
    let (plus_y, minus_y) = (STEPPER.1 + STEPPER.3 / 4.0, middle + STEPPER.3 / 4.0);
    cx.line(
        (space.x(x - 5.5), space.y(plus_y)),
        (space.x(x + 5.5), space.y(plus_y)),
        stroke,
    )?;
    cx.line(
        (space.x(x), space.y(plus_y - 5.5)),
        (space.x(x), space.y(plus_y + 5.5)),
        stroke,
    )?;
    cx.line(
        (space.x(x - 5.5), space.y(minus_y)),
        (space.x(x + 5.5), space.y(minus_y)),
        stroke,
    )
}

#[cfg(windows)]
fn draw_progress(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    (w, progress, now): (&WellMotion, f64, f64),
) -> Result<()> {
    let r = cx.scale;
    let cx = cx.faded(w.track.value(now) as f32);
    let width = WELL_WIDTH - 2.0 * PROGRESS_INSET;
    let left = WELL_LEFT + PROGRESS_INSET;
    cx.rounded_rect(
        space.rect((left, PROGRESS_TOP), (width, 3.0)),
        1.5 * r,
        TRACK,
    )?;
    let shown = w
        .progress
        .filter(|p| !p.done(now))
        .map_or(progress, |p| p.value(now));
    let fill = width * shown.clamp(0.0, 1.0) as f32;
    if fill > 0.05 {
        let colors = (Color(0xFF, 0x9F, 0x0A, 255), Color(0xFF, 0x6B, 0x00, 255));
        paint::gradient(
            &cx,
            (space.rect((left, PROGRESS_TOP), (fill, 3.0)), 1.5 * r),
            colors,
            Direction::Across,
        )?;
    }
    let edge = w.edge.value(now) as f32;
    if edge > 0.001 {
        let dot = (space.x(left + fill - 1.5), space.y(PROGRESS_TOP + 1.5));
        let cx = cx.faded(edge);
        paint::glow(&cx, (dot, 2.5 * r), Color(0xFF, 0x8C, 0x00, 0xE6), 6.0 * r)?;
        cx.circle(dot, 2.5 * r, Color(0xFF, 0xC2, 0x4A, 255))?;
    }
    Ok(())
}

#[cfg(windows)]
fn draw_calendar(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    time: &LocalTime,
    month_flow: &FlowText,
) -> Result<()> {
    let culture = i18n::culture();
    let month = time.month_name(&culture).to_uppercase();
    let title = text(&month, 15.0, RED, cx);
    let place = Place {
        at: (space.x(212.5), space.y(43.4)),
        anchor: Anchor::Left,
    };
    month_flow.show(cx, &title, place)?;
    let column = |c: i32| space.x(GRID_LEFT_CENTER + COLUMN_PITCH * c as f32);
    for c in 0..7 {
        let name = crate::draw::weekday_abbreviation(&culture, c);
        let label = text(&name, 12.5, Color::WHITE, cx);
        cx.text_anchored(&label, (column(c), space.y(WEEKDAY_Y)), Anchor::Center)?;
    }
    let lead = first_weekday(time.year, time.month);
    for day in 1..=days_in_month(time.year, time.month) {
        let slot = lead + day - 1;
        let at = (
            column(slot % 7),
            space.y(FIRST_ROW_Y + ROW_PITCH * (slot / 7) as f32),
        );
        if day == time.day {
            cx.circle(at, 11.5 * cx.scale, RED)?;
        }
        let number = day.to_string();
        let label = text(&number, 13.0, Color::WHITE, cx);
        cx.text_anchored(&label, at, Anchor::Center)?;
    }
    Ok(())
}
