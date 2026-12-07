//! The Timer page on Slint (wave N1): clock face, month calendar, countdown, white-noise chips and volume row, plus the
//! countdown-complete overlay on the folded pill.
//!
//! The model is the Direct2D page's own [`TimerPage`] (countdown engine, noise player, editor, every motion curve);
//! only the drawing moved to `ui/notch/pages/timer.slint`. [`TimerPage::look`] samples the motion state each tick and
//! [`push_look`] hands it to `TimerBridge`. The countdown has to run while the notch is folded, so this page keeps one
//! 100 ms Slint timer of its own (`TimerPage::tick`: the countdown, completion and held step repeat).
//!
//! The overlay on the folded pill and the countdown state reach the shell through the `pub(crate)` hooks below
//! ([`pill_frame`], [`take_collapse`], [`take_open`], [`dismiss_completion`], [`completion_active`], [`is_running`]);
//! the running countdown's text goes to the folded pill through [`crate::notch_ui::pill::publish_timer`].

use std::cell::Cell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{
    Color, ComponentHandle, Model, ModelRc, SharedString, Timer as SlintTimer, TimerMode, VecModel,
};
use vnotch_core::foundation::controls::{
    ClockTickSegment, analog_clock_compute_hand_angles, analog_clock_compute_ticks,
};
use vnotch_core::platform::shell_state::NotchView;

use super::{NotchPage, PageCx};
use crate::draw::LocalTime;
use crate::easing::now_ms;
use crate::notch_ui::bridge::{FrameRequest, Wake};
use crate::settings_ui::live;
use crate::slint_ui::generated::{
    NotchWindow, TimerBridge, TimerButton, TimerCell, TimerChip, TimerCompletion, TimerLook,
};
use crate::ticks::now_ticks;
use crate::widgets::input::Key;
use crate::widgets::timer_page::{
    ButtonLook, CompletionClick, CompletionLook, Look, NOISE_KEYS, TimerPage,
};
use crate::widgets::{digital_clock, word_clock};
use crate::{i18n, theme};

/// Period of the page's own timer: the countdown and its completion advance while the notch is folded.
const BACKGROUND_PERIOD: Duration = Duration::from_millis(100);
/// An open editor whose page has not synced for this long is on a collapsed or hidden notch: its entry is committed
/// like the Direct2D shell's `focus_lost`.
const STALE_EDITOR: Duration = Duration::from_millis(500);
/// The analog face sweeps its second hand, so it ticks at the folded pill's ambient period; the others wake at 10 Hz.
const ANALOG_PERIOD: Duration = Duration::from_millis(33);
const IDLE_PERIOD: Duration = Duration::from_millis(100);
/// Length of one digit or glyph roll and its curve (`flow.rs`).
const FLOW_MS: f64 = 500.0;
const FLOW_EASE: [f64; 4] = [0.23, 1.0, 0.32, 1.0];

/// What a press on the page started.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    None,
    Volume,
    Step,
}

/// State the page and the shell hooks share; lives on the Slint thread.
struct Shared {
    model: TimerPage,
    /// The completion overlay asked to open the notch on this page.
    open: Cell<bool>,
    /// The folded pill's size in DIPs, for the overlay's hit test.
    pill: Cell<(f32, f32)>,
    /// Whether the overlay was pushed visible last tick.
    overlay_shown: Cell<bool>,
    /// When the page last synced; an open editor on a page that stopped syncing is committed.
    last_sync: Cell<Option<Instant>>,
    press: Cell<Press>,
    /// The press ended a drag, so the click that follows is not a click.
    suppress_click: Cell<bool>,
    /// The folded pill's countdown text last seen by the background timer.
    running: std::cell::RefCell<Option<String>>,
}

thread_local! {
    static SHARED: Rc<Shared> = Rc::new(Shared {
        model: TimerPage::new(),
        open: Cell::new(false),
        pill: Cell::new((0.0, 0.0)),
        overlay_shown: Cell::new(false),
        last_sync: Cell::new(None),
        press: Cell::new(Press::None),
        suppress_click: Cell::new(false),
        running: std::cell::RefCell::new(None),
    });
}

