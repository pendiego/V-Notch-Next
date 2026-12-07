//! The notch on Slint (wave N0 of `SLINT_PORT_OF_THE_WHOLE_APP_PLAN.md`): one borderless, transparent, topmost,
//! non-activating Slint window that hosts the shell frame and the pages.
//!
//! # Running it
//!
//! The `DirectComposition` notch (`notch.rs`) stays the default until every page is ported. `vnotch.exe --slint-notch`
//! (or `VNOTCH_SLINT_NOTCH=1`) runs this notch instead; a tab whose page is not on Slint yet shows a placeholder.
//! `--notch-stats` logs frame gaps, CPU, the first frame after a show and the window region every 5 s;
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
//! # Page contract (wave N1 codes to this and nothing else)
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
//!    - `size(island) -> (f64, f64)`: defaults to [`crate::widgets::page_size`];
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
//!
//! # Hooks left for wave N1
//!
//! Search for `Wave-N1 hook` in this module: the folded pill's content and width (music, readout, pet, garland), the
//! greeting and volume HUD overlays (`Runtime::set_overlay`), the banner queue (outline morphs, right-click dismiss,
//! hover and idle blocking), the music ripple on the liquid edge, the wheel over the folded pill, the middle-click
//! play/pause, reduced motion from the battery saver ([`shell::Shell::set_reduce_motion`]), and the status row's
//! battery and update glyphs.

pub(crate) mod bridge;
mod geometry;
mod host;
pub(crate) mod overlay;
pub(crate) mod pages;
pub(crate) mod pill;
mod pill_cx;
mod shell;

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use crate::log;
use crate::settings_ui::live;
use crate::slint_ui::generated::NotchWindow;
use crate::slint_ui::{offscreen, runtime};

pub(crate) use host::{close_for_shutdown, request_quit, window_attributes};

/// How long [`start`] waits for the Slint thread to create the window.
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether this launch asked for the Slint notch: `--slint-notch` or `VNOTCH_SLINT_NOTCH=1`.
#[must_use]
pub(crate) fn requested(args: &[String]) -> bool {
    args.iter().any(|a| a == "--slint-notch")
        || std::env::var("VNOTCH_SLINT_NOTCH").is_ok_and(|v| v == "1")
}

/// Opens the Slint notch on the running Slint thread and waits until it exists. Call from the main thread, which then
/// runs its message loop until [`request_quit`].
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
    let metrics = crate::metrics_from(&cfg, f64::from(scale));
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
    // Wave-N1 overlays: `VNOTCH_OVERLAY=quota|app|agent|volume|debug|greeting:<ms>` forces one, and the frame is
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
    // Timer fixture (wave N1): `VNOTCH_TIMER=running|edit|complete` puts the countdown in that state.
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
    offscreen::render_png(&window, &ui, size, scale, path)?;
    Ok(())
}
