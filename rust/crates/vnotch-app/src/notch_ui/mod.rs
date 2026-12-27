//! The notch on Slint: one borderless, transparent, topmost, non-activating Slint window that hosts the shell frame and
//! the pages.
//!
//! # Running it
//!
//! This is the notch the shell runs. `--notch-stats` logs frame gaps, CPU, the first frame after a show and the window
//! region every 5 s;
//! `--notch-bench` adds a scripted rest / hide-show / expand-collapse sequence. Offscreen:
//! `vnotch.exe --snapshot-window notch out.png [--expanded] [--view <key>] [--scale <n>]`.
//!
//! # Layout
//!
//! - [`host`]: the window, its styles, region, placement, tray, keyboard focus, input routing and timers.
//! - [`shell`]: expansion and page tweens ([`crate::runtime::Runtime`], [`crate::anim`] timing), tabs, pages.
//! - [`bridge`]: frame pacing ([`bridge::Wake`], [`bridge::Pacer`]) and the pages' [`bridge::FrameRequest`].
//! - [`geometry`]: pure maths (window size, notch rectangle, region, liquid pill path), unit tested.
//! - `ui/notch/notch.slint` (`NotchWindow`), `ui/notch/shell.slint` (`NotchShell`, `NotchBridge`),
//!   `ui/notch/pages/pages.slint` (`NotchPages`, the page switch).
//!
//! # Page contract
//!
//! A page is two files plus three one-line registrations.
//!
//! 1. `ui/notch/pages/<name>.slint`: `export component <Name>Page` sized by its parent (the page box: the
//!    expanded notch, top-left at the notch's top-left; [`pages::NotchPage::size`], 480x147 for Media up to 620x378),
//!    and `export global <Name>Bridge` holding all its `in` properties and callbacks. The shell draws the navigation
//!    row (top 34 DIPs, left) and the pin and gear (top right) over the page and takes their clicks, so keep controls
//!    out of that band or accept they sit under it. Use Slint input: `TouchArea` (a press on an area you declare is
//!    yours; a press elsewhere falls through to the shell, which collapses the notch), `scroll-event` (return
//!    `accept` to keep the wheel), `FocusScope` for keys. No `Key`/`Drag` enums survive.
//! 2. `src/notch_ui/pages/<name>.rs`: a pure model (existing logic and `*_motion.rs` keyframes keep their tests) and
//!    `impl NotchPage for <Name>` ([`pages::NotchPage`]):
//!    - `id() -> &'static str`: the string the page's line in `pages.slint` matches;
//!    - `view() -> NotchView`: the tab it serves;
//!    - `size(island) -> (f64, f64)`: defaults to [`crate::widgets::notch_chrome::page_size`];
//!    - `bind(&mut self, cx: &PageCx)`: wire `<Name>Bridge` callbacks once via `cx.ui.global::<<Name>Bridge<'_>>()`;
//!      keep `cx.frames.clone()` and call `.request()` after a callback changed the model;
//!    - `sync(&mut self, cx: &PageCx, now: Instant) -> Wake`: push changed properties only; return
//!      [`bridge::Wake::Frame`] while animating, `Wake::After(d)` to be woken later (a clock), `Wake::Idle` otherwise.
//!      The shell calls it on the active page only, from its tick, while the content is visible;
//!    - `wants_keys() -> bool`: true while a text field is focused; the shell then lets the window activate;
//!    - `shown(&mut self, cx, bool)`: the page became (or stopped being) the active one.
//! 3. Registrations: the page's import and `if page == "<id>": <Name>Page { width: root.width; height: root.height; }`
//!    in `ui/notch/pages/pages.slint`; `export { <Name>Bridge } from "notch/pages/<name>.slint";` in `ui/app.slint`;
//!    `mod <name>;` and `Box::new(<name>::<Name>::default())` in [`pages::all`]. Merges of parallel pages only
//!    conflict on these three lists.
//!
//! A page never touches the window, the region, the timers or frame pacing. `pages/timer.rs` with
//! `ui/notch/pages/timer.slint` is a worked example (a clock wake, callbacks that request a frame).

pub(crate) mod bridge;
mod dictation;
mod geometry;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod hotkeys;

/// Linux stand-in for the Win32 host: creates the window, sizes it and runs the shell's frames. Placement, region,
/// tray, pointer and wheel input, and timers wait for the Wayland port.
#[cfg(not(windows))]
mod host {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    use slint::{ComponentHandle, LogicalSize, Timer, TimerMode};
    use vnotch_core::platform::shell_state::NotchView;