fn shared() -> Rc<Shared> {
    SHARED.with(Rc::clone)
}

/// Puts the countdown in the state a snapshot asks for: `running`, `edit` or `complete`; anything else leaves it
/// stopped.
pub(crate) fn snapshot_fixture(state: Option<&str>) {
    shared().model.prepare_snapshot(state);
}

/// Whether the countdown completion overlay is on the pill, including its exit: the pill ignores clicks and hover,
/// banners wait and the notch does not hover-open.
pub(crate) fn completion_active() -> bool {
    shared().model.completion_visual_active()
}

/// Whether a countdown runs, which keeps the notch from idling away.
pub(crate) fn is_running() -> bool {
    shared().model.is_running()
}

/// Removes the completion overlay at once, for a notch opened another way.
pub(crate) fn dismiss_completion() {
    shared().model.dismiss_completion();
}

/// Whether the countdown completed since the last call: the notch collapses to show the overlay.
pub(crate) fn take_collapse() -> bool {
    shared().model.take_collapse()
}

/// Whether the overlay's restart button asked for the notch to open on the Timer page since the last call.
pub(crate) fn take_open() -> bool {
    shared().open.take()
}

/// Pushes the completion overlay for the folded pill of `size` DIPs (nothing while `expanded`) and returns when the
/// next tick is due: every frame while it moves, at the ambient period while only its text flashes.
pub(crate) fn pill_frame(ui: &NotchWindow, expanded: bool, size: (f64, f64)) -> Wake {
    let sh = shared();
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a pill size in DIPs fits in f32"
    )]
    let size = (size.0 as f32, size.1 as f32);
    sh.pill.set(size);
    let now = now_ms();
    let look = if expanded {
        None
    } else {
        sh.model.completion_look(now, size)
    };
    if look.is_none() && !sh.overlay_shown.get() {
        return Wake::Idle;
    }
    let bridge = ui.global::<TimerBridge<'_>>();
    sh.overlay_shown.set(look.is_some());
    let wake = match &look {
        Some(_) if sh.model.completion_busy(now) => Wake::Frame,
        Some(_) => Wake::After(ANALOG_PERIOD),
        None => Wake::Idle,
    };
    bridge.set_completion(completion(look.as_ref()));
    wake
}

fn button(b: &ButtonLook) -> TimerButton {
    TimerButton {
        x: b.center.0,
        y: b.center.1,
        alpha: b.alpha,
        scale: b.scale,
        degrees: b.degrees,
    }
}

fn completion(look: Option<&CompletionLook>) -> TimerCompletion {
    let Some(l) = look else {
        return TimerCompletion::default();
    };
    TimerCompletion {
        visible: true,
        alpha: l.alpha,
        dy: l.dy,
        surface: l.surface,
        pill_scale: l.pill_scale,
        text_alpha: l.text.0,
        text_dy: l.text.1,
        text_scale: l.text.2,
        restart: button(&l.restart),
        dismiss: button(&l.dismiss),
    }
}

/// `[a, r, g, b]` as a Slint colour.
fn argb(c: [u8; 4]) -> Color {
    Color::from_argb_u8(c[0], c[1], c[2], c[3])
}

