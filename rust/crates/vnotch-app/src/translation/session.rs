//! The translation window on Slint: the window, its callbacks and the state it shows. Everything
//! here runs on the `vnotch-slint` thread, which owns the window; other threads reach it through
//! `runtime::post`.
//!
//! The model is created on the first show and then kept: the window is hidden, not destroyed, so a
//! running download goes on and the input survives. A poll timer stands in for the engine's wakeup
//! messages while the window is shown or the model is busy.

use std::cell::RefCell;
#[cfg(windows)]
use std::mem::{size_of, zeroed};
use std::path::Path;
#[cfg(windows)]
use std::ptr::null_mut;
use std::time::Duration;

#[cfg(windows)]
use slint::winit_030::WinitWindowAccessor;
use slint::{
    CloseRequestResponse, ComponentHandle, LogicalSize, ModelRc, PhysicalPosition, SharedString, Timer,
    TimerMode, VecModel,
};
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
#[cfg(windows)]
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId,
    SetForegroundWindow,
};

use super::models::Action;
use super::scene::{Scene, option_names};
use super::status::Tone;
use super::{MARGIN, SIZE, TOP, Translation};
use crate::log;
use crate::settings_ui::live;
use crate::slint_ui::generated::{TranslationBridge, TranslationWindow};
#[cfg(windows)]
use crate::slint_ui::native;
use crate::slint_ui::offscreen;

const TAG: &str = "TRANSLATION";
const DEFAULT_DPI: u32 = 96;
/// How often the window applies engine events, worker results and the translation timeout.
const POLL: Duration = Duration::from_millis(100);
/// The exit fade of the window (C# `ExitMilliseconds`) plus a frame.
const EXIT: Duration = Duration::from_millis(150);