    use super::bridge::{FrameRequest, Pacer, Wake, frame_period};
    use super::geometry::{self, NotchRect};
    use super::pages::PageCx;
    use super::shell::{FrameIn, Shell};
    use crate::notch::pin;
    use crate::settings_ui::live;
    use crate::slint_ui::generated::{NotchBridge, NotchWindow};
    use crate::slint_ui::layer;
    use crate::{app_settings, log};

    /// Where the cursor is when it is not over the window.
    const OUTSIDE: (f64, f64) = (-1e4, -1e4);
    /// How often the hover state machine is stepped.
    const HOVER_POLL: Duration = Duration::from_millis(50);

    /// What `--notch-stats` and `--notch-bench` ask the notch to measure. Linux measures nothing yet.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Measure {
        /// No measuring.
        Off,
        /// Frame, CPU, show and region logs every 5 s.
        Stats,
        /// The stats plus the scripted rest, hide-show and expand-collapse sequence.
        Bench,
    }

    /// What a left press started.
    #[derive(Debug, Clone, Copy)]
    enum Press {
        /// A tab of the navigation row; its release is a click or ends a reorder.
        Tab(usize),
        /// The notch body: its release is a click.
        Body,
        /// A banner card: its release is a click, a swipe or an agent button.
        Card,
    }

    /// Pending hover expansion and collapse, in `Runtime::now_ms` time.
    #[derive(Debug, Clone, Copy, Default)]
    struct HoverDue {
        expand_at: Option<f64>,
        collapse_at: Option<f64>,
    }

    thread_local! {
        static NOTCH: RefCell<Option<Rc<Host>>> = const { RefCell::new(None) };
    }

    /// The notch window and the shell's frame loop, on the Slint thread.
    struct Host {
        view: NotchWindow,
        shell: RefCell<Shell>,
        frames: FrameRequest,
        pacer: Pacer,
        rect: Cell<NotchRect>,
        press: Cell<Option<Press>>,
        hover: Cell<HoverDue>,
        hover_timer: Timer,
    }

    /// Linux has no Win32 message loop to end, so there is no thread to remember.
    pub(crate) fn remember_main_thread() {}

    /// Ends the app from any thread: the notch closes, then the Slint event loop quits.
    pub(crate) fn request_quit() {
        crate::slint_ui::runtime::post(quit);
    }

    /// Hides the notch window and stops its frames. Called by the Slint runtime's shutdown.
    pub(crate) fn close_for_shutdown() {
        if let Some(host) = NOTCH.with(|n| n.borrow_mut().take()) {
            host.pacer.schedule(Wake::Idle);
            host.hover_timer.stop();
            let _ = host.view.hide();
        }
    }

    fn quit() {
        close_for_shutdown();
        let _ = slint::quit_event_loop();
    }

    fn with_host<R>(f: impl FnOnce(&Rc<Host>) -> R) -> Option<R> {
        let host = NOTCH.with(|n| n.borrow().clone())?;
        Some(f(&host))
    }

    /// Opens the notch window on the Slint thread: sized for the largest page, frames running, pointer and hover
    /// wired. Placement is the compositor's (a window rule), and the input region is the whole window.
    pub(crate) fn open(_measure: Measure) -> Result<(), String> {
        let cfg = live::current();
        let metrics = crate::metrics_from(&cfg);
        let view = NotchWindow::new().map_err(|e| e.to_string())?;
        let (w, h) = geometry::window_size_dip(&metrics);
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the window size in DIPs fits in f32"
        )]
        view.window().set_size(LogicalSize::new(w as f32, h as f32));
        let shell = Shell::new(&metrics, &cfg);
        let cap = frame_period(crate::widgets::notch_chrome::animation_rate(&cfg));
        let host = Rc::new(Host {
            view,
            shell: RefCell::new(shell),
            frames: FrameRequest::new(|| {
                with_host(|h| h.pacer.request());
            }),
            pacer: Pacer::new(cap, || {
                with_host(|h| h.tick());
            }),
            rect: Cell::new(NotchRect {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
                radius: 0.0,
            }),
            press: Cell::new(None),
            hover: Cell::new(HoverDue::default()),
            hover_timer: Timer::default(),
        });
        host.shell.borrow_mut().bind(&host.view, &host.frames);
        host.shell.borrow_mut().start_overlays(&cfg);
        wire(&host);
        NOTCH.with(|n| *n.borrow_mut() = Some(Rc::clone(&host)));
        host.view.show().map_err(|e| e.to_string())?;
        host.arm_hover(&cfg);
        host.pacer.request();
        log::info("NOTCH", "slint notch opened");
        Ok(())
    }

    /// Connects the shell's pointer and wheel callbacks.
    fn wire(host: &Rc<Host>) {
        let bridge = host.view.global::<NotchBridge<'_>>();
        bridge.on_pointer(|kind, button, x, y| {
            with_host(|h| h.pointer(kind.as_str(), button.as_str(), (f64::from(x), f64::from(y))));
        });
        bridge.on_wheel(|dy, _x, _y| {
            with_host(|h| h.compact_wheel(dy));
        });
    }

    impl Host {
        /// One frame: the shell draws, then the pacer schedules the next.
        fn tick(&self) {
            let cfg = live::current();
            let scale = f64::from(self.view.window().scale_factor());
            let size = self.view.window().size();
            let input = FrameIn {
                window_w: f64::from(size.width) / scale,
                cursor: layer::cursor().unwrap_or(OUTSIDE),
            };
            let out = {
                let mut shell = self.shell.borrow_mut();
                let cx = PageCx {
                    ui: &self.view,
                    frames: &self.frames,
                };
                shell.frame(&cx, input, &cfg)
            };
            self.rect.set(out.rect);
            self.sync_surface(&out.rect, &cfg);
            self.pacer.schedule(out.wake);
        }

        /// Points the surface's input region at the notch plus the hover margin (the rest of the window lets clicks
        /// through), and takes the keyboard while the active page wants it.
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the notch rectangle in DIPs fits in i32"
        )]
        fn sync_surface(
            &self,
            rect: &NotchRect,
            cfg: &vnotch_core::settings::model::NotchSettings,
        ) {
            let margin = f64::from(cfg.hover_zone_margin.max(0));
            let (x, y) = ((rect.x - margin).floor(), rect.y.floor());
            let (w, h) = ((rect.w + 2.0 * margin).ceil(), (rect.h + margin).ceil());
            layer::set_input_rect((x as i32, y as i32, w as i32, h as i32));
            layer::set_keyboard(self.shell.borrow().wants_keys());
        }

        /// Starts expanding or collapsing, then ticks.
        fn set_expanded(&self, expanded: bool) {
            let cfg = live::current();
            if self.shell.borrow_mut().set_expanded(expanded, &cfg) {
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
                    if let Some(Press::Card) = self.press.take() {
                        self.shell.borrow_mut().overlay_cancel();
                        self.pacer.request();
                    }
                }
                ("down", "middle") => {
                    if live::current().enable_gesture_controls {
                        self.shell.borrow_mut().middle_click();
                    }
                }
                _ => {}
            }
        }

        /// The wheel over the folded pill: Slint's logical-pixel delta becomes `WM_MOUSEWHEEL` units.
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

        fn left_down(&self, w: (f64, f64)) {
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
        }

        fn pointer_move(&self, w: (f64, f64)) {
            match self.press.get() {
                Some(Press::Tab(_)) => {
                    let (p, _) = self.page_point(w);
                    if self.shell.borrow_mut().nav_move(p.0) {
                        self.pacer.request();
                    }
                }
                Some(Press::Card) if self.shell.borrow_mut().overlay_move(w) => {
                    self.pacer.request();
                }
                _ => {}
            }
        }

        fn left_up(&self, w: (f64, f64)) {
            match self.press.take() {
                Some(Press::Card) => {
                    self.shell.borrow_mut().overlay_release(&self.rect.get(), w);
                    self.pacer.request();
                }
                Some(Press::Tab(index)) => {
                    if self.shell.borrow_mut().nav_release(index) {
                        self.pacer.request();
                    }
                }
                _ => self.click(w),
            }
        }

        /// A click on the notch: the gear opens settings, the pin toggles, the open body collapses (unless pinned),
        /// the folded pill expands (`notch::on_click`, `click_page`, `status::press`).
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the notch rectangle in DIPs fits in f32"
        )]
        fn click(&self, w: (f64, f64)) {
            if self.shell.borrow().overlay_blocks() {
                return;
            }
            let (p, expanded) = self.page_point(w);
            if !expanded {
                self.shell.borrow().suppress_compact_wheel();
                let rect = self.rect.get();
                let local = ((w.0 - rect.x) as f32, (w.1 - rect.y) as f32);
                let size = (rect.w as f32, rect.h as f32);
                let gestures = live::current().enable_gesture_controls;
                let (stopped, keeps) = {
                    let shell = self.shell.borrow();
                    (
                        Shell::click_recording(local, size),
                        shell.artwork_keeps_folded(local, size, gestures),
                    )
                };
                if stopped {
                    self.pacer.request();
                } else if !keeps {
                    self.set_expanded(true);
                }
                return;
            }
            let (gear, pin_hit, battery, update) = {
                let shell = self.shell.borrow();
                (
                    shell.gear_hit(p),
                    shell.pin_hit(p),
                    shell.press_battery(p),
                    shell.update_hit(p),
                )
            };
            if battery {
                return;
            }
            if update {
                crate::notch::status::update_clicked();
                self.pacer.request();
            } else if gear {
                log::info("NOTCH", "settings gear pressed (slint)");
                app_settings::open_settings("");
            } else if pin_hit {
                pin::toggle();
                self.pacer.request();
            } else if !pin::held_open() {
                self.set_expanded(false);
            }
        }

        /// Right button: the gear opens settings too; a banner on screen is dismissed.
        fn right_up(&self, w: (f64, f64)) {
            if self.shell.borrow_mut().overlay_dismiss() {
                self.pacer.request();
                return;
            }
            let (p, expanded) = self.page_point(w);
            if expanded && self.shell.borrow().gear_hit(p) {
                app_settings::open_settings("");
            }
        }

        /// Arms the hover poll when the settings want hover expansion or leave-to-close.
        fn arm_hover(&self, cfg: &vnotch_core::settings::model::NotchSettings) {
            if cfg.enable_hover_expand || !cfg.disable_mouse_leave_auto_close {
                self.hover_timer.start(TimerMode::Repeated, HOVER_POLL, || {
                    with_host(|h| h.hover_tick());
                });
            }
        }

        /// The hover poll: expands after the hover delay and collapses after the pointer left (`notch::hover::tick`),
        /// with the cursor over the layer surface in window pixels instead of the screen.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "hover delays and a monotonic ms clock fit their integer types"
        )]
        fn hover_tick(&self) {
            let cfg = live::current();
            let (cx, cy) = layer::cursor().unwrap_or(OUTSIDE);
            let rect = self.rect.get();
            let scale = f64::from(self.view.window().scale_factor());
            let (out, now, expanded, animating, view) = {
                let mut shell = self.shell.borrow_mut();
                let top = shell.metrics().top_offset_dip();
                let rt = shell.runtime_mut();
                rt.hover.update_bounds((
                    rect.x * scale,
                    top * scale,
                    rect.w * scale,
                    rect.h * scale,
                ));
                let now = rt.now_ms();
                let out = rt.hover.step(cx * scale, cy * scale, now as i64);
                (out, now, rt.is_expanded(), rt.animating(), shell.view())
            };
            let mut due = self.hover.get();
            if out.enter_edge {
                due.collapse_at = None;
                if cfg.enable_hover_expand {
                    due.expand_at = Some(now + f64::from(cfg.hover_expand_delay));
                }
            }
            let collapsible = expanded && !animating && view != NotchView::Secondary;
            if out.leave_edge {
                due.expand_at = None;
                if !cfg.disable_mouse_leave_auto_close && !pin::held_open() && collapsible {
                    due.collapse_at = Some(now + f64::from(cfg.hover_collapse_delay));
                }
            }
            let blocked =
                super::pages::timer::completion_active() || self.shell.borrow().overlay_blocks();
            if due.expand_at.is_some_and(|at| now >= at) {
                due.expand_at = None;
                if !blocked && !expanded {
                    self.set_expanded(true);
                }
            }
            if due.collapse_at.is_some_and(|at| now >= at) {
                due.collapse_at = None;
                if collapsible && !pin::held_open() {
                    self.set_expanded(false);
                }
            }
            self.hover.set(due);
            self.hover_timer
                .set_interval(Duration::from_millis(out.next_delay_ms.max(16) as u64));
        }
    }
}
pub(crate) mod overlay;
pub(crate) mod pages;
pub(crate) mod pill;
mod pill_cx;
mod pill_gesture;
mod pill_hover;
pub(crate) mod screen_rect;
mod shell;
mod thumb_morph;