#[allow(clippy::too_many_lines, reason = "one Slint property per line")]
fn push_look(look: &Look) -> TimerLook {
    let (da, dd, ds) = look.digits.unwrap_or_default();
    let (ea, ed, es) = look.editor.unwrap_or_default();
    let accent = theme::accent();
    TimerLook {
        running: look.running,
        start_touched: look.start_touched,
        reset_scale: look.reset_scale,
        start_scale: look.start_scale,
        stepper_alpha: look.stepper_alpha,
        plus_glow: argb(look.plus_glow),
        minus_glow: argb(look.minus_glow),
        well_border: argb(look.border),
        digits_ink: argb(look.digits_ink),
        digits_visible: look.digits.is_some(),
        digits_alpha: da,
        digits_dy: dd,
        digits_scale: ds,
        editor_visible: look.editor.is_some(),
        editor_alpha: ea,
        editor_dy: ed,
        editor_scale: es,
        editor_text: look.editor_text.as_str().into(),
        selected: look.selected,
        caret: look.caret,
        shake: look.shake,
        track_alpha: look.track_alpha,
        progress: look.progress,
        edge_alpha: look.edge_alpha,
        selection_x: look.selection.0,
        selection_alpha: look.selection.1,
        selection_height: look.selection.2,
        muted: look.muted,
        fill: look.fill,
        sync_on: look.sync_on,
        knob: look.knob,
        accent: Color::from_argb_u8(accent.3, accent.0, accent.1, accent.2),
    }
}

/// A text that rolls to a new value: digits roll through the digits between, other glyphs crossfade (`flow.rs`).
#[derive(Default)]
struct Flow {
    current: String,
    previous: String,
    started: Option<Instant>,
}

impl Flow {
    /// Shows `text`; a change after the first text starts a roll from the old one.
    fn set(&mut self, text: &str, now: Instant) {
        if self.current != text {
            if !self.current.is_empty() {
                self.previous = std::mem::take(&mut self.current);
                self.started = Some(now);
            }
            text.clone_into(&mut self.current);
        }
    }

    fn progress(&self, now: Instant) -> Option<f64> {
        let ms = now.duration_since(self.started?).as_secs_f64() * 1000.0;
        (ms < FLOW_MS).then(|| crate::anim::cubic_bezier(FLOW_EASE, ms / FLOW_MS))
    }

    /// The cells to draw now and whether a roll is running.
    fn cells(&mut self, now: Instant) -> (Vec<TimerCell>, bool) {
        match self.progress(now) {
            Some(p) if !self.previous.is_empty() => (plan(&self.previous, &self.current, p), true),
            _ => {
                self.previous.clear();
                self.started = None;
                (plan(&self.current, &self.current, 1.0), false)
            }
        }
    }
}

fn cell(a: Option<(char, f32, f32)>, b: Option<(char, f32, f32)>) -> TimerCell {
    let glyph = |g: Option<(char, f32, f32)>| {
        g.map_or((SharedString::new(), 0.0, 0.0), |(c, alpha, dy)| {
            (c.to_string().into(), alpha, dy)
        })
    };
    let (a, a_alpha, a_dy) = glyph(a);
    let (b, b_alpha, b_dy) = glyph(b);
    TimerCell {
        a,
        b,
        a_alpha,
        b_alpha,
        a_dy,
        b_dy,
    }
}

fn digit_char(value: u32) -> char {
    char::from_digit(value % 10, 10).unwrap_or('0')
}

/// One cell per character of `to` at progress `p`, paired with `from` by place value (aligned on the right): a
/// changed digit rolls, an unchanged glyph stays, anything else crossfades, a new glyph fades in.
fn plan(from: &str, to: &str, p: f64) -> Vec<TimerCell> {
    let from: Vec<char> = from.chars().collect();
    let to: Vec<char> = to.chars().collect();
    let shift = from.len() as isize - to.len() as isize;
    let p = p as f32;
    to.iter()
        .enumerate()
        .map(|(i, &ch)| {
            let old = usize::try_from(i as isize + shift)
                .ok()
                .and_then(|j| from.get(j).copied());
            match old {
                None => cell(None, Some((ch, p, 0.0))),
                Some(old) if old == ch => cell(Some((ch, 1.0, 0.0)), None),
                Some(old) => match (old.to_digit(10), ch.to_digit(10)) {
                    (Some(a), Some(b)) => {
                        let value = a as f32 + (b as f32 - a as f32) * p;
                        let whole = value.floor();
                        let frac = value - whole;
                        let base = whole as u32;
                        cell(
                            Some((digit_char(base), 1.0, -frac)),
                            Some((digit_char(base + 1), 1.0, 1.0 - frac)),
                        )
                    }
                    _ => cell(Some((old, 1.0 - p, 0.0)), Some((ch, p, 0.0))),
                },
            }
        })
        .collect()
}

