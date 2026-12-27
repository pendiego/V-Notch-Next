//! The Slint notch window and everything native about it: creation without activation, the tool-window / no-activate /
//! topmost styles (reapplied on every show: Slint loses them), the capture exclusion, the window region that makes
//! everything outside the notch click-through, placement on the chosen monitor and DPI, the tray icon and its menu,
//! keyboard focus, input routing (tabs, gear, pin, expand and collapse, window drag), the hover, fullscreen and idle
//! timers, and the tick that drives [`Shell::frame`]. Runs on the `vnotch-slint` thread only.

use std::cell::{Cell, RefCell};
use std::mem::zeroed;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use slint::winit_030::winit;
use slint::{
    ComponentHandle, LogicalSize, PhysicalPosition, RenderingState, Timer, TimerMode,
    WindowPosition,
};
use vnotch_core::platform::geometry::{CenteredBoundsRequest, calculate_centered_bounds};
use vnotch_core::platform::{
    FullscreenAutoHideState, FullscreenEvalParams, FullscreenHidePolicy, FullscreenType,
    IdleAutoHideState, IdleHideStepFlags, NotchView,
};
use vnotch_core::privacy::indicator::ScreenCaptureActivityGate;
use vnotch_core::settings::model::NotchSettings;
use windows_sys::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, GetRgnBox, GetWindowRgn, HRGN,
    RGN_OR, SetWindowRgn,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThread, GetCurrentThreadId, GetProcessTimes,
    GetThreadTimes,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId, HWND_TOPMOST, MA_NOACTIVATE, PostThreadMessageW,
    RegisterWindowMessageW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowDisplayAffinity,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_COMMAND,
    WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_MOUSEACTIVATE, WM_NCACTIVATE,
    WM_QUIT,
    WM_RBUTTONUP, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

use super::bridge::{FrameRequest, Pacer, Wake, frame_period};
use super::geometry::{self, NotchRect, Region};
use super::pages::{self, PageCx};
use super::pill_gesture::Outcome;
use super::shell::{FrameIn, Shell};
use crate::notch::hotkey::{self, Action, Hotkeys};
use crate::notch::{autohide, commands, drag, hover, pin};
use crate::settings_ui::{self, live};
use crate::slint_ui::generated::{NotchBridge, NotchWindow};
use crate::slint_ui::native;
use crate::tray::{
    CMD_CHECK_UPDATES, CMD_EXPAND, CMD_HIDE_FULLSCREEN, CMD_INVISIBLE, CMD_QUIT,
    CMD_RESET, CMD_RESTART, CMD_SETTINGS, CMD_TOGGLE, CMD_WHATS_NEW, MenuState, TRAY_MSG, Tray,
};
use crate::wide::wide;
use crate::{app_settings, changelog_window, log};

/// Subclass id of the notch window procedure hook.
const SUBCLASS_ID: usize = 0x4E4F_5443;
/// Fullscreen poll period, in ms (C# `FullscreenAutoHideController.PollIntervalMs`).
const FULLSCREEN_POLL: Duration = Duration::from_millis(300);
/// Idle poll period, in ms (C# `IdleAutoHideController.IdleHidePollIntervalMs`).
const IDLE_POLL: Duration = Duration::from_millis(100);
/// Hover poll period while the pointer is far (C# `HoverService` responsive polling).
const HOVER_POLL: Duration = Duration::from_millis(50);
/// Stay-behind poll period: the pointer's top-edge reveal and the idle demotion (C# `HoverService` ticks).
const BEHIND_POLL: Duration = Duration::from_millis(50);
const OFFER_POLL: Duration = Duration::from_millis(500);
/// Poll period of the focused window's monitor, while the notch follows it.
const FOLLOW_POLL: Duration = Duration::from_millis(500);
/// Poll period of Caps Lock and the keyboard layout.
const KEY_POLL: Duration = Duration::from_millis(250);

/// Whether the notch opens for a LocalSend ask now.
enum OfferGate {
    /// Nothing to open: LocalSend is off or its tab hidden, or the notch is on it already. The pill still shows the ask.
    Skip,
    /// Not now (hidden, a banner on screen, a text field in use): try again at the next poll.
    Wait,
    Open,
}

/// How long the notch must sit idle on top before it goes back behind the windows (`DesktopDemotionDelay`).
const BEHIND_DEMOTE_AFTER_MS: i64 = 220;
/// The lift waits this long, with the notch faded out, for the compositor to drop the old frame.
const BEHIND_LIFT_DELAY: Duration = Duration::from_millis(60);
/// Length of one `--notch-stats` measurement window.
const STATS_EVERY: Duration = Duration::from_secs(5);

/// Main thread, which ends its message loop on [`request_quit`].
static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static NOTCH: RefCell<Option<Rc<Host>>> = const { RefCell::new(None) };
    /// Set while the notch window is created, so [`window_attributes`] dresses only it.
    static CREATING: Cell<bool> = const { Cell::new(false) };
}

/// Where the window is: its top-left in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    left: i32,
    top: i32,
}

/// What a left press started.
#[derive(Debug, Clone, Copy)]
enum Press {
    /// A tab of the navigation row; its release is a click or ends a reorder.
    Tab(usize),
    /// The notch body: a click, or a window drag once it moves.
    Body,
    /// A banner card: its release is a click, a swipe or an agent button.
    Card,
}

/// A press on the body that may become a window drag (`notch::drag::WindowDrag`).
#[derive(Clone, Copy)]
struct WindowDrag {
    start: POINT,
    origin: Place,
    moved: bool,
}

/// Pending hover expansion and collapse, in [`Runtime::now_ms`](crate::runtime::Runtime::now_ms) time.
#[derive(Debug, Clone, Copy, Default)]
struct HoverDue {
    expand_at: Option<f64>,
    collapse_at: Option<f64>,
}

/// The stay-behind-windows layer (C# `DesktopEdgeReveal`): the notch rests on the desktop layer, behind every
/// window, comes to the top when the pointer touches the screen's top edge over it, and goes back after it idles.
#[derive(Debug, Clone, Copy)]
struct Behind {
    /// On top of the other windows; the state without the setting.
    promoted: bool,
    /// Since when the promoted notch has been idle, in [`Host::ticks`] time.
    idle_since: Option<i64>,
    /// Sliding out before going behind the windows.
    demoting: bool,
    /// Hidden, waiting to be lifted above the windows and slid in.
    promoting: bool,
}

impl Default for Behind {
    fn default() -> Self {
        Self {
            promoted: true,
            idle_since: None,
            demoting: false,
            promoting: false,
        }
    }
}

/// Frame and CPU samples of `--notch-stats`.
struct Stats {
    window_start: Instant,
    cpu_mark: u64,
    last_frame: Option<Instant>,
    gaps_ms: Vec<f64>,
    /// The frame gaps while a tween ran (the others are the folded rest cadence).
    tween_ms: Vec<f64>,
    /// Whether the previous drawn frame was inside a tween.
    last_tweening: bool,
    /// When the last expand or collapse was requested, until its first frame is drawn.
    toggled_at: Option<Instant>,
    /// When the window was last shown, until its first frame is drawn.
    shown_at: Option<Instant>,
    /// Frames drawn in the first second after the last show, and their longest gap.
    after_show: Option<(Instant, f64)>,
    /// CPU time of the Slint thread at the window start, in 100 ns units.
    thread_mark: u64,
    /// Durations of the shell ticks and of the renders in this window, in ms.
    ticks_ms: Vec<f64>,
    renders_ms: Vec<f64>,
    /// When the render in progress started.
    render_start: Option<Instant>,
}

/// The notch window and its state; one per process, on the Slint thread.
struct Host {
    view: NotchWindow,
    shell: RefCell<Shell>,
    hwnd: Cell<HWND>,
    place: Cell<Place>,
    region: Cell<Option<Region>>,
    rect: Cell<NotchRect>,
    pacer: Pacer,
    frames: FrameRequest,
    tray: Tray,
    tray_added: Cell<bool>,
    taskbar_created: u32,
    /// Shown by the user (the tray's Hide Notch toggle).
    visible: Cell<bool>,
    /// On screen: visible and not hidden by fullscreen or idle.
    shown: Cell<bool>,
    keyboard: Cell<bool>,
    /// The teleprompter page was showing at the last tick.
    prompter_shown: Cell<bool>,
    press: Cell<Option<Press>>,
    drag: Cell<Option<WindowDrag>>,
    hover: Cell<HoverDue>,
    /// The pointer was in the hover zone at the last poll.
    near: Cell<bool>,
    fullscreen: RefCell<FullscreenAutoHideState>,
    idle: Cell<IdleAutoHideState>,
    /// The window waits for its slide-out to end before it is hidden.
    hiding: Cell<bool>,
    /// The file drag that opened the Clipboard tray, and when it was seen gone.
    drag_opened: Cell<Option<u64>>,
    drag_gone_at: Cell<Option<Instant>>,
    drag_timer: Timer,
    /// The LocalSend hub generation and the id of the offer the notch last opened itself for.
    offer_gen: Cell<Option<u64>>,
    offer_opened: Cell<Option<u64>>,
    /// An offer is waiting for the notch to be free to open.
    offer_retry: Cell<bool>,
    offer_timer: Timer,
    behind: Cell<Behind>,
    behind_timer: Timer,
    /// The display of the last focused window, which overrides the chosen one while the notch follows focus.
    followed: Cell<Option<(RECT, u32)>>,
    follow_timer: Timer,
    capture: Cell<ScreenCaptureActivityGate>,
    hover_timer: Timer,
    /// Polls Caps Lock and the keyboard layout for the pill's notices.
    key_timer: Timer,
    fullscreen_timer: Timer,
    idle_timer: Timer,
    stats: Option<RefCell<Stats>>,
    stats_timer: Timer,
    bench_timer: Timer,
    /// A press on the folded pill is tracked as a swipe or double tap.
    gesturing: Cell<bool>,
    /// The settings' global shortcuts as registered on the window.
    hotkeys: Hotkeys,
    /// The Liquid Glass skin's captured backdrop.
    glass: crate::glass_backdrop::Backdrop,
    /// The Liquid Glass rim stack drawn on the notch body.
    rim: RefCell<crate::glass::RimCache>,
}