thread_local! {
    /// The window and its model once first shown; kept for the life of the process.
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// The window and what it last showed.
struct Open {
    model: Translation,
    view: TranslationWindow,
    shown: Scene,
    input_rev: u64,
    result_rev: u64,
    visible: bool,
    /// Drives [`Translation::poll`]; stops itself while the window is hidden and the model idle.
    poll: Timer,
    /// Hides the window when its exit fade is over.
    leave: Timer,
}

/// Shows the window with `text` in its input (an empty input is prefilled from the clipboard),
/// creating it on first use.
pub(super) fn show(settings: &NotchSettings, text: Option<String>) {
    let created = OPEN.with(|cell| cell.borrow().is_some());
    if !created {
        let Some(open) = build(settings) else {
            return;
        };
        OPEN.with(|cell| *cell.borrow_mut() = Some(open));
    }
    act(|o| {
        o.model.open(text);
        o.view.set_popup(0);
        o.leave.stop();
        o.view.set_leaving(false);
        o.view.set_go(false);
        set_options(&o.view);
        sync(o);
        let (x, y) = place();
        o.view.window().set_position(PhysicalPosition::new(x, y));
        if let Err(e) = o.view.show() {
            log::error(TAG, &format!("window could not show: {e}"));
            return;
        }
        o.visible = true;
        #[cfg(not(windows))]
        o.view.set_go(true);
        o.poll.start(TimerMode::Repeated, POLL, || act(poll));
#[cfg(windows)]
        native::when_native(o.view.as_weak(), TAG, ready);
    });
}

/// Builds the model and the window, wired but not shown; `None` when either cannot be made.
fn build(settings: &NotchSettings) -> Option<Open> {
    let mut model = match Translation::new(settings) {
        Ok(model) => model,
        Err(e) => {
            log::error(TAG, &format!("window could not open: {e}"));
            return None;
        }
    };
    if let Err(e) = model.attach() {
        log::error(TAG, &format!("engine could not start: {e}"));
        return None;
    }
    let view = match TranslationWindow::new() {
        Ok(view) => view,
        Err(e) => {
            log::error(TAG, &format!("window could not open: {e}"));
            return None;
        }
    };
    crate::slint_ui::sync_theme(&view);
    set_options(&view);
    wire(&view);
    let shown = model.scene();
    apply(&view, &shown);
    Some(Open {
        input_rev: model.input_rev,
        result_rev: model.result_rev,
        model,
        view,
        shown,
        visible: false,
        poll: Timer::default(),
        leave: Timer::default(),
    })
}

#[cfg(windows)]
/// Runs once the native window exists: owner for file dialogs, no taskbar button, foreground, focus.
fn ready(hwnd: HWND) {
    act(|o| {
        o.model.hwnd = hwnd as isize;
        o.view.window().with_winit_window(|w| {
            use slint::winit_030::winit::platform::windows::WindowExtWindows;
            w.set_skip_taskbar(true);
        });
        bring_to_front(hwnd);
        o.view.set_go(true);
        o.view.invoke_focus_input();
    });
}

/// Connects the language list callbacks and the swap button.
fn wire_languages(bridge: &TranslationBridge<'_>) {
    bridge.on_swap(|| edit(|o| o.model.swap_languages()));
    bridge.on_pick_source(|index| {
        edit(|o| o.model.pick_source(usize::try_from(index).unwrap_or(usize::MAX)));
    });
    bridge.on_pick_target(|index| {
        edit(|o| o.model.pick_target(usize::try_from(index).unwrap_or(usize::MAX)));
    });
}

/// Connects the window's callbacks to the model.
fn wire(view: &TranslationWindow) {
    let bridge = view.global::<TranslationBridge<'_>>();
    bridge.on_submit(|text| {
        edit(|o| {
            text.as_str().clone_into(&mut o.model.input);
            o.model.submit();
        });
    });
    bridge.on_edited(|text| act(|o| text.as_str().clone_into(&mut o.model.input)));
    bridge.on_cycle_target(|| edit(|o| o.model.cycle_target()));
    bridge.on_copy_result(|| edit(|o| o.model.copy_result()));
    wire_languages(&bridge);
    bridge.on_press(|index| {
        edit(|o| {
            let index = usize::try_from(index).unwrap_or(usize::MAX);
            o.model.press_button(index);
        });
    });
    bridge.on_shortcut(|key| {
        edit(|o| {
            o.model.run_action(match key {
                0 => Action::Download,
                1 => Action::Import,
                _ => Action::Format,
            });
        });
    });
    bridge.on_hide(|| act(hide));
    let weak = view.as_weak();
    bridge.on_resized(move |height| {
        if let Some(view) = weak.upgrade() {
            view.window()
                .set_size(LogicalSize::new(SIZE.0 + 2.0 * MARGIN, height));
        }
    });
    let weak = view.as_weak();
    bridge.on_drag(move || {
        #[cfg(windows)]
        if let Some(view) = weak.upgrade() {
            view.window().with_winit_window(|w| {
                let _ = w.drag_window();
            });
        }
        #[cfg(not(windows))]
        let _ = &weak;
    });
    view.window().on_close_requested(|| {
        act(hide);
        CloseRequestResponse::KeepWindowShown
    });
}

/// Runs `f` on the window, then pushes what it changed in the model.
fn edit(f: impl FnOnce(&mut Open)) {
    act(|o| {
        f(o);
        sync(o);
    });
}

/// One turn of the poll timer.
fn poll(o: &mut Open) {
    o.model.poll();
    sync(o);
    if !o.visible && !o.model.working() {
        o.poll.stop();
    }
}

/// Hides the window; the model keeps its state.
fn hide(o: &mut Open) {
    if !o.visible {
        return;
    }
    o.view.set_popup(0);
    o.view.set_leaving(true);
    o.visible = false;
    o.leave.start(TimerMode::SingleShot, EXIT, || act(finish_hide));
}

/// Takes the faded-out window off the screen.
fn finish_hide(o: &mut Open) {
    o.view.set_go(false);
    o.view.set_leaving(false);
    if let Err(e) = o.view.hide() {
        log::error(TAG, &format!("hide: {e}"));
    }
}

/// Re-reads the live settings into the open model.
pub(super) fn settings_changed() {
    act(|o| {
        o.model.apply_settings(&live::current());
        sync(o);
    });
}

/// Drops the window and the model, which stops the engine.
pub(super) fn close_for_shutdown() {
    let dropped = OPEN.with(|cell| cell.try_borrow_mut().ok().and_then(|mut slot| slot.take()));
    drop(dropped);
}

/// Runs `f` on the window, unless there is none or a callback is still using it.
fn act(f: impl FnOnce(&mut Open)) {
    let _ = OPEN.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        slot.as_mut().map(f)
    });
}