/// Replaces `model`'s rows with `rows`, touching only what changed.
fn set_rows<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if model.row_count() == rows.len() {
        for (i, row) in rows.into_iter().enumerate() {
            if model.row_data(i).as_ref() != Some(&row) {
                model.set_row_data(i, row);
            }
        }
    } else {
        model.set_vec(rows);
    }
}

/// The editor's keys for the text a Slint `key-pressed` event carries: Enter, Escape and Backspace by their control
/// characters, other control and private-use keys (arrows, Delete) and Ctrl or Meta chords as keys the editor ignores,
/// anything else as the typed characters.
fn keys(text: &str, chord: bool) -> Vec<Key> {
    match text {
        "\n" | "\r" => vec![Key::Enter],
        "\u{1b}" => vec![Key::Escape],
        "\u{8}" => vec![Key::Backspace],
        _ if chord => vec![Key::SelectAll],
        _ if text
            .chars()
            .next()
            .is_some_and(|c| c.is_control() || ('\u{e000}'..='\u{f8ff}').contains(&c)) =>
        {
            vec![Key::Delete]
        }
        _ => text.chars().map(Key::Char).collect(),
    }
}

/// `M x y L x y` segments of the analog face's ticks inside its 150x150 box, major and minor, and the twelve hour
/// markers (round-capped bars from `0.70 R ± 0.09 R`, shortened by half their thickness at each end).
fn tick_paths() -> (String, String, String) {
    let mut segments = [ClockTickSegment::default(); 60];
    let Ok(count) = analog_clock_compute_ticks(75.0, 75.0, 71.0, &mut segments) else {
        return (String::new(), String::new(), String::new());
    };
    let half = (71.0_f64 * 0.075).max(2.0) / 2.0;
    let (inner, outer) = (71.0 * (0.70 - 0.09) + half, 71.0 * (0.70 + 0.09) - half);
    let mut markers = String::new();
    for h in 0..12 {
        let (sin, cos) = (f64::from(h) * 30.0).to_radians().sin_cos();
        let _ = write!(
            markers,
            "M {} {} L {} {} ",
            75.0 + inner * sin,
            75.0 - inner * cos,
            75.0 + outer * sin,
            75.0 - outer * cos
        );
    }
    let (mut major, mut minor) = (String::new(), String::new());
    for s in &segments[..count] {
        let out = if s.is_major { &mut major } else { &mut minor };
        let _ = write!(out, "M {} {} L {} {} ", s.x1, s.y1, s.x2, s.y2);
    }
    (major, minor, markers)
}

/// Which clock face the settings ask for: `0` analog, `1` digital, `2` word clock.
fn clock_style(name: &str) -> i32 {
    if name.eq_ignore_ascii_case("digital") {
        1
    } else if name.eq_ignore_ascii_case("wordclock") {
        2
    } else {
        0
    }
}

/// The Timer page.
pub(crate) struct Timer {
    shared: Rc<Shared>,
    digits: Flow,
    month: Flow,
    digit_rows: Rc<VecModel<TimerCell>>,
    month_rows: Rc<VecModel<TimerCell>>,
    chips: Rc<VecModel<TimerChip>>,
    weekdays: Rc<VecModel<SharedString>>,
    labels: Vec<SharedString>,
    ticker: SlintTimer,
    /// The calendar's `(year, month, day)` as last pushed; `None` after the page was shown.
    calendar: Option<(i32, i32, i32)>,
    /// The face's text as last pushed: style, hour, minute.
    face: Option<(i32, i32, i32)>,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            shared: shared(),
            digits: Flow::default(),
            month: Flow::default(),
            digit_rows: Rc::default(),
            month_rows: Rc::default(),
            chips: Rc::default(),
            weekdays: Rc::default(),
            labels: Vec::new(),
            ticker: SlintTimer::default(),
            calendar: None,
            face: None,
        }
    }
}