/// Dresses the notch window's winit attributes before it exists: never activated on show, no taskbar button, no
/// shadow. Other Slint windows pass through unchanged.
pub(crate) fn window_attributes(
    attrs: winit::window::WindowAttributes,
) -> winit::window::WindowAttributes {
    use winit::platform::windows::WindowAttributesExtWindows;
    if !CREATING.with(Cell::get) {
        return attrs;
    }
    attrs
        .with_active(false)
        .with_skip_taskbar(true)
        .with_undecorated_shadow(false)
        .with_window_level(winit::window::WindowLevel::AlwaysOnTop)
}

/// Records the calling thread as the one whose message loop [`request_quit`] ends.
pub(crate) fn remember_main_thread() {
    // SAFETY: a plain query of the calling thread's id.
    MAIN_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
}

/// Runs tray menu command `command`; Quit closes the notch and ends the main message loop even before the notch
/// exists. Runs on the Slint thread.
pub(crate) fn run_command(command: usize) {
    if command == CMD_QUIT {
        quit();
    } else {
        with_host(|h| h.command(command));
    }
}

/// Asks the notch for a frame. Runs on the Slint thread.
pub(crate) fn request_frame() {
    with_host(|h| h.pacer.request());
}

/// Removes the tray icon and closes the window. Called by the Slint runtime's shutdown.
pub(crate) fn close_for_shutdown() {
    if let Some(host) = NOTCH.with(|n| n.borrow_mut().take()) {
        host.close();
    }
}

fn quit() {
    close_for_shutdown();
    let main = MAIN_THREAD.load(Ordering::Acquire);
    if main != 0 {
        // SAFETY: posting WM_QUIT to the main thread's queue; a dead thread makes the post fail harmlessly.
        unsafe { PostThreadMessageW(main, WM_QUIT, 0, 0) };
    }
}

fn with_host<R>(f: impl FnOnce(&Rc<Host>) -> R) -> Option<R> {
    let host = NOTCH.with(|n| n.borrow().clone())?;
    Some(f(&host))
}

/// What `--notch-stats` and `--notch-bench` ask the notch to measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Measure {
    /// No measuring.
    Off,
    /// Frame, CPU, show and region logs every 5 s.
    Stats,
    /// The stats plus the scripted rest, hide-show and expand-collapse sequence.
    Bench,
}

/// Opens the notch window. Runs on the Slint thread.
///
/// # Errors
/// Returns the reason the window could not be created or shown.
#[allow(
    clippy::too_many_lines,
    reason = "one field per line of the host's state, built in one place"
)]
pub(crate) fn open(measure: Measure) -> Result<(), String> {
    let cfg = live::current();
    let (bounds, dpi) = target_display(&cfg);
    let metrics = crate::metrics_from(&cfg);
    CREATING.with(|c| c.set(true));
    let view = NotchWindow::new();
    CREATING.with(|c| c.set(false));
    let view = view.map_err(|e| e.to_string())?;
    crate::slint_ui::sync_theme(&view);
    crate::slint_ui::sync_notch_look(&view);
    let (w, h) = geometry::window_size_dip(&metrics);
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the window size in DIPs fits in f32"
    )]
    view.window().set_size(LogicalSize::new(w as f32, h as f32));
    let place = target_place(&cfg, &metrics, (bounds, dpi));
    view.window()
        .set_position(WindowPosition::Physical(PhysicalPosition::new(
            place.left, place.top,
        )));
    let shell = Shell::new(&metrics, &cfg);
    let cap = frame_period(crate::widgets::notch_chrome::animation_rate(&cfg));
    let taskbar = wide("TaskbarCreated");
    let host = Rc::new(Host {
        shell: RefCell::new(shell),
        hwnd: Cell::new(std::ptr::null_mut()),
        place: Cell::new(place),
        region: Cell::new(None),
        rect: Cell::new(NotchRect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            radius: 0.0,
        }),
        pacer: Pacer::new(cap, || {
            with_host(|h| h.tick());
        }),
        frames: FrameRequest::new(|| {
            with_host(|h| h.pacer.request());
        }),
        tray: Tray::new(&exe_dir()),
        tray_added: Cell::new(false),
        // SAFETY: `taskbar` is NUL-terminated and outlives the call.
        taskbar_created: unsafe { RegisterWindowMessageW(taskbar.as_ptr()) },
        visible: Cell::new(true),
        shown: Cell::new(true),
        keyboard: Cell::new(false),
        prompter_shown: Cell::new(false),
        press: Cell::new(None),
        drag: Cell::new(None),
        hover: Cell::new(HoverDue::default()),
        near: Cell::new(false),
        fullscreen: RefCell::default(),
        idle: Cell::default(),
        hiding: Cell::new(false),
        drag_opened: Cell::new(None),
        drag_gone_at: Cell::new(None),
        drag_timer: Timer::default(),
        offer_gen: Cell::new(None),
        offer_opened: Cell::new(None),
        offer_retry: Cell::new(false),
        offer_timer: Timer::default(),
        behind: Cell::default(),
        behind_timer: Timer::default(),
        followed: Cell::new(None),
        follow_timer: Timer::default(),
        capture: Cell::default(),
        hover_timer: Timer::default(),
        key_timer: Timer::default(),
        fullscreen_timer: Timer::default(),
        idle_timer: Timer::default(),
        stats: (measure != Measure::Off).then(|| {
            RefCell::new(Stats {
                window_start: Instant::now(),
                cpu_mark: process_cpu_100ns(),
                last_frame: None,
                gaps_ms: Vec::new(),
                tween_ms: Vec::new(),
                last_tweening: false,
                toggled_at: None,
                shown_at: Some(Instant::now()),
                after_show: None,
                thread_mark: thread_cpu_100ns(),
                ticks_ms: Vec::new(),
                renders_ms: Vec::new(),
                render_start: None,
            })
        }),
        stats_timer: Timer::default(),
        hotkeys: Hotkeys::default(),
        bench_timer: Timer::default(),
        gesturing: Cell::new(false),
        glass: crate::glass_backdrop::Backdrop::new(view.as_weak()),
        rim: RefCell::default(),
        view,
    });
    host.shell.borrow_mut().bind(&host.view, &host.frames);
    host.shell.borrow_mut().start_overlays(&cfg);
    wire(&host);
    NOTCH.with(|n| *n.borrow_mut() = Some(Rc::clone(&host)));
    host.view.show().map_err(|e| e.to_string())?;
    native::when_native(host.view.as_weak(), "NOTCH", |hwnd| {
        with_host(|h| h.attach(hwnd));
    });
    if measure == Measure::Bench {
        start_bench();
    }
    log::info("NOTCH", "slint notch opened");
    Ok(())
}

/// `--notch-bench`: the notch rests folded for 12 s, is hidden at 12 s and shown again at 12.5 s (the first frame after
/// a show is timed), then expands and collapses every 1.5 s from 16 s. Programmatic, no synthetic input.
fn start_bench() {
    let set_visible = |on: bool| {
        with_host(|h| {
            h.visible.set(on);
            h.apply_visibility();
        });
    };
    Timer::single_shot(Duration::from_secs(12), move || set_visible(false));
    Timer::single_shot(Duration::from_millis(12_500), move || set_visible(true));
    Timer::single_shot(Duration::from_secs(16), || {
        with_host(|h| {
            h.bench_timer
                .start(TimerMode::Repeated, Duration::from_millis(1500), || {
                    with_host(|h| {
                        let next = !h.shell.borrow().is_expanded();
                        h.set_expanded(next);
                    });
                });
        });
    });
}

/// Connects the shell's bridge callbacks and the stats notifier.
fn wire(host: &Rc<Host>) {
    let bridge = host.view.global::<NotchBridge<'_>>();
    bridge.on_pointer(|kind, button, x, y| {
        with_host(|h| h.pointer(kind.as_str(), button.as_str(), (f64::from(x), f64::from(y))));
    });
    bridge.on_wheel(|dy, _x, _y| {
        // The wheel over the folded pill steps the volume HUD (`Shell::compact_wheel`). A page scrolls with its own
        // `scroll-event`; what reaches here fell outside every page's input areas.
        with_host(|h| h.compact_wheel(dy));
    });
    if host.stats.is_some() {
        let notifier = host.view.window().set_rendering_notifier(|state, _| {
            match state {
                RenderingState::BeforeRendering => with_host(|h| h.render_started()),
                RenderingState::AfterRendering => with_host(|h| h.frame_drawn()),
                _ => None,
            };
        });
        if let Err(e) = notifier {
            log::error(
                "NOTCH-STATS",
                &format!("rendering notifier unavailable: {e:?}"),
            );
        }
        host.stats_timer
            .start(TimerMode::Repeated, STATS_EVERY, || {
                with_host(|h| h.report());
            });
        Timer::single_shot(Duration::from_secs(3), log_region_probe);
    }
}