/// Pushes what changed in the model to the window: the scene, a replaced input, a new result.
fn sync(o: &mut Open) {
    let scene = o.model.scene();
    if scene != o.shown {
        apply(&o.view, &scene);
        o.shown = scene;
    }
    if o.model.input_rev != o.input_rev {
        o.input_rev = o.model.input_rev;
        set_input(&o.view, &o.model.input);
    }
    if o.model.result_rev != o.result_rev {
        o.result_rev = o.model.result_rev;
        o.view.set_result_rev(revision(o.result_rev));
    }
}

/// Puts `text` in the input with the caret at its end.
fn set_input(view: &TranslationWindow, text: &str) {
    view.set_input_text(text.into());
    view.invoke_set_caret(i32::try_from(text.len()).unwrap_or(i32::MAX));
}

/// A revision counter as the window's `int`; only changes matter, so it wraps.
fn revision(rev: u64) -> i32 {
    i32::try_from(rev & 0x3fff_ffff).unwrap_or(0)
}

/// Sets the rows of the window's two language lists.
fn set_options(view: &TranslationWindow) {
    let model_of = |names: Vec<String>| {
        let names: Vec<SharedString> = names.iter().map(|n| n.as_str().into()).collect();
        ModelRc::new(VecModel::from(names))
    };
    let (source, target) = option_names();
    view.set_source_options(model_of(source));
    view.set_target_options(model_of(target));
}

/// An index as the window's `int`.
fn int(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(0)
}

/// Sets every property of the window from `scene`.
fn apply(view: &TranslationWindow, scene: &Scene) {
    let labels = &scene.labels;
    view.set_heading(labels.title.as_str().into());
    view.set_offline(labels.offline.as_str().into());
    view.set_source_label(labels.source.as_str().into());
    view.set_target_label(labels.target.as_str().into());
    view.set_original_label(labels.original.as_str().into());
    view.set_press_enter(labels.press_enter.as_str().into());
    view.set_copy_label(labels.copy.as_str().into());
    view.set_close_label(labels.close.as_str().into());
    view.set_translate_label(labels.translate.as_str().into());
    view.set_source_name(scene.source_name.as_str().into());
    view.set_target_name(scene.target_name.as_str().into());
    view.set_source_index(int(scene.source_index));
    view.set_target_index(int(scene.target_index));
    view.set_swap_enabled(scene.swap_enabled);
    apply_result(view, scene);
    let buttons: Vec<SharedString> = scene.buttons.iter().map(|b| b.as_str().into()).collect();
    view.set_buttons(ModelRc::new(VecModel::from(buttons)));
}

/// Sets the result, status line and progress card of the window from `scene`.
fn apply_result(view: &TranslationWindow, scene: &Scene) {
    view.set_has_result(scene.result.is_some());
    view.set_result(scene.result.as_deref().unwrap_or_default().into());
    view.set_result_long(scene.result_long);
    view.set_translating(scene.translating);
    view.set_status(scene.status.as_str().into());
    view.set_status_ready(scene.status_ready);
    view.set_tone(match scene.tone {
        Tone::Normal => 0,
        Tone::Warning => 1,
        Tone::Error => 2,
    });
    view.set_has_card(scene.card.is_some());
    if let Some(card) = &scene.card {
        view.set_card_title(card.title.as_str().into());
        view.set_card_percent(card.percent.map_or(-1, |p| i32::try_from(p).unwrap_or(100)));
        view.set_card_detail(card.detail.as_str().into());
    }
}