impl Timer {
    fn push_calendar(&mut self, bridge: &TimerBridge<'_>, time: &LocalTime, now: Instant) {
        let key = (time.year, time.month, time.day);
        if self.calendar != Some(key) {
            let culture = i18n::culture();
            let names: Vec<SharedString> = (0..7)
                .map(|c| crate::draw::weekday_abbreviation(&culture, c).into())
                .collect();
            set_rows(&self.weekdays, names);
            bridge.set_days(crate::calendar::days_in_month(time.year, time.month));
            bridge.set_lead(crate::calendar::first_weekday(time.year, time.month));
            bridge.set_today(time.day);
            bridge.set_sync_label(i18n::tr("whitenoise.sync").into());
            self.labels = NOISE_KEYS
                .iter()
                .map(|k| SharedString::from(i18n::tr(k)))
                .collect();
            self.calendar = Some(key);
            self.month
                .set(&time.month_name(&culture).to_uppercase(), now);
        }
        let (rows, _) = self.month.cells(now);
        set_rows(&self.month_rows, rows);
    }

    fn push_face(&mut self, bridge: &TimerBridge<'_>, time: &LocalTime) {
        let style = clock_style(&live::current().clock_page_style);
        bridge.set_clock_style(style);
        if style == 0 {
            let (h, m, s) = analog_clock_compute_hand_angles(
                time.hour,
                time.minute,
                time.second,
                time.millisecond,
            );
            bridge.set_hour_deg(h as f32);
            bridge.set_minute_deg(m as f32);
            bridge.set_second_deg(s as f32);
        } else if self.face != Some((style, time.hour, time.minute)) {
            let text = if style == 1 {
                digital_clock::format_time(time, false)
            } else {
                word_clock::format_time(time)
            };
            bridge.set_clock_text(text.into());
            self.face = Some((style, time.hour, time.minute));
        }
    }

    fn push_chips(&self, look: &Look) {
        let rows = (0..NOISE_KEYS.len())
            .map(|i| TimerChip {
                label: self.labels.get(i).cloned().unwrap_or_default(),
                fade: look.chip_fade[i],
                scale: look.chip_scale[i],
                playing: usize::try_from(look.playing).is_ok_and(|p| p == i),
            })
            .collect();
        set_rows(&self.chips, rows);
    }
}