impl Host {
    /// The native window exists: styles, subclass, capture exclusion, place, tray, live settings and timers.
    fn attach(&self, hwnd: HWND) {
        self.hwnd.set(hwnd);
        apply_styles(hwnd);
        // SAFETY: `hwnd` is the live notch window of this thread; the subclass is removed in `close`.
        if unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0) } == 0 {
            log::error(
                "NOTCH",
                "SetWindowSubclass failed: tray, settings and DPI messages are lost",
            );
        }
        self.place_window();
        // The OLE drop target that feeds drops to the Clipboard page's history.
        pages::clipboard::attach_drop(hwnd.cast());
        crate::clipboard_drop::set_file_drag_open(Some(Box::new(|token| {
            later(move |h| h.open_for_file_drag(token));
        })));
        let cfg = live::current();
        self.sync_capture(&cfg);
        self.sync_tray(&cfg);
        live::subscribe(hwnd);
        super::hotkeys::register(hwnd, &self.hotkeys, &cfg);
        self.sync_timers(&cfg);
        log::info(
            "NOTCH",
            &format!("slint notch hwnd={hwnd:p} exstyle=0x{:x}", ex_style(hwnd)),
        );
        self.pacer.request();
    }

    fn close(&self) {
        let hwnd = self.hwnd.get();
        if self.tray_added.replace(false) {
            self.tray.remove(hwnd);
        }
        self.hover_timer.stop();
        self.key_timer.stop();
        self.fullscreen_timer.stop();
        self.idle_timer.stop();
        self.offer_timer.stop();
        self.follow_timer.stop();
        self.pacer.schedule(Wake::Idle);
        if !hwnd.is_null() {
            super::hotkeys::release(hwnd);
            // Removes the drop target registered in `attach`.
            pages::clipboard::detach_drop(hwnd.cast());
            crate::clipboard_drop::set_file_drag_open(None);
            // SAFETY: removes the subclass this module installed on its own live window.
            unsafe { RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID) };
        }
        self.glass.pause();
        let _ = self.view.hide();
        log::info("NOTCH", "slint notch closed");
    }

    /// One tick: the shell's frame, the region, keyboard focus, then the next tick's schedule.
    fn tick(&self) {
        let started = Instant::now();
        let cfg = live::current();
        let scale = f64::from(self.view.window().scale_factor());
        let size = self.view.window().size();
        let place = self.place.get();
        let cursor = drag::cursor().map_or((-1e4, -1e4), |c| {
            (
                f64::from(c.x - place.left) / scale,
                f64::from(c.y - place.top) / scale,
            )
        });
        let input = FrameIn {
            window_w: f64::from(size.width) / scale,
            cursor,
        };
        let (out, flares) = {
            let mut shell = self.shell.borrow_mut();
            let cx = PageCx {
                ui: &self.view,
                frames: &self.frames,
            };
            let out = shell.frame(&cx, input, &cfg);
            (out, shell.flares())
        };
        let prompter = pages::prompter::shown();
        if self.prompter_shown.replace(prompter) != prompter {
            self.sync_capture(&cfg);
        }
        self.rect.set(out.rect);
        self.after_slide();
        self.sync_glass(&cfg, &out.rect, scale);
        let width_px = i32::try_from(size.width).unwrap_or(i32::MAX);
        let region = geometry::region((width_px, scale), &out.bounds, flares);
        self.apply_region(region);
        self.sync_keyboard();
        self.pacer.schedule(out.wake);
        self.note_tick(started);
    }

    /// Hands the glass backdrop the notch body as drawn, in screen pixels.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "window DIPs times the DPI scale fit in i32"
    )]
    fn sync_glass(&self, cfg: &NotchSettings, rect: &NotchRect, scale: f64) {
        let place = self.place.get();
        let px = |v: f64| (v * scale).round() as i32;
        let top = if self.shell.borrow().round_top() {
            rect.radius
        } else {
            0.0
        };
        let body_h = px(rect.h) + if self.shell.borrow().round_top() { 0 } else { px(rect.radius) };
        self.rim.borrow_mut().sync(
            &self.view.global::<NotchBridge<'_>>(),
            crate::glass::rim_spec(
                cfg,
                u32::try_from(px(rect.w)).unwrap_or(0),
                u32::try_from(body_h).unwrap_or(0),
                rect.radius,
                scale,
            ),
            !self.shell.borrow().runtime().animating(),
        );
        super::screen_rect::publish(self.shown.get().then(|| super::screen_rect::ScreenRect {
            left: place.left + px(rect.x),
            top: place.top + px(rect.y),
            width: px(rect.w),
            height: px(rect.h),
            top_radius: top as f32,
            bottom_radius: rect.radius as f32,
            scale: scale as f32,
        }));
        self.glass.update(crate::glass_backdrop::Target::new(
            cfg,
            self.shown.get() || self.hiding.get(),
            (
                place.left + px(rect.x),
                place.top + px(rect.y),
                px(rect.w),
                px(rect.h),
            ),
            (top, rect.radius),
            scale,
            self.hwnd.get() as isize,
        ));
    }

    /// `--notch-stats`: the tick that started at `started` took this long.
    fn note_tick(&self, started: Instant) {
        if let Some(stats) = &self.stats {
            stats
                .borrow_mut()
                .ticks_ms
                .push(started.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// `--notch-stats`: a render starts.
    fn render_started(&self) {
        if let Some(stats) = &self.stats {
            stats.borrow_mut().render_start = Some(Instant::now());
        }
    }

    /// Clips the window to `region` when it changed (`notch::apply_region`).
    fn apply_region(&self, region: Region) {
        let hwnd = self.hwnd.get();
        if hwnd.is_null() || self.region.get() == Some(region) {
            return;
        }
        // SAFETY: the combined region is handed to the window, which then owns it, or deleted on failure.
        unsafe {
            let combined = union_region(&region);
            if SetWindowRgn(hwnd, combined, 0) == 0 {
                DeleteObject(combined);
                return;
            }
        }
        self.region.set(Some(region));
    }

    /// Places the window on the followed display, else the chosen one (the custom spot's, else the primary one),
    /// centred at the top or at the saved spot, at the display's DPI.
    fn place_window(&self) {
        let cfg = live::current();
        let display = self
            .followed
            .get()
            .filter(|_| cfg.follow_focused_monitor)
            .unwrap_or_else(|| target_display(&cfg));
        let scale = f64::from(display.1) / 96.0;
        let metrics = {
            let mut shell = self.shell.borrow_mut();
            shell.apply_settings(&cfg, scale);
            *shell.metrics()
        };
        let place = target_place(&cfg, &metrics, display);
        let (w, h) = geometry::window_size_dip(&metrics);
        let window = self.view.window();
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the window size in DIPs fits in f32"
        )]
        window.set_size(LogicalSize::new(w as f32, h as f32));
        window.set_position(WindowPosition::Physical(PhysicalPosition::new(
            place.left, place.top,
        )));
        self.place.set(place);
        self.region.set(None);
        self.pacer
            .set_cap(frame_period(crate::widgets::notch_chrome::animation_rate(
                &cfg,
            )));
        log::info(
            "NOTCH",
            &format!(
                "slint placed at {},{} scale {scale} window {w}x{h} dip",
                place.left, place.top
            ),
        );
        self.pacer.request();
    }

    /// Excludes the notch from captures while the teleprompter page shows or Invisible mode is on (`notch::sync_capture`).
    fn sync_capture(&self, cfg: &NotchSettings) {
        // The teleprompter's script stays out of captures; the app's other windows follow Invisible mode only.
        let excluded = cfg.invisible_mode || pages::prompter::shown();
        let affinity = if excluded {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        // SAFETY: `hwnd` is the live notch window.
        if unsafe { SetWindowDisplayAffinity(self.hwnd.get(), affinity) } == 0 {
            log::error(
                "NOTCH",
                "SetWindowDisplayAffinity failed; the notch may show in captures",
            );
        }
        crate::app_window::set_invisible(cfg.invisible_mode);
    }

    /// Adds the tray icon unless Invisible mode is on, and removes it while it is.
    fn sync_tray(&self, cfg: &NotchSettings) {
        let want = !cfg.invisible_mode;
        if want == self.tray_added.get() {
            return;
        }
        if want {
            let added = self.tray.add(self.hwnd.get());
            if !added {
                log::error("TRAY", "Shell_NotifyIconW(NIM_ADD) failed (slint notch)");
            }
            self.tray_added.set(added);
        } else {
            self.tray.remove(self.hwnd.get());
            self.tray_added.set(false);
        }
    }

    /// Arms the hover, fullscreen and idle timers the settings ask for.
    fn sync_timers(&self, cfg: &NotchSettings) {
        if cfg.clipboard_localsend {
            if !self.offer_timer.running() {
                self.offer_timer.start(TimerMode::Repeated, OFFER_POLL, || {
                    with_host(|h| h.offer_tick());
                });
            }
        } else {
            self.offer_timer.stop();
        }
        if hover::wanted(cfg) {
            if !self.hover_timer.running() {
                self.hover_timer.start(TimerMode::Repeated, HOVER_POLL, || {
                    with_host(|h| h.hover_tick());
                });
            }
        } else {
            self.hover_timer.stop();
        }
        if cfg.pill_key_notices {
            if !self.key_timer.running() {
                self.key_timer.start(TimerMode::Repeated, KEY_POLL, || {
                    with_host(|h| {
                        if crate::key_notice::poll() {
                            h.pacer.request();
                        }
                    });
                });
            }
        } else if self.key_timer.running() {
            self.key_timer.stop();
            crate::key_notice::reset();
        }
        if autohide::fullscreen_wanted(cfg) {
            if !self.fullscreen_timer.running() {
                self.fullscreen_timer
                    .start(TimerMode::Repeated, FULLSCREEN_POLL, || {
                        with_host(|h| h.fullscreen_tick(false));
                    });
            }
        } else {
            self.fullscreen_timer.stop();
        }
        if cfg.enable_idle_auto_hide {
            if !self.idle_timer.running() {
                self.idle_timer.start(TimerMode::Repeated, IDLE_POLL, || {
                    with_host(|h| h.idle_tick());
                });
            }
        } else {
            self.idle_timer.stop();
        }
        if cfg.stay_behind_windows {
            if !self.behind_timer.running() {
                self.behind_timer
                    .start(TimerMode::Repeated, BEHIND_POLL, || {
                        with_host(|h| h.behind_tick());
                    });
            }
        } else {
            self.behind_timer.stop();
            // Without the setting the notch lives on top again.
            let old = self.behind.replace(Behind::default());
            if !old.promoted {
                self.set_layer(true);
            }
            if old.demoting || old.promoting {
                // Mid-slide: nothing will finish it any more, so bring the notch back.
                self.set_slide(true, true);
            }
        }
        if cfg.follow_focused_monitor {
            if !self.follow_timer.running() {
                self.follow_timer
                    .start(TimerMode::Repeated, FOLLOW_POLL, || {
                        with_host(|h| h.follow_tick());
                    });
            }
        } else {
            self.follow_timer.stop();
            self.followed.set(None);
        }
        self.fullscreen_tick(true);
        self.idle_tick();
    }

    /// Moves the resting notch to the monitor of the focused window. This app's windows, the desktop and the taskbar
    /// do not count.
    fn follow_tick(&self) {
        if !self.shown.get() || self.drag.get().is_some() {
            return;
        }
        {
            let shell = self.shell.borrow();
            if !shell.is_resting() || shell.overlay_blocks() {
                return;
            }
        }
        // SAFETY: a plain query.
        let focused = unsafe { GetForegroundWindow() };
        if focused.is_null() {
            return;
        }
        let mut pid = 0u32;
        // SAFETY: plain queries; `pid` is a valid out-pointer.
        let own = unsafe {
            GetWindowThreadProcessId(focused, &raw mut pid);
            pid == GetCurrentProcessId()
        };
        if own
            || matches!(
                autohide::class_name(focused).as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            )
        {
            return;
        }
        let Some(under) = drag::display_under(focused) else {
            return;
        };
        let (now, _) = self
            .followed
            .replace(Some(under))
            .unwrap_or_else(|| target_display(&live::current()));
        let next = under.0;
        if (now.left, now.top, now.right, now.bottom)
            != (next.left, next.top, next.right, next.bottom)
        {
            self.place_window();
        }
    }

    /// Lets the window take the keyboard while the active page wants it, and gives the no-activate style back after
    /// (`notch::set_keyboard`).
    fn sync_keyboard(&self) {
        let want = self.shown.get() && self.shell.borrow().wants_keys();
        if self.keyboard.replace(want) == want {
            return;
        }
        let hwnd = self.hwnd.get();
        let flag = WS_EX_NOACTIVATE as isize;
        // SAFETY: the window is live; its extended style is read and written back on its UI thread.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(
                hwnd,
                GWL_EXSTYLE,
                if want { style & !flag } else { style | flag },
            );
            if want {
                SetForegroundWindow(hwnd);
                SetFocus(hwnd);
            }
        }
        log::info("NOTCH", &format!("keyboard={want} (slint)"));
    }

    /// Starts expanding or collapsing, then ticks.
    fn set_expanded(&self, expanded: bool) {
        if expanded {
            crate::controls::pin::capture_foreground();
        }
        let cfg = live::current();
        if self.shell.borrow_mut().set_expanded(expanded, &cfg) {
            if let Some(stats) = &self.stats {
                stats.borrow_mut().toggled_at = Some(Instant::now());
            }
            self.pacer.request();
        }
    }

    /// The page point of window point `w` (DIPs) and whether the notch is open.
    fn page_point(&self, w: (f64, f64)) -> ((f32, f32), bool) {
        let shell = self.shell.borrow();
        (shell.page_point(&self.rect.get(), w), shell.is_expanded())
    }

    /// Routes a pointer event from the shell's input areas (window DIPs).
    fn pointer(&self, kind: &str, button: &str, w: (f64, f64)) {
        match (kind, button) {
            ("down", "left") => self.left_down(w),
            ("move", _) => self.pointer_move(w),
            ("up", "left") => self.left_up(w),
            ("up", "right") => self.right_up(w),
            ("cancel", _) => {
                match self.press.take() {
                    Some(Press::Card) => {
                        self.shell.borrow_mut().overlay_cancel();
                        self.pacer.request();
                    }
                    Some(Press::Tab(_)) => {
                        self.shell.borrow_mut().nav_cancel();
                        self.pacer.request();
                    }
                    Some(Press::Body) | None => {}
                }
                if self.gesturing.take() {
                    self.shell.borrow_mut().gesture_cancel();
                    self.pacer.request();
                }
                self.end_drag();
            }
            ("down", "middle") => self.middle_click(),
            _ => {}
        }
    }

    /// The wheel over the folded pill: Slint's logical-pixel delta becomes `WM_MOUSEWHEEL` units (60 px a notch there,
    /// 120 here).
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a wheel delta in logical pixels fits in i32"
    )]
    fn compact_wheel(&self, dy: f32) {
        if live::current().enable_hover_expand {
            return;
        }
        let raw = (dy * 2.0).round() as i32;
        if raw != 0 && self.shell.borrow_mut().compact_wheel(raw) {
            self.pacer.request();
        }
    }

    /// The middle button toggles play/pause with gesture controls on (C# `NotchWrapper_PreviewMouseDown`).
    fn middle_click(&self) {
        if !live::current().enable_gesture_controls {
            return;
        }
        self.shell.borrow_mut().middle_click();
        self.pacer.request();
    }

    fn left_down(&self, w: (f64, f64)) {
        // A banner card takes the press (a swipe or a click), and the notch window stays put.
        if self.shell.borrow_mut().overlay_press(w) {
            self.press.set(Some(Press::Card));
            self.pacer.request();
            return;
        }
        let (p, expanded) = self.page_point(w);
        if expanded {
            let extra = self.view.global::<NotchBridge<'_>>().get_label_extra();
            let tab = self.shell.borrow().tab_at(p, extra);
            if let Some(index) = tab {
                self.shell.borrow_mut().nav_press(index, p.0);
                self.press.set(Some(Press::Tab(index)));
                return;
            }
        }
        self.press.set(Some(Press::Body));
        let cfg = live::current();
        if cfg.allow_notch_dragging
            && let Some(start) = drag::cursor()
        {
            self.drag.set(Some(WindowDrag {
                start,
                origin: self.place.get(),
                moved: false,
            }));
        } else if !cfg.allow_notch_dragging
            && self
                .shell
                .borrow_mut()
                .gesture_begin(w, cfg.enable_gesture_controls)
        {
            // Dragging the window wins over gestures, as in the C# `NotchBorder_MouseLeftButtonDown`.
            self.gesturing.set(true);
        }
    }

    fn pointer_move(&self, w: (f64, f64)) {
        match self.press.get() {
            Some(Press::Tab(_)) => {
                let (p, _) = self.page_point(w);
                if self.shell.borrow_mut().nav_move(p.0) {
                    self.pacer.request();
                }
            }
            Some(Press::Body) if self.gesturing.get() => {
                let outcome = self.shell.borrow_mut().gesture_move(w);
                if outcome == Outcome::Down {
                    self.set_expanded(true);
                    self.shell.borrow_mut().set_view(NotchView::Secondary);
                }
                self.pacer.request();
            }
            Some(Press::Body) => self.step_drag(),
            Some(Press::Card) if self.shell.borrow_mut().overlay_move(w) => self.pacer.request(),
            Some(Press::Card) | None => {}
        }
    }

    /// Moves the window with the cursor once the press passed 3 DIPs (`notch::drag::step`).
    fn step_drag(&self) {
        let (Some(mut d), Some(now)) = (self.drag.get(), drag::cursor()) else {
            return;
        };
        let (dx, dy) = (now.x - d.start.x, now.y - d.start.y);
        let slop = 3.0 * f64::from(self.view.window().scale_factor());
        if !d.moved && f64::from(dx).abs() <= slop && f64::from(dy).abs() <= slop {
            return;
        }
        d.moved = true;
        self.drag.set(Some(d));
        let place = Place {
            left: d.origin.left + dx,
            top: d.origin.top + dy,
        };
        // SAFETY: moves this window on its UI thread, leaving its size and z-order alone.
        unsafe {
            SetWindowPos(
                self.hwnd.get(),
                std::ptr::null_mut(),
                place.left,
                place.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.place.set(place);
    }

    /// Ends a window drag; returns whether the window moved (then the press is not a click). Stores the spot.
    fn end_drag(&self) -> bool {
        let Some(d) = self.drag.take() else {
            return false;
        };
        if d.moved {
            // The dropped spot's display wins until the focus is polled again.
            self.followed.set(None);
            let place = self.place.get();
            let width = i32::try_from(self.view.window().size().width).unwrap_or(0);
            drag::store_spot(place.left, place.top, width);
        }
        d.moved
    }

    fn left_up(&self, w: (f64, f64)) {
        let press = self.press.take();
        if let Some(Press::Card) = press {
            self.shell.borrow_mut().overlay_release(&self.rect.get(), w);
            self.pacer.request();
            return;
        }
        if let Some(Press::Tab(index)) = press {
            if self.shell.borrow_mut().nav_release(index) {
                self.pacer.request();
            }
            return;
        }
        if self.gesturing.take() {
            let (outcome, swiped) = self.shell.borrow_mut().gesture_end(w);
            self.pacer.request();
            if swiped || outcome == Outcome::DoubleTap {
                return;
            }
        }
        if self.end_drag() {
            return;
        }
        self.click(w);
    }

    /// A click on the notch: the gear opens settings, the pin toggles, the open body collapses (unless pinned), the
    /// folded pill expands (`notch::on_click`, `click_page`, `status::press`).
    #[allow(
        clippy::too_many_lines,
        reason = "the folded pill's presses and each status control stay together"
    )]
    fn click(&self, w: (f64, f64)) {
        // Clicks are ignored while the greeting or a banner plays.
        if self.shell.borrow().overlay_blocks() {
            return;
        }
        let (p, expanded) = self.page_point(w);
        if !expanded {
            // A press on the folded pill makes the volume wheel pause. The voice Stop, meeting mic and artwork
            // controls keep the pill folded.
            self.shell.borrow().suppress_compact_wheel();
            let rect = self.rect.get();
            let local = ((w.0 - rect.x) as f32, (w.1 - rect.y) as f32);
            let size = (rect.w as f32, rect.h as f32);
            let gestures = live::current().enable_gesture_controls;
            let (stopped, muted_toggled, joined, keeps) = {
                let shell = self.shell.borrow();
                let stopped = Shell::click_recording(local, size);
                let muted_toggled = shell.click_meeting(local, size);
                let joined = shell.click_event(local);
                (
                    stopped,
                    muted_toggled,
                    joined,
                    shell.artwork_keeps_folded(local, size, gestures),
                )
            };
            if stopped || muted_toggled || joined {
                self.pacer.request();
            } else if !keeps {
                self.set_expanded(true);
            }
            return;
        }
        let (gear, pin_hit) = {
            let shell = self.shell.borrow();
            (shell.gear_hit(p), shell.pin_hit(p))
        };
        let (battery, update) = {
            let shell = self.shell.borrow();
            (shell.press_battery(p), shell.update_hit(p))
        };
        if battery {
            return;
        }
        if update {
            crate::notch::status::update_clicked();
            self.pacer.request();
            return;
        }
        if gear {
            log::info("NOTCH", "settings gear pressed (slint)");
            app_settings::open_settings("");
        } else if pin_hit {
            pin::toggle();
            self.pacer.request();
        } else if !pin::held_open() {
            self.set_expanded(false);
        }
    }

    /// Right button: the gear opens settings too (`status::gear_press`). A banner on screen is dismissed.
    fn right_up(&self, w: (f64, f64)) {
        if self.shell.borrow_mut().overlay_dismiss() {
            log::info("NOTIFY", "dismissed by right click (slint)");
            self.pacer.request();
            return;
        }
        let (p, expanded) = self.page_point(w);
        if expanded && self.shell.borrow().gear_hit(p) {
            app_settings::open_settings("");
        }
    }

    /// The hover poll: expands after the hover delay and collapses after the pointer left (`notch::hover::tick`).
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::too_many_lines,
        reason = "hover delays and a monotonic ms clock fit their integer types; the steps of `hover::tick` stay together"
    )]
    fn hover_tick(&self) {
        let cfg = live::current();
        let Some(cursor) = drag::cursor() else {
            return;
        };
        let rect = self.rect.get();
        let place = self.place.get();
        let scale = f64::from(self.view.window().scale_factor());
        let (out, near, now, expanded, animating, view) = {
            let mut shell = self.shell.borrow_mut();
            let top = shell.metrics().top_offset_dip();
            let rt = shell.runtime_mut();
            let bounds = (
                f64::from(place.left) + rect.x * scale,
                f64::from(place.top) + top * scale,
                rect.w * scale,
                rect.h * scale,
            );
            rt.hover.update_bounds(bounds);
            let now = rt.now_ms();
            let (x, y) = (f64::from(cursor.x), f64::from(cursor.y));
            let out = rt.hover.step(x, y, now as i64);
            let near = rt.hover.is_in_hover_zone(x, y);
            (out, near, now, rt.is_expanded(), rt.animating(), shell.view())
        };
        // The folded pill rests at one tick a second; the pointer over it still grows it, and lets it shrink, at this
        // poll's pace.
        let was_near = self.near.replace(near);
        if !expanded && (near || was_near || out.leave_edge) {
            self.pacer.request();
        }
        let mut due = self.hover.get();
        if !cfg.enable_hover_expand {
            // Hover expansion switched off while one was pending: it must not fire after the switch.
            due.expand_at = None;
        }
        if out.enter_edge {
            due.collapse_at = None;
            if cfg.enable_hover_expand {
                due.expand_at = Some(now + f64::from(cfg.hover_expand_delay));
            }
        }
        // A leave during the expand tween (the notch opened under a drag or a click) still schedules the collapse; it
        // fires once the tween ends.
        let collapsible = expanded && view != NotchView::Secondary;
        if out.leave_edge {
            due.expand_at = None;
            if !cfg.disable_mouse_leave_auto_close && !pin::held_open() && collapsible {
                due.collapse_at = Some(now + f64::from(cfg.hover_collapse_delay));
            }
        }
        // A banner, the greeting or a timer completion on screen also blocks (`hover::blocked`).
        let blocked = !self.shown.get()
            || super::pages::timer::completion_active()
            || self.shell.borrow().overlay_blocks();
        if due.expand_at.is_some_and(|at| now >= at) {
            due.expand_at = None;
            if !blocked && !expanded {
                self.set_expanded(true);
            }
        }
        if !animating && due.collapse_at.is_some_and(|at| now >= at) {
            due.collapse_at = None;
            if collapsible && !pin::held_open() {
                self.set_expanded(false);
            }
        }
        self.hover.set(due);
        self.hover_timer
            .set_interval(Duration::from_millis(out.next_delay_ms.max(16) as u64));
    }

    /// Whether the window should be on screen: shown by the user and not hidden by fullscreen or idle.
    fn wanted_shown(&self) -> bool {
        self.visible.get() && !self.fullscreen.borrow().hidden && !self.idle.get().hidden
    }

    /// Shows or hides the window to match [`Self::wanted_shown`]. A closed notch slides in and out of the screen
    /// (C# `ApplyNotchVisibilityState`: a 350 ms reveal, a 250 ms exit) and the window is hidden once the slide ends;
    /// an open one collapses and goes at once. The native show keeps Slint's window alive and reapplies the styles
    /// (`autohide::apply_visibility`).
    fn apply_visibility(&self) {
        let want = self.wanted_shown();
        if self.shown.replace(want) == want {
            return;
        }
        let expanded = self.shell.borrow().is_expanded();
        if !want && expanded {
            self.set_expanded(false);
        }
        let hwnd = self.hwnd.get();
        let animate = !expanded;
        self.set_slide(want, animate);
        if !want && animate {
            // The slide-out runs first; `after_slide` hides the window when it ends.
            self.hiding.set(true);
            self.pacer.request();
            log::info("NOTCH", "visible=false (sliding)");
            return;
        }
        self.hiding.set(false);
        // SAFETY: the window is live.
        unsafe { ShowWindow(hwnd, if want { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        if want {
            apply_styles(hwnd);
            if !self.behind.get().promoted {
                self.set_layer(false);
            }
            if let Some(stats) = &self.stats {
                stats.borrow_mut().shown_at = Some(Instant::now());
            }
            self.pacer.request();
        } else {
            self.glass.pause();
        }
        log::info("NOTCH", &format!("visible={want} (slint)"));
    }

    /// Slides the notch in or out of the screen, or jumps when `animate` is off.
    fn set_slide(&self, shown: bool, animate: bool) {
        let mut shell = self.shell.borrow_mut();
        let metrics = *shell.metrics();
        shell.runtime_mut().set_shown(shown, animate, &metrics);
    }

    /// Finishes what a slide-out was for once the notch is off the screen: hides the window, or sends it behind
    /// the windows (stay-behind demotion).
    fn after_slide(&self) {
        if !self.shell.borrow().runtime().is_hidden() {
            return;
        }
        if self.hiding.replace(false) {
            // SAFETY: the window is live.
            unsafe { ShowWindow(self.hwnd.get(), SW_HIDE) };
            log::info("NOTCH", "visible=false (slint)");
        }
        let mut behind = self.behind.get();
        if behind.demoting {
            behind.demoting = false;
            behind.promoted = false;
            self.behind.set(behind);
            self.set_layer(false);
            // It rests behind the windows, fully drawn.
            self.set_slide(true, false);
            self.pacer.request();
        }
    }

    /// Puts the window on top of every window, or on the desktop layer, behind them.
    fn set_layer(&self, top: bool) {
        let hwnd = self.hwnd.get();
        let after = if top {
            HWND_TOPMOST
        } else {
            vnotch_rust::sys::m04::desktop_probe::get_desktop_layer_insert_after(hwnd as isize as i64)
                as isize as HWND
        };
        // SAFETY: `hwnd` is the live notch window; a plain z-order change.
        unsafe {
            SetWindowPos(
                hwnd,
                after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// Whether a window of another app covers the notch's window (`IsNotchObscuredByAnyWindow`).
    fn obscured(&self) -> bool {
        vnotch_rust::sys::m04::desktop_probe::desktop_edge_probe_notch_obscured(
            self.hwnd.get() as isize,
        )
    }

    /// Whether the notch must come above the windows (the pointer touches the screen's top edge over it, it is open
    /// or moving, a banner or the greeting shows, a capture tool runs, or one of this app's windows holds the
    /// foreground) and whether it must stay there (the same, or the pointer over it): C#
    /// `IsDesktopNotchInteractionActive`.
    fn behind_inputs(&self) -> (bool, bool) {
        let Some(c) = drag::cursor() else {
            return (false, false);
        };
        let rect = self.rect.get();
        let place = self.place.get();
        let scale = f64::from(self.view.window().scale_factor());
        let cfg = live::current();
        let edge = vnotch_core::platform::is_in_top_edge_reveal_zone(
            vnotch_core::platform::TopEdgeZoneInput {
                notch_left: f64::from(place.left) + rect.x * scale,
                notch_top: f64::from(place.top) + rect.y * scale,
                notch_width: rect.w * scale,
                notch_height: rect.h * scale,
                hover_zone_margin: cfg.hover_zone_margin,
                px: f64::from(c.x),
                py: f64::from(c.y),
            },
        );
        let over = self.pointer_in_reveal_zone();
        let open = {
            let shell = self.shell.borrow();
            shell.is_expanded() || !shell.is_resting() || shell.overlay_blocks()
        };
        let mut pid = 0u32;
        // SAFETY: plain queries; `pid` is a valid out-pointer.
        let own = unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &raw mut pid);
            pid == GetCurrentProcessId()
        };
        let frozen = self.capture_protected(Self::ticks());
        let lift = edge || open || own || frozen;
        (lift, lift || over)
    }

    /// The stay-behind poll: lifts the notch above the windows at the top edge and lowers it after it idled.
    fn behind_tick(&self) {
        let mut behind = self.behind.get();
        if behind.demoting && self.shell.borrow().runtime().wants_shown() {
            // A reveal reversed the slide-out.
            behind.demoting = false;
            self.behind.set(behind);
        }
        if behind.demoting || behind.promoting || !self.shown.get() {
            return;
        }
        let (lift, keep) = self.behind_inputs();
        if !behind.promoted {
            if lift {
                self.promote();
            }
            return;
        }
        if keep {
            behind.idle_since = None;
            self.behind.set(behind);
            return;
        }
        let now = Self::ticks();
        let since = *behind.idle_since.get_or_insert(now);
        self.behind.set(behind);
        if now - since >= BEHIND_DEMOTE_AFTER_MS {
            self.demote();
        }
    }

    /// Brings the notch above the windows; when one covers it, it is lifted while faded out and slides in.
    fn promote(&self) {
        let mut behind = self.behind.get();
        behind.idle_since = None;
        if self.obscured() {
            behind.promoting = true;
            self.behind.set(behind);
            self.set_slide(false, false);
            self.pacer.request();
            Timer::single_shot(BEHIND_LIFT_DELAY, || {
                with_host(|h| {
                    h.set_layer(true);
                    let mut behind = h.behind.get();
                    behind.promoting = false;
                    behind.promoted = true;
                    h.behind.set(behind);
                    h.set_slide(true, true);
                    h.pacer.request();
                });
            });
        } else {
            behind.promoted = true;
            self.behind.set(behind);
            self.set_layer(true);
        }
    }

    /// Sends the idle notch behind the windows; when one covers it, it slides out first.
    fn demote(&self) {
        let mut behind = self.behind.get();
        behind.idle_since = None;
        if self.obscured() {
            behind.demoting = true;
            self.behind.set(behind);
            self.set_slide(false, true);
            self.pacer.request();
        } else {
            behind.promoted = false;
            self.behind.set(behind);
            self.set_layer(false);
        }
    }

    /// Monotonic milliseconds, as the auto-hide state machines take them.
    fn ticks() -> i64 {
        // SAFETY: a plain monotonic clock read.
        let ms = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
        i64::try_from(ms).unwrap_or(i64::MAX)
    }

    /// Whether a screen-capture tool is active, with the one-second handoff.
    fn capture_protected(&self, now: i64) -> bool {
        let mut gate = self.capture.get();
        let protected = gate.update(autohide::capture_observed(), now);
        self.capture.set(gate);
        protected
    }

    /// Evaluates the fullscreen hide (`autohide::fullscreen_tick`).
    fn fullscreen_tick(&self, force: bool) {
        let cfg = live::current();
        let policy = FullscreenHidePolicy {
            hide_on_exclusive: cfg.hide_on_exclusive_fullscreen,
            hide_on_windowed: cfg.hide_on_windowed_fullscreen,
        };
        let now = Self::ticks();
        let kind = if policy.hide_on_exclusive || policy.hide_on_windowed {
            autohide::covering_kind(self.hwnd.get())
        } else {
            FullscreenType::None
        };
        let frozen = self.capture_protected(now);
        let suppressed =
            self.shell.borrow().view() == NotchView::Secondary || pages::prompter::rolling();
        let out = self.fullscreen.borrow_mut().evaluate(FullscreenEvalParams {
            fullscreen_type: kind,
            policy,
            suppressed,
            frozen,
            force,
            caller_hidden_override: None,
            now_ms: now,
        });
        if out.changed {
            self.apply_visibility();
        }
    }

    /// Advances the idle hide (`autohide::idle_tick`).
    fn idle_tick(&self) {
        let cfg = live::current();
        let now = Self::ticks();
        let frozen = self.capture_protected(now);
        // Greeting, banner, timer completion, music, dictation and a running timer keep it from idling.
        let empty = !frozen
            && !self.pointer_in_reveal_zone()
            && self.shell.borrow().is_resting()
            && !super::pages::timer::completion_active()
            && !super::pages::timer::is_running()
            && !self.shell.borrow().overlay_blocks()
            && !self.shell.borrow().keeps_awake();
        let mut idle = self.idle.get();
        let out = idle.step(
            i64::from(cfg.idle_auto_hide_delay),
            now,
            IdleHideStepFlags {
                enabled: cfg.enable_idle_auto_hide,
                frozen,
                empty_and_idle: empty,
                caller_hidden_override: None,
            },
        );
        self.idle.set(idle);
        if out.changed {
            self.apply_visibility();
        }
    }

    /// Whether the pointer is over the folded notch or the strip above it (`IsPointInIdleRevealZone`).
    fn pointer_in_reveal_zone(&self) -> bool {
        let Some(c) = drag::cursor() else {
            return false;
        };
        let rect = self.rect.get();
        let place = self.place.get();
        let scale = f64::from(self.view.window().scale_factor());
        let left = f64::from(place.left) + rect.x * scale;
        let top = f64::from(place.top);
        let bottom = top + (rect.y + rect.h) * scale;
        let (x, y) = (f64::from(c.x), f64::from(c.y));
        (left..=left + rect.w * scale).contains(&x) && (top..=bottom).contains(&y)
    }

    /// Re-reads the live settings (`notch::apply_live`): geometry, tabs, hover, capture, tray and auto-hide.
    fn apply_live(&self) {
        let cfg = live::current();
        self.place_window();
        self.sync_capture(&cfg);
        self.sync_tray(&cfg);
        crate::speech::apply_settings(&cfg);
        super::hotkeys::apply(self.hwnd.get(), &self.hotkeys, &cfg);
        self.sync_timers(&cfg);
        log::info("NOTCH", "live settings applied (slint)");
    }

    /// Runs the global shortcut `id` that fired (`notch::hotkey::on_hotkey`).
    fn hotkey(&self, id: i32) {
        match hotkey::action(id) {
            Action::Clipboard => self.toggle_view(NotchView::Secondary),
            Action::Invisible => commands::toggle_invisible(),
            Action::PlainPaste => crate::clipboard_feed::paste_plain_clipboard(),
            Action::Speech => crate::speech::toggle(&live::current()),
            Action::SpeechPtt => crate::speech::push_to_talk(&live::current()),
            Action::Notes => self.toggle_view(NotchView::Notes),
            Action::Spotlight => crate::spotlight_ui::toggle(),
            Action::Capture(id) => crate::capture::hotkeys::on_hotkey(id),
        }
    }

    /// A file drag entered the notch where no page takes it: opens the LocalSend page so the files can be dropped on a
    /// device, or, while LocalSend is off or its tab is hidden, the Clipboard tray that stores them (C#
    /// `DragDrop.cs`). A tray the drag opened closes 150 ms after the drag left without a drop on the notch.
    fn open_for_file_drag(&self, token: u64) {
        let view = {
            let shell = self.shell.borrow();
            if !crate::clipboard_drop::file_drag_live(token)
                || !self.shown.get()
                || shell.overlay_blocks()
            {
                return;
            }
            let send = shell.has_tab(NotchView::LocalSend) && live::baseline().clipboard_localsend;
            let view = if send {
                NotchView::LocalSend
            } else if shell.has_tab(NotchView::Secondary) {
                NotchView::Secondary
            } else {
                return;
            };
            if shell.is_expanded() && shell.view() == view {
                return;
            }
            view
        };
        if view == NotchView::Secondary {
            let was_open = self.shell.borrow().is_expanded();
            if !was_open {
                self.drag_opened.set(Some(token));
                self.drag_timer
                    .start(TimerMode::Repeated, Duration::from_millis(50), || {
                        with_host(|h| h.drag_close_tick());
                    });
            }
        }
        let mut due = self.hover.get();
        due.collapse_at = None;
        self.hover.set(due);
        self.set_expanded(true);
        self.shell.borrow_mut().set_view(view);
        self.pacer.request();
    }

    fn offer_gate(&self) -> OfferGate {
        let shell = self.shell.borrow();
        let there = shell.is_expanded() && shell.view() == NotchView::LocalSend;
        if !live::baseline().clipboard_localsend || !shell.has_tab(NotchView::LocalSend) || there {
            return OfferGate::Skip;
        }
        let typing = shell.is_expanded() && shell.wants_keys();
        if self.shown.get()
            && !shell.overlay_blocks()
            && !pages::timer::completion_active()
            && !typing
        {
            OfferGate::Open
        } else {
            OfferGate::Wait
        }
    }

    /// An offer from a LocalSend device waits for an answer: opens the notch on the LocalSend page once for that offer,
    /// so the user can answer. While the notch cannot open (hidden, a banner on screen, a text field in use on another
    /// page) it is tried again at the next poll; the folded pill shows it meanwhile.
    fn offer_tick(&self) {
        let hub = crate::localsend::hub::hub();
        let generation = hub.generation();
        let changed = self.offer_gen.replace(Some(generation)) != Some(generation);
        if !changed && !self.offer_retry.get() {
            return;
        }
        self.offer_retry.set(false);
        let Some(key) = pages::localsend_incoming::answer_key(&hub.snapshot()) else {
            return;
        };
        if self.offer_opened.get() == Some(key) {
            return;
        }
        match self.offer_gate() {
            OfferGate::Wait => self.offer_retry.set(true),
            OfferGate::Skip => self.offer_opened.set(Some(key)),
            OfferGate::Open => {
                self.offer_opened.set(Some(key));
                let mut due = self.hover.get();
                due.collapse_at = None;
                self.hover.set(due);
                self.set_expanded(true);
                self.shell.borrow_mut().set_view(NotchView::LocalSend);
                self.pacer.request();
            }
        }
    }

    /// Closes the tray a file drag opened once the drag is gone, the pointer is off the notch and 150 ms passed.
    fn drag_close_tick(&self) {
        let Some(token) = self.drag_opened.get() else {
            self.drag_timer.stop();
            return;
        };
        if crate::clipboard_drop::file_drag_live(token) {
            self.drag_gone_at.set(None);
            return;
        }
        let now = Instant::now();
        let gone = self.drag_gone_at.get().unwrap_or(now);
        self.drag_gone_at.set(Some(gone));
        if now.duration_since(gone) < Duration::from_millis(150) {
            return;
        }
        self.drag_timer.stop();
        self.drag_opened.set(None);
        self.drag_gone_at.set(None);
        let still_tray = {
            let shell = self.shell.borrow();
            shell.is_expanded() && shell.view() == NotchView::Secondary
        };
        if still_tray && !self.pointer_in_reveal_zone() && !pin::held_open() {
            self.set_expanded(false);
        }
    }

    /// The Clipboard and Notes shortcuts: shows the notch if hidden, then opens `view`, or collapses the notch when
    /// `view` is already open (`notch::hotkey::toggle_clipboard`, `toggle_notes`).
    fn toggle_view(&self, view: NotchView) {
        {
            let shell = self.shell.borrow();
            if shell.overlay_blocks() || shell.runtime().animating() {
                return;
            }
        }
        if !self.visible.get() {
            self.visible.set(true);
            self.apply_visibility();
        }
        if !self.shown.get() {
            return;
        }
        let open = {
            let shell = self.shell.borrow();
            shell.is_expanded() && shell.view() == view
        };
        if open {
            self.set_expanded(false);
        } else {
            self.set_expanded(true);
            self.shell.borrow_mut().set_view(view);
            self.pacer.request();
        }
    }

    /// Runs a tray menu command (`notch::on_command`, `commands::run`).
    #[allow(clippy::too_many_lines, reason = "one arm per tray command")]
    fn command(&self, id: usize) {
        match id {
            CMD_QUIT => quit(),
            CMD_SETTINGS => app_settings::open_settings(""),
            CMD_WHATS_NEW => {
                if let Err(e) = changelog_window::open() {
                    log::error("TRAY", &e);
                }
            }
            CMD_CHECK_UPDATES => crate::notch::check_for_updates(),
            CMD_RESTART => settings_ui::restart_application(),
            CMD_INVISIBLE => commands::toggle_invisible(),
            CMD_HIDE_FULLSCREEN => commands::toggle_hide_fullscreen(),
            CMD_TOGGLE => {
                self.visible.set(!self.visible.get());
                self.apply_visibility();
            }
            CMD_EXPAND => {
                if !self.visible.get() {
                    self.visible.set(true);
                    self.apply_visibility();
                }
                self.set_expanded(true);
            }
            CMD_RESET => {
                let cfg = live::current();
                if cfg.custom_notch_position.is_some() {
                    if let Err(e) = live::apply_change(|s| s.custom_notch_position = None) {
                        log::error("NOTCH", &e);
                    }
                }
                self.place_window();
            }
            _ => {}
        }
    }

    fn tray_menu(&self) {
        Tray::show_menu(
            self.hwnd.get(),
            MenuState {
                visible: self.visible.get(),
                invisible: live::current().invisible_mode,
            },
        );
    }

    /// The window region's bounding box in window pixels (`GetWindowRgn` + `GetRgnBox`), for the click-through check.
    fn region_box(&self) -> Option<RECT> {
        // SAFETY: a scratch region receives a copy of the window's region and is deleted before returning.
        unsafe {
            let rgn = CreateRectRgn(0, 0, 0, 0);
            let kind = GetWindowRgn(self.hwnd.get(), rgn);
            let mut rect: RECT = zeroed();
            let ok = kind != 0 && GetRgnBox(rgn, &raw mut rect) != 0;
            DeleteObject(rgn);
            ok.then_some(rect)
        }
    }

    /// `--notch-stats`: one frame was drawn.
    fn frame_drawn(&self) {
        let Some(stats) = &self.stats else {
            return;
        };
        let tweening = self
            .shell
            .try_borrow()
            .is_ok_and(|shell| shell.runtime().animating());
        let mut s = stats.borrow_mut();
        let now = Instant::now();
        if let Some(start) = s.render_start.take() {
            s.renders_ms.push((now - start).as_secs_f64() * 1000.0);
        }
        if let Some(prev) = s.last_frame.replace(now) {
            let gap = (now - prev).as_secs_f64() * 1000.0;
            s.gaps_ms.push(gap);
            // Only gaps with both ends inside the same tween count (not the rest-to-tween gap).
            if tweening && s.last_tweening {
                s.tween_ms.push(gap);
            }
            if let Some((since, longest)) = s.after_show
                && now - since < Duration::from_secs(1)
            {
                s.after_show = Some((since, longest.max(gap)));
            }
        }
        s.last_tweening = tweening;
        if let Some(at) = s.toggled_at.take() {
            let ms = (now - at).as_secs_f64() * 1000.0;
            log::info("NOTCH-STATS", &format!("toggle to first frame {ms:.1} ms"));
        }
        if let Some(shown) = s.shown_at.take() {
            let ms = (now - shown).as_secs_f64() * 1000.0;
            log::info("NOTCH-STATS", &format!("first frame {ms:.1} ms after show"));
            s.after_show = Some((now, 0.0));
        }
    }

    /// `--notch-stats`: logs the last window's frames, CPU, styles and region.
    #[allow(
        clippy::cast_precision_loss,
        clippy::too_many_lines,
        reason = "frame counts and CPU time are far below f64's exact range; one log line built in one place"
    )]
    fn report(&self) {
        let Some(stats) = &self.stats else {
            return;
        };
        let now = Instant::now();
        let cpu = process_cpu_100ns();
        let (wall, cpu_pct, summary, after_show, work) = {
            let mut s = stats.borrow_mut();
            let wall = (now - s.window_start).as_secs_f64();
            let cpu_pct = cpu.saturating_sub(s.cpu_mark) as f64 / 1e7 / wall.max(1e-6) * 100.0;
            let thread = thread_cpu_100ns();
            let thread_pct =
                thread.saturating_sub(s.thread_mark) as f64 / 1e7 / wall.max(1e-6) * 100.0;
            s.thread_mark = thread;
            s.window_start = now;
            s.cpu_mark = cpu;
            let summary = format!(
                "{} tween-gaps {}",
                summary(&mut s.gaps_ms, wall),
                tween_summary(&mut s.tween_ms)
            );
            let after_show = s.after_show.take().map(|(_, longest)| longest);
            let work = format!(
                "slint_thread={thread_pct:.1}% tick[{}] render[{}]",
                durations(&mut s.ticks_ms),
                durations(&mut s.renders_ms)
            );
            (wall, cpu_pct, summary, after_show, work)
        };
        let (expanded, animating) = {
            let shell = self.shell.borrow();
            (shell.is_expanded(), shell.runtime().animating())
        };
        let hwnd = self.hwnd.get();
        let probe = self.region_box().map_or_else(
            || "none".to_owned(),
            |r| {
                format!(
                    "{},{} {}x{}",
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top
                )
            },
        );
        log::info(
            "NOTCH-STATS",
            &format!(
                "window {wall:.2}s cpu={cpu_pct:.1}% of one core frames[{summary}] {work} expanded={expanded} animating={animating} \
                 longest_gap_after_show={} exstyle=0x{:x} region_box={probe}",
                after_show.map_or_else(|| "-".to_owned(), |ms| format!("{ms:.1}ms")),
                ex_style(hwnd)
            ),
        );
    }
}

/// `n`, fps, and avg/p99/max of the frame gaps in ms; empties `v`.
#[allow(
    clippy::cast_precision_loss,
    reason = "frame counts are far below f64's exact range"
)]
fn summary(v: &mut Vec<f64>, wall: f64) -> String {
    if v.is_empty() {
        return "n=0".to_owned();
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let avg = v.iter().sum::<f64>() / n as f64;
    let p99 = v[(n * 99).div_ceil(100).max(1) - 1];
    let text = format!(
        "n={n} fps={:.1} avg={avg:.2} p99={p99:.2} max={:.2}ms",
        n as f64 / wall.max(1e-6),
        v[n - 1]
    );
    v.clear();
    text
}

/// `n`, avg, p99 and max of the in-tween frame gaps in ms (no fps: the window also holds rest time); empties `v`.
#[allow(
    clippy::cast_precision_loss,
    reason = "frame counts are far below f64's exact range"
)]
fn tween_summary(v: &mut Vec<f64>) -> String {
    if v.is_empty() {
        return "n=0".to_owned();
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let text = format!(
        "n={n} avg={:.2} p99={:.2} max={:.2}ms",
        v.iter().sum::<f64>() / n as f64,
        v[(n * 99).div_ceil(100).max(1) - 1],
        v[n - 1]
    );
    v.clear();
    text
}

/// `n`, total, avg and max of the durations in ms; empties `v`.
#[allow(
    clippy::cast_precision_loss,
    reason = "sample counts are far below f64's exact range"
)]
fn durations(v: &mut Vec<f64>) -> String {
    let n = v.len();
    let sum = v.iter().sum::<f64>();
    let max = v.iter().copied().fold(0.0, f64::max);
    v.clear();
    format!(
        "n={n} sum={sum:.1} avg={:.3} max={max:.2}ms",
        sum / n.max(1) as f64
    )
}