/// Renders the model's window offscreen to `path`.
pub(super) fn write_snapshot(model: &Translation, path: &Path, scale: f32) -> Result<(), String> {
    let window = offscreen::install()?;
    let view = TranslationWindow::new().map_err(|e| format!("window: {e}"))?;
    crate::slint_ui::sync_theme(&view);
    view.set_go(true);
    set_options(&view);
    apply(&view, &model.scene());
    view.set_input_text(model.input.as_str().into());
    // The result card morphs to its height (220 ms); let that finish before the window is sized and drawn.
    view.show().map_err(|e| format!("show: {e}"))?;
    slint::platform::update_timers_and_animations();
    std::thread::sleep(Duration::from_millis(260));
    slint::platform::update_timers_and_animations();
    let total = (SIZE.0 + 2.0 * MARGIN, view.get_total_h());
    offscreen::render_png(&window, &view, total, scale, path)
}

/// Top-left corner, in physical pixels, of a window `size_dip` big (its transparent margin included) whose
/// panel sits at the top centre of the work area `work` (left, top, right, bottom) of a monitor at `scale`
/// pixels per DIP.
fn top_centre(work: (i32, i32, i32, i32), scale: f32, size_dip: (f32, f32)) -> (i32, i32) {
    let px = |dip: f32| rounded(dip * scale);
    (
        work.0 + (work.2 - work.0 - px(size_dip.0)) / 2,
        work.1 + px(TOP - MARGIN),
    )
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a window size or offset in pixels fits in i32"
)]
fn rounded(px: f32) -> i32 {
    px.round() as i32
}

#[cfg(windows)]
/// Where the window goes: the top centre of the work area of the monitor under the pointer.
fn place() -> (i32, i32) {
    let (work, dpi) = target_work_area();
    #[allow(
        clippy::cast_precision_loss,
        reason = "a monitor DPI is far below f32's exact integer range"
    )]
    let scale = dpi as f32 / DEFAULT_DPI as f32;
    let size = (SIZE.0 + 2.0 * MARGIN, SIZE.1 + 2.0 * MARGIN);
    top_centre((work.left, work.top, work.right, work.bottom), scale, size)
}

/// Linux: the compositor places the window, so there is no work area to centre in.
#[cfg(not(windows))]
fn place() -> (i32, i32) {
    (0, 0)
}

#[cfg(windows)]
/// The work area and effective DPI of the monitor under the pointer.
fn target_work_area() -> (RECT, u32) {
    // SAFETY: monitor queries with valid out-pointers; MONITORINFO is plain data.
    unsafe {
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&raw mut point);
        let mon = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &raw mut info);
        let (mut dpi_x, mut dpi_y) = (DEFAULT_DPI, DEFAULT_DPI);
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) != 0 {
            dpi_x = DEFAULT_DPI;
        }
        (info.rcWork, dpi_x.max(1))
    }
}

#[cfg(windows)]
/// Gives the window the foreground. When another thread owns it (the keyboard-hook fallback has no
/// foreground right), input is attached to that thread for the switch, as the C# `ForceForeground`.
fn bring_to_front(hwnd: HWND) {
    // SAFETY: plain window and thread queries/changes on live handles; input is detached again.
    unsafe {
        let foreground = GetForegroundWindow();
        let this_thread = GetCurrentThreadId();
        let other = if foreground.is_null() || foreground == hwnd {
            0
        } else {
            GetWindowThreadProcessId(foreground, null_mut())
        };
        let attached =
            other != 0 && other != this_thread && AttachThreadInput(this_thread, other, 1) != 0;
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        if attached {
            AttachThreadInput(this_thread, other, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::top_centre;

    #[test]
    fn window_sits_centred_120_dips_below_the_work_area_top() {
        // 1920x1040 work area at 100%: (1920 - 612) / 2 = 654; the margin puts the window 26 DIPs above the panel.
        assert_eq!(
            top_centre((0, 0, 1920, 1040), 1.0, (612.0, 424.0)),
            (654, 94)
        );
        // A second monitor to the right at 150%: width 918 px, top 141 px.
        assert_eq!(
            top_centre((1920, 40, 3840, 1080), 1.5, (612.0, 424.0)),
            (1920 + (1920 - 918) / 2, 40 + 141)
        );
    }
}