use std::path::Path;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use crate::log;
use crate::settings_ui::live;
use crate::slint_ui::generated::NotchWindow;
use crate::slint_ui::{offscreen, runtime};

pub(crate) use host::close_for_shutdown;
#[cfg(not(windows))]
pub(crate) use host::request_quit;
#[cfg(windows)]
pub(crate) use host::window_attributes;

/// How long [`start`] waits for the Slint thread to create the window.
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);

/// Asks the notch for a frame from any thread (something it draws changed). Requests made before the Slint thread
/// runs the last one collapse into it.
#[cfg(windows)]
pub(crate) fn wake() {
    static PENDING: AtomicBool = AtomicBool::new(false);
    if PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let posted = runtime::try_post(|| {
        PENDING.store(false, Ordering::Release);
        host::request_frame();
    });
    if posted.is_err() {
        // No Slint loop (a snapshot process, or shutting down): nothing draws, so nothing to report.
        PENDING.store(false, Ordering::Release);
    }
}

/// Runs tray menu command `command` on the notch from any thread (`notch::post_command`).
#[cfg(windows)]
pub(crate) fn post_command(command: usize) {
    runtime::post(move || host::run_command(command));
}

/// Opens the Slint notch on the running Slint thread and waits until it exists. Call from the main thread, which then
/// runs its message loop until the notch quits it.
///
/// # Errors
/// Returns why the window could not be created.
pub(crate) fn start(args: &[String]) -> Result<(), String> {
    host::remember_main_thread();
    let measure = if args.iter().any(|a| a == "--notch-bench") {
        host::Measure::Bench
    } else if args.iter().any(|a| a == "--notch-stats") {
        host::Measure::Stats
    } else {
        host::Measure::Off
    };
    let (tx, rx) = mpsc::channel::<Result<(), String>>();
    runtime::post(move || {
        let _ = tx.send(host::open(measure));
    });
    rx.recv_timeout(OPEN_TIMEOUT)
        .map_err(|e| format!("slint notch did not open: {e}"))?
}