/// The display the notch goes on: the custom spot's when its display is connected, else the primary one.
fn target_display(cfg: &NotchSettings) -> (RECT, u32) {
    drag::placement_display(cfg).unwrap_or_else(crate::notch::primary_monitor)
}

/// Top-left of the window on `display` (`notch::place`): centred at the top, or at the saved spot.
fn target_place(
    cfg: &NotchSettings,
    metrics: &crate::runtime::Metrics,
    (bounds, dpi): (RECT, u32),
) -> Place {
    let scale = f64::from(dpi) / 96.0;
    let (w, h) = geometry::window_size_dip(metrics);
    let (left, width, _) = calculate_centered_bounds(CenteredBoundsRequest {
        screen_left: bounds.left,
        screen_width: bounds.right - bounds.left,
        width_dip: w,
        height_dip: h,
        dpi_scale: scale,
    });
    let frame = drag::SpotFrame {
        bounds,
        scale,
        notch: (metrics.width, metrics.height + metrics.top_offset_dip()),
    };
    let (left, top) = drag::custom_origin(cfg, frame, width).unwrap_or((left, bounds.top));
    Place { left, top }
}

fn exe_dir() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default()
}

/// Builds the window region from the body, the flares and the round rectangle (`notch::union_region`).
///
/// # Safety
/// The caller takes ownership of the returned region and must hand it to the window or delete it.
unsafe fn union_region(region: &Region) -> HRGN {
    // SAFETY: every region created here is combined into `combined` and deleted before returning.
    unsafe {
        let combined = CreateRectRgn(0, 0, 0, 0);
        for rect in &region.rects {
            let part = CreateRectRgn(rect.0, rect.1, rect.2, rect.3);
            CombineRgn(combined, combined, part, RGN_OR);
            DeleteObject(part);
        }
        let (left, top, right, bottom, radius) = region.round;
        if radius > 0 {
            let part = CreateRoundRectRgn(left, top, right, bottom, 2 * radius, 2 * radius);
            CombineRgn(combined, combined, part, RGN_OR);
            DeleteObject(part);
        }
        combined
    }
}