impl NotchPage for Timer {
    fn id(&self) -> &'static str {
        "timer"
    }

    fn view(&self) -> NotchView {
        NotchView::Timer
    }

    #[allow(clippy::too_many_lines, reason = "one bridge callback per block")]
    fn bind(&mut self, cx: &PageCx<'_>) {
        let bridge = cx.ui.global::<TimerBridge<'_>>();
        bridge.set_digits_flow(ModelRc::from(Rc::clone(&self.digit_rows)));
        bridge.set_month_flow(ModelRc::from(Rc::clone(&self.month_rows)));
        bridge.set_chips(ModelRc::from(Rc::clone(&self.chips)));
        bridge.set_weekdays(ModelRc::from(Rc::clone(&self.weekdays)));
        let (major, minor, markers) = tick_paths();
        bridge.set_tick_major(major.into());
        bridge.set_tick_minor(minor.into());
        bridge.set_hour_markers(markers.into());
        let sh = Rc::clone(&self.shared);
        let frames = cx.frames.clone();
        bridge.on_pointer(move |kind, x, y| {
            pointer(&sh, kind.as_str(), x, y);
            frames.request();
        });
        let sh = Rc::clone(&self.shared);
        let frames = cx.frames.clone();
        bridge.on_click(move |x, y| {
            if !sh.suppress_click.replace(false) {
                let _ = sh.model.click(x, y);
            }
            frames.request();
        });
        let sh = Rc::clone(&self.shared);
        let frames = cx.frames.clone();
        bridge.on_key(move |text, chord| {
            for key in keys(text.as_str(), chord) {
                let _ = sh.model.key(key);
            }
            frames.request();
        });
        let sh = Rc::clone(&self.shared);
        let frames = cx.frames.clone();
        bridge.on_completion_pointer(move |kind, x, y| {
            completion_pointer(&sh, kind.as_str(), x, y);
            frames.request();
        });
        let sh = Rc::clone(&self.shared);
        let frames = cx.frames.clone();
        self.ticker
            .start(TimerMode::Repeated, BACKGROUND_PERIOD, move || {
                background(&sh, &frames);
            });
    }

    fn sync(&mut self, cx: &PageCx<'_>, _now: Instant) -> Wake {
        let sh = Rc::clone(&self.shared);
        let at = Instant::now();
        sh.last_sync.set(Some(at));
        let look = sh.model.look(now_ms());
        let time = LocalTime::now();
        let bridge = cx.ui.global::<TimerBridge<'_>>();
        self.push_calendar(&bridge, &time, at);
        self.push_face(&bridge, &time);
        self.push_chips(&look);
        self.digits.set(&look.digits_text, at);
        let (rows, rolling) = self.digits.cells(at);
        set_rows(&self.digit_rows, rows);
        bridge.set_look(push_look(&look));
        bridge.set_editing(sh.model.is_editing());
        if sh.model.animating() || rolling || self.month.progress(at).is_some() {
            Wake::Frame
        } else if bridge.get_clock_style() == 0 {
            Wake::After(ANALOG_PERIOD)
        } else {
            Wake::After(IDLE_PERIOD)
        }
    }

    fn wants_keys(&self) -> bool {
        self.shared.model.is_editing()
    }

    fn shown(&mut self, cx: &PageCx<'_>, shown: bool) {
        if shown {
            self.calendar = None;
            self.face = None;
        } else {
            self.shared.model.focus_lost();
            let _ = self.shared.model.leave();
            cx.frames.request();
        }
    }
}

/// The page's pointer: a press on the volume slider or a step button starts a drag, a move hovers, an exit un-hovers.
#[allow(clippy::too_many_lines, reason = "one arm per pointer event kind")]
fn pointer(sh: &Shared, kind: &str, x: f32, y: f32) {
    let model = &sh.model;
    match kind {
        "down" => {
            sh.suppress_click.set(false);
            if TimerPage::on_volume(x, y) {
                sh.press.set(Press::Volume);
                model.volume_drag(true);
                model.volume_to(x);
            } else if let Some(longer) = TimerPage::step_at(x, y) {
                sh.press.set(Press::Step);
                model.step_press(longer);
            } else {
                sh.press.set(Press::None);
            }
        }
        "move" => match sh.press.get() {
            Press::Volume => model.volume_to(x),
            Press::Step => {}
            Press::None => {
                let _ = model.hover(x, y);
            }
        },
        "up" | "cancel" => match sh.press.replace(Press::None) {
            Press::Volume => {
                model.volume_drag(false);
                sh.suppress_click.set(kind == "up");
            }
            Press::Step => {
                model.step_release();
                sh.suppress_click.set(kind == "up");
            }
            Press::None => {}
        },
        _ => {
            if sh.press.get() == Press::None {
                let _ = model.leave();
            }
        }
    }
}

/// The completion overlay's pointer, in pill DIPs.
fn completion_pointer(sh: &Shared, kind: &str, x: f32, y: f32) {
    let size = sh.pill.get();
    let model = &sh.model;
    match kind {
        "move" => {
            let _ = model.hover_completion(x, y, size);
        }
        "down" => {
            let _ = model.press_completion(x, y, size);
        }
        "up" => {
            if model.click_completion(x, y, size) == CompletionClick::Restart {
                sh.open.set(true);
            }
        }
        "exit" => {
            let _ = model.leave();
        }
        _ => {}
    }
}