/// Renders the notch offscreen to `path`: folded, or `expanded` on `view` (Media when `None`).
///
/// # Errors
/// Returns why the window could not be created or drawn.
#[allow(
    clippy::too_many_lines,
    reason = "the offscreen setup, one frame and the render read best in one sequence"
)]
pub(crate) fn write_snapshot(
    path: &Path,
    scale: f32,
    expanded: bool,
    view: Option<vnotch_core::platform::shell_state::NotchView>,
) -> Result<(), String> {
    live::init();
    let cfg = live::current();
    let window = offscreen::install()?;
    let ui = NotchWindow::new().map_err(|e| e.to_string())?;
    ui.set_snapshot(true);
    let metrics = crate::metrics_from(&cfg);
    let mut shell = shell::Shell::new(&metrics, &cfg);
    shell.set_scale(scale);
    let frames = bridge::FrameRequest::new(|| {});
    shell.bind(&ui, &frames);
    shell.set_reduce_motion(true);
    if expanded {
        let mut next = (*cfg).clone();
        next.reopen_last_view_on_expand = true;
        if let Some(view) = view {
            shell.set_view(view);
        }
        shell.set_expanded(true, &next);
    }
    // `VNOTCH_OVERLAY=quota|app|agent|volume|debug|greeting:<ms>` forces one, and the frame is
    // taken after its first one so the card has been presented and has settled.
    let forced = std::env::var("VNOTCH_OVERLAY").is_ok_and(|spec| shell.fixture_overlay(&spec));
    let (w, h) = geometry::window_size_dip(&metrics);
    let input = shell::FrameIn {
        window_w: w,
        cursor: (w / 2.0, h),
    };
    let cx = pages::PageCx {
        ui: &ui,
        frames: &frames,
    };
    // Dictation fixture: `VNOTCH_DICTATION=partial|time|transcribing` shows voice typing in the expanded notch.
    dictation::set_fixture(std::env::var("VNOTCH_DICTATION").ok().as_deref());
    // Timer fixture: `VNOTCH_TIMER=running|edit|complete` puts the countdown in that state.
    pages::timer::snapshot_fixture(std::env::var("VNOTCH_TIMER").ok().as_deref());
    if forced {
        shell.frame(&cx, input, &cfg);
        std::thread::sleep(Duration::from_millis(900));
    }
    // A page's size can follow its content, which its first sync only learns: the second frame is the settled one.
    shell.frame(&cx, input, &cfg);
    let out = shell.frame(&cx, input, &cfg);
    log::info(
        "NOTCH",
        &format!(
            "snapshot notch {:.1},{:.1} {:.1}x{:.1} wake {:?}",
            out.rect.x, out.rect.y, out.rect.w, out.rect.h, out.wake
        ),
    );
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the window size in DIPs fits in f32"
    )]
    let size = (w as f32, h as f32);
    // Liquid Glass: the real desktop under a notch centred at the top of the primary monitor.
    if crate::glass::is_glass_style(&cfg.notch_style)
        && let Err(e) = crate::glass_backdrop::snapshot(
            &ui,
            &cfg,
            (out.rect.x, out.rect.y, out.rect.w, out.rect.h, out.rect.radius),
            shell.round_top(),
            w,
            f64::from(scale),
        )
    {
        log::error("GLASS", &format!("snapshot backdrop: {e}"));
    }
    offscreen::render_png(&window, &ui, size, scale, path)?;
    Ok(())
}