/// Extended style of `hwnd`, or 0 without a window.
fn ex_style(hwnd: HWND) -> isize {
    if hwnd.is_null() {
        return 0;
    }
    // SAFETY: `hwnd` is the live notch window, read on its UI thread.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) }
}

/// Makes the window a topmost tool window that never activates. Slint drops these on hide and show, so every show
/// reapplies them.
fn apply_styles(hwnd: HWND) {
    let flags = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST) as isize;
    let next = (ex_style(hwnd) | flags) & !(WS_EX_APPWINDOW as isize);
    // SAFETY: `hwnd` is the live notch window, changed on its UI thread.
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Defers `f` to the next loop turn: the subclass runs inside winit's dispatch, where the host may be borrowed.
fn later(f: impl FnOnce(&Host) + 'static) {
    Timer::single_shot(Duration::ZERO, move || {
        with_host(|h| f(h));
    });
}

/// The notch window's procedure hook: the messages winit does not surface (tray, menu commands, global shortcuts, live
/// settings, display and DPI changes, `TaskbarCreated`) and the no-activate answer to a click.
///
/// # Safety
/// Called by Win32 on the window's UI thread with the arguments of a message for `hwnd`.
#[allow(clippy::too_many_lines, reason = "one arm per window message")]
unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        // With a window region DWM no longer draws the frame, so the default handler paints a classic caption over
        // the notch's top when a keyboard page activates it; lParam -1 skips that repaint.
        // SAFETY: forwarded to the default handling with its documented "do not repaint" value.
        WM_NCACTIVATE => return unsafe { DefSubclassProc(hwnd, msg, wp, -1) },
        TRAY_MSG => {
            let event = u32::try_from(lp & 0xffff).unwrap_or(0);
            if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                later(Host::tray_menu);
            }
            return 0;
        }
        WM_HOTKEY => {
            let id = i32::try_from(wp).unwrap_or(0);
            later(move |h| h.hotkey(id));
            return 0;
        }
        WM_COMMAND => {
            let id = wp & 0xffff;
            later(move |h| h.command(id));
            return 0;
        }
        // The installer and uninstaller close the running app with WM_CLOSE; Slint would only hide the window.
        WM_CLOSE => {
            later(|_| quit());
            return 0;
        }
        live::SETTINGS_CHANGED => {
            later(Host::apply_live);
            return 0;
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            // SAFETY: forwarded to winit first, which rescales; the notch then re-places itself.
            let result = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            if msg == WM_DISPLAYCHANGE {
                // The remembered display may be gone or moved.
                later(|h| h.followed.set(None));
            }
            later(Host::place_window);
            return result;
        }
        _ => {}
    }
    let taskbar = with_host(|h| h.taskbar_created).unwrap_or(0);
    if taskbar != 0 && msg == taskbar {
        later(|h| {
            h.tray_added.set(false);
            h.sync_tray(&live::current());
        });
        return 0;
    }
    // SAFETY: forwarded caller contract.
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