/// The 100 ms timer: advances the countdown (also while folded), commits an editor on a page that stopped syncing,
/// and wakes the shell for what the folded pill shows.
fn background(sh: &Shared, frames: &FrameRequest) {
    sh.model.tick(now_ticks());
    if sh.model.is_editing()
        && sh
            .last_sync
            .get()
            .is_none_or(|t| t.elapsed() > STALE_EDITOR)
    {
        sh.model.focus_lost();
        frames.request();
    }
    let text = sh.model.running_text();
    let changed = sh.running.replace(text.clone()) != text;
    if changed {
        crate::notch_ui::pill::publish_timer(text);
    }
    if changed || sh.model.completion_visual_active() {
        frames.request();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyphs(rows: &[TimerCell]) -> Vec<(String, String)> {
        rows.iter()
            .map(|c| (c.a.to_string(), c.b.to_string()))
            .collect()
    }

    #[test]
    fn a_settled_text_is_one_static_cell_per_character() {
        let rows = plan("25:00", "25:00", 1.0);
        assert_eq!(rows.len(), 5);
        assert!(
            rows.iter()
                .all(|c| c.b.is_empty() && (c.a_alpha - 1.0).abs() < f32::EPSILON)
        );
    }

    #[test]
    fn changed_digits_roll_and_the_colon_stays() {
        let rows = plan("10:00", "09:59", 0.5);
        assert_eq!(glyphs(&rows)[2], (":".to_owned(), String::new()));
        // Halfway from 1 to 0 shows 0 and 1 around the middle of the strip.
        assert_eq!(rows[0].a.as_str(), "0");
        assert_eq!(rows[0].b.as_str(), "1");
        assert!((rows[0].a_dy + 0.5).abs() < 1e-6 && (rows[0].b_dy - 0.5).abs() < 1e-6);
        // 9 from 0 rolls upward through the digits between.
        assert_eq!(rows[1].a.as_str(), "4");
    }

    #[test]
    fn digits_pair_by_place_value_from_the_right() {
        // "9:59" to "10:00": the new leading "1" has no old glyph and fades in.
        let rows = plan("9:59", "10:00", 0.25);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].b.as_str(), "1");
        assert!((rows[0].b_alpha - 0.25).abs() < 1e-6);
        assert!(rows[0].a.is_empty());
    }

    #[test]
    fn other_glyphs_crossfade() {
        let rows = plan("MAY", "JUN", 0.4);
        assert_eq!(rows[0].a.as_str(), "M");
        assert_eq!(rows[0].b.as_str(), "J");
        assert!((rows[0].a_alpha - 0.6).abs() < 1e-6 && (rows[0].b_alpha - 0.4).abs() < 1e-6);
    }

    #[test]
    fn the_first_text_does_not_roll() {
        let mut flow = Flow::default();
        let now = Instant::now();
        flow.set("25:00", now);
        let (rows, busy) = flow.cells(now);
        assert!(!busy && rows.len() == 5);
        flow.set("24:59", now);
        assert!(flow.cells(now).1);
    }

    #[test]
    fn editor_keys_follow_the_old_notch() {
        assert_eq!(keys("\n", false), vec![Key::Enter]);
        assert_eq!(keys("\u{1b}", false), vec![Key::Escape]);
        assert_eq!(keys("\u{8}", false), vec![Key::Backspace]);
        assert_eq!(keys("1h", false), vec![Key::Char('1'), Key::Char('h')]);
        assert_eq!(keys("a", true), vec![Key::SelectAll]);
        assert_eq!(keys("\u{f702}", false), vec![Key::Delete]);
    }

    #[test]
    fn the_clock_style_names_match_the_settings() {
        assert_eq!(clock_style("Digital"), 1);
        assert_eq!(clock_style("wordclock"), 2);
        assert_eq!(clock_style("analog"), 0);
    }
}