/// Kernel plus user CPU time of this process, in 100 ns units.
fn process_cpu_100ns() -> u64 {
    cpu_times(|creation, exit, kernel, user| {
        // SAFETY: the pseudo-handle is this process; the four FILETIME out-parameters are valid.
        unsafe { GetProcessTimes(GetCurrentProcess(), creation, exit, kernel, user) };
    })
}

/// Kernel plus user CPU time of the calling thread, in 100 ns units.
fn thread_cpu_100ns() -> u64 {
    cpu_times(|creation, exit, kernel, user| {
        // SAFETY: the pseudo-handle is this thread; the four FILETIME out-parameters are valid.
        unsafe { GetThreadTimes(GetCurrentThread(), creation, exit, kernel, user) };
    })
}

fn cpu_times(
    query: impl FnOnce(*mut FILETIME, *mut FILETIME, *mut FILETIME, *mut FILETIME),
) -> u64 {
    let blank = || FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (blank(), blank(), blank(), blank());
    query(
        &raw mut creation,
        &raw mut exit,
        &raw mut kernel,
        &raw mut user,
    );
    let to_u64 = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    to_u64(kernel) + to_u64(user)
}

/// Checks the window region against the click-through rule: logs whether points inside and outside the notch are
/// in the region, as Windows reads it back. Used by `--notch-stats` once after attach.
fn log_region_probe() {
    with_host(|h| {
        let Some(region) = h.region.get() else {
            log::info("NOTCH-STATS", "region probe: no region yet");
            return;
        };
        let (left, top, right, bottom, _) = region.round;
        let inside = (left.midpoint(right), top.midpoint(bottom));
        let outside = (2, bottom + 40);
        let size = h.view.window().size();
        let corner = (i32::try_from(size.width).unwrap_or(0) - 2, 2);
        log::info(
            "NOTCH-STATS",
            &format!(
                "region probe: box={:?} centre {inside:?} in={} below {outside:?} in={} far corner {corner:?} in={} size={}x{}",
                h.region_box().map(|r| (r.left, r.top, r.right, r.bottom)),
                geometry::region_contains(&region, inside),
                geometry::region_contains(&region, outside),
                geometry::region_contains(&region, corner),
                size.width,
                size.height
            ),
        );
    });
}
