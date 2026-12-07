//! The notch window: a topmost, non-activating `DirectComposition` popup flush with the screen top.
//!
//! The window is sized for the fully expanded notch; the area outside the current notch shape is
//! transparent to the mouse, so the collapsed notch never blocks what is underneath.
//!
//! Pointer and keyboard input reaches the shell through `on_input` and `on_click`: a press that starts a
//! drag captures the mouse until release, the wheel scrolls the page under the pointer, and keys are
//! delivered only while a page holds the keyboard (the window then drops its no-activate style).

#[cfg(windows)]
use std::cell::{Cell, RefCell};
#[cfg(windows)]
use std::mem::{size_of, zeroed};
use std::path::Path;
#[cfg(windows)]
use std::ptr::{null, null_mut};

#[cfg(windows)]
use vnotch_core::platform::geometry::{CenteredBoundsRequest, calculate_centered_bounds};
#[cfg(windows)]
use vnotch_core::platform::shell_state::NotchView;
#[cfg(windows)]
use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, GetMonitorInfoW,
    HRGN, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, RGN_OR, ScreenToClient,
    SetWindowRgn,
};
#[cfg(windows)]
use windows_sys::Win32::System::DataExchange::AddClipboardFormatListener;
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(windows)]
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
#[cfg(windows)]
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN,
    VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GWLP_USERDATA,
    GetCursorPos, GetWindowLongPtrW, HTCLIENT, HWND_TOPMOST, IDC_ARROW, KillTimer, LoadCursorW,
    MA_NOACTIVATE, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_ACTIVATE, WM_APP, WM_CAPTURECHANGED, WM_CHAR,
    WM_COMMAND, WM_CONTEXTMENU, WM_COPYDATA, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_NCHITTEST, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_CLIPBOARDUPDATE, WM_GETOBJECT,
};

#[cfg(windows)]
use std::sync::atomic::{AtomicIsize, Ordering};

#[cfg(windows)]
use crate::banner::{Gate, Step};
#[cfg(windows)]
use crate::gfx::{EAR_HEIGHT_DIP, EAR_WIDTH_DIP, Gfx};
#[cfg(windows)]
use crate::glass::GlassLook;
#[cfg(windows)]
use crate::greeting::NotchSize;
#[cfg(windows)]
use crate::hub::{self, WM_HUB_REQUEST};
#[cfg(windows)]
use crate::log;
use crate::runtime::Metrics;
#[cfg(windows)]
use crate::runtime::{Overlay, Runtime};
#[cfg(windows)]
use crate::settings_ui;
#[cfg(windows)]
use crate::tray::{CMD_CHECK_UPDATES, CMD_QUIT, CMD_RESTART, CMD_WHATS_NEW, TRAY_MSG, Tray};
#[cfg(windows)]
use crate::wide::wide;
#[cfg(windows)]
use crate::widgets::input::{Key, KeyboardRequest, join_utf16};
#[cfg(windows)]
use crate::widgets::Shell;
#[cfg(windows)]
use crate::widgets;
#[cfg(windows)]
use crate::{changelog_window, cli, updates};

/// Window class of the shell; also how a second launch finds the running one.
pub const CLASS_NAME: &str = "VNotchRustShell";
/// The shell window once created, read by [`request_quit`].
#[cfg(windows)]
static SHELL_WINDOW: AtomicIsize = AtomicIsize::new(0);
#[cfg(windows)]
const TRAY_ATTEMPTS: u32 = 10;
#[cfg(windows)]
const TRAY_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(500);
#[cfg(windows)]
const WM_FRAME: u32 = WM_APP + 2;
#[cfg(windows)]
const TIMER_HOVER: usize = 1;
#[cfg(windows)]
const TIMER_CLOCK: usize = 2;
#[cfg(windows)]
const TIMER_GLASS: usize = 3;
/// Ambient frame pacing: re-arms the next frame while only the visualizer animates.
#[cfg(windows)]
const TIMER_FRAME: usize = 4;
/// Fullscreen poll: hides the notch while a fullscreen window covers its monitor.
#[cfg(windows)]
const TIMER_FULLSCREEN: usize = 5;
/// Idle poll: hides the notch once it has been empty and idle for the configured delay.
#[cfg(windows)]
const TIMER_IDLE: usize = 6;
/// `MK_LBUTTON` in the wheel/move `wParam`.
#[cfg(windows)]
const MK_LBUTTON: usize = 0x0001;
/// `WA_INACTIVE` in the activation `wParam`.
#[cfg(windows)]
const WA_INACTIVE: usize = 0;

pub(crate) mod autohide;
pub(crate) mod commands;
pub(crate) mod drag;
pub(crate) mod hotkey;
pub(crate) mod hover;
pub(crate) mod pill_flow;
pub(crate) mod pin;
pub(crate) mod status;
#[cfg(windows)]
mod uia;

#[cfg(windows)]
struct State {
    metrics: Cell<Metrics>,
    /// Whether the notch is wanted on screen (the tray's Hide Notch toggle).
    visible: Cell<bool>,
    shell: Shell,
    tray: Tray,
    taskbar_created: u32,
    rt: RefCell<Runtime>,
    /// The high surrogate of a character whose low half has not arrived (`WM_CHAR`).
    pending_high: Cell<Option<u16>>,
    /// The window drag of a press on the notch body, while `AllowNotchDragging` is on.
    window_drag: Cell<Option<drag::WindowDrag>>,
    /// Whether the window is shown: `visible`, and not hidden by fullscreen or idle.
    shown: Cell<bool>,
    /// Whether Invisible mode is on: the tray icon is removed and captures skip the notch.
    invisible: Cell<bool>,
    /// Fullscreen and idle auto-hide state.
    auto: autohide::AutoHide,
    /// Hover expansion and collapse timers.
    hover: hover::HoverTiming,
    /// The registered global shortcuts.
    hotkeys: hotkey::Hotkeys,
    /// The debug and performance HUD over the open page, on while `enable_debug_mode` is set.
    hud: crate::debug_hud::DebugHud,
    /// Drift and cursor reach of the folded pill's liquid edge.
    flow: RefCell<pill_flow::PillFlow>,
}

/// Creates and shows the notch window and its tray icon.
///
/// # Errors
/// Returns a message when the window, the GPU chain or the tray icon cannot be set up.
#[cfg(windows)]
pub fn create(metrics: &Metrics, shell: Shell, exe_dir: &Path) -> Result<HWND, String> {
    let taskbar_msg = wide("TaskbarCreated");
    let page_size = widgets::page_size(shell.view(), metrics.island);
    shell.set_pill_shape(crate::widgets::timer_paint::PillShape {
        radius: metrics.radius as f32,
        island: metrics.island,
    });
    let state = Box::new(State {
        metrics: Cell::new(*metrics),
        visible: Cell::new(true),
        shell,
        tray: Tray::new(exe_dir),
        // SAFETY: `taskbar_msg` is NUL-terminated and outlives the call.
        taskbar_created: unsafe { RegisterWindowMessageW(taskbar_msg.as_ptr()) },
        rt: RefCell::new(Runtime::new(metrics, page_size)),
        pending_high: Cell::new(None),
        window_drag: Cell::new(None),
        shown: Cell::new(false),
        invisible: Cell::new(settings_ui::live::current().invisible_mode),
        auto: autohide::AutoHide::default(),
        hover: hover::HoverTiming::default(),
        hotkeys: hotkey::Hotkeys::default(),
        hud: crate::debug_hud::DebugHud::new(settings_ui::live::current().enable_debug_mode),
        flow: RefCell::default(),
    });
    let hwnd = create_window(state)?;
    SHELL_WINDOW.store(hwnd as isize, Ordering::Release);
    // SAFETY: `hwnd` is the live window created above; its state is attached in WM_NCCREATE.
    unsafe { start_greeting(hwnd) };
    settings_ui::live::subscribe(hwnd);
    if let Err(e) = show(hwnd) {
        // SAFETY: `hwnd` is the live window created above; WM_DESTROY reclaims its state.
        unsafe {
            DestroyWindow(hwnd);
        }
        return Err(e);
    }
    Ok(hwnd)
}

/// Excludes the notch from screen captures while the glass needs it or Invisible mode is on (C#
/// `LiquidGlassController` and `WindowAnimationPolicy.SetInvisibleMode`): a duplicated desktop must show
/// what is behind the notch, not the notch itself.
///
/// # Safety
/// `hwnd` must be the live notch window and `st` its state, called on its UI thread.
#[cfg(windows)]
unsafe fn sync_capture(hwnd: HWND, st: &State) {
    let excluded = st.metrics.get().glass.is_some() || st.invisible.get();
    let affinity = if excluded {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    // SAFETY: `hwnd` is the live notch window.
    if unsafe { SetWindowDisplayAffinity(hwnd, affinity) } == 0 {
        log::error(
            "NOTCH",
            "SetWindowDisplayAffinity failed; the notch may show in captures",
        );
    }
}

/// Invisible mode (C# `WindowAnimationPolicy.SetInvisibleMode` and `UpdateInvisibleTrayVisibility`): the tray
/// icon leaves the notification area and the notch leaves screen captures; turning the mode off restores both.
///
/// # Safety
/// `hwnd` must be the live notch window and `st` its state, called on its UI thread.
#[cfg(windows)]
unsafe fn sync_invisible(hwnd: HWND, st: &State, invisible: bool) {
    if st.invisible.replace(invisible) == invisible {
        return;
    }
    crate::app_window::set_invisible(invisible);
    if invisible {
        st.tray.remove(hwnd);
    } else if !st.tray.add(hwnd) {
        log::error(
            "TRAY",
            "Shell_NotifyIconW(NIM_ADD) failed after Invisible mode was turned off",
        );
    }
    // SAFETY: forwarded caller contract.
    unsafe { sync_capture(hwnd, st) };
}

/// Places the window, shows it and registers the tray icon; any failure aborts startup.
///
/// The shell may still be starting at logon, so the tray registration is retried briefly.
#[cfg(windows)]
fn show(hwnd: HWND) -> Result<(), String> {
    // SAFETY: `hwnd` is a live window created by `create_window`; state was attached in WM_NCCREATE.
    unsafe {
        place(hwnd)?;
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let st = state_ref(hwnd).ok_or_else(|| "window state missing".to_owned())?;
        st.shown.set(true);
        sync_capture(hwnd, st);
        hotkey::register_invisible(hwnd);
        hotkey::register_notes(hwnd);
        hotkey::apply_clipboard(hwnd, st, &settings_ui::live::current().clipboard_hotkey);
        hotkey::apply_capture(hwnd, st, &settings_ui::live::current());
        let settings = settings_ui::live::current();
        hotkey::apply_plain_paste(hwnd, st, &settings.clipboard_plain_paste_hotkey);
        hotkey::apply_recording(hwnd, st, &settings_ui::live::current().recording_hotkey);
        hotkey::apply_spotlight(hwnd, st, &crate::spotlight_ui::hotkey_gesture(&settings));
        register_clipboard(hwnd, st);
        render_frame(hwnd);
        start_timers(hwnd, st);
        autohide::sync(hwnd, st);
        if st.invisible.get() {
            return Ok(());
        }
        for attempt in 0..TRAY_ATTEMPTS {
            if st.tray.add(hwnd) {
                return Ok(());
            }
            log::error(
                "TRAY",
                &format!("Shell_NotifyIconW(NIM_ADD) failed (attempt {attempt})"),
            );
            std::thread::sleep(TRAY_RETRY_DELAY);
        }
    }
    Err("tray icon could not be registered".to_owned())
}

/// Registers the clipboard drop target and the format listener that follows copies.
#[cfg(windows)]
fn register_clipboard(hwnd: HWND, st: &State) {
    if crate::clipboard_drop::register(hwnd.cast(), st.shell.drop_sink()).is_err() {
        log::error(
            "CLIPBOARD",
            "drop target not registered; files cannot be dropped",
        );
    }
    // SAFETY: `hwnd` is the live notch window, called on its UI thread.
    if unsafe { AddClipboardFormatListener(hwnd) } == 0 {
        log::error(
            "CLIPBOARD",
            "AddClipboardFormatListener failed; history will not follow copies",
        );
    }
}

/// # Safety
/// `hwnd` must be a live window owned by this module.
#[cfg(windows)]
unsafe fn start_timers(hwnd: HWND, st: &State) {
    // SAFETY: forwarded caller contract; timers are killed with the window.
    unsafe {
        SetTimer(hwnd, TIMER_CLOCK, 33, None);
        if let Some(look) = st.metrics.get().glass {
            SetTimer(hwnd, TIMER_GLASS, look.poll_ms(), None);
        }
        hover::sync_timer(hwnd, st);
    }
}

#[cfg(windows)]
fn register_class(class: &[u16]) -> Option<HINSTANCE> {
    // SAFETY: `class` is NUL-terminated and outlives the call; the struct is fully initialized.
    unsafe {
        let hinst = GetModuleHandleW(null());
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
            hIconSm: null_mut(),
        };
        (RegisterClassExW(&raw const wc) != 0).then_some(hinst)
    }
}

#[cfg(windows)]
fn create_window(state: Box<State>) -> Result<HWND, String> {
    let class = wide(CLASS_NAME);
    let title = wide(vnotch_core::branding::DISPLAY_NAME);
    let hinst = register_class(&class).ok_or_else(|| "RegisterClassExW failed".to_owned())?;
    // SAFETY: every pointer outlives the call; ownership of `state` moves to the window
    // (reclaimed in WM_DESTROY).
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            hinst,
            Box::into_raw(state).cast_const().cast(),
        )
    };
    if hwnd.is_null() {
        return Err("CreateWindowExW failed".to_owned());
    }
    Ok(hwnd)
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn state_ref<'a>(hwnd: HWND) -> Option<&'a State> {
    // SAFETY: the caller guarantees `hwnd` is live; GWLP_USERDATA holds our Box<State> or 0.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const State;
    // SAFETY: a non-null pointer was produced by `Box::into_raw` and is freed only in WM_DESTROY.
    unsafe { ptr.as_ref() }
}

/// The DPI scale of the primary monitor (physical pixels per DIP).
#[cfg(windows)]
pub fn primary_scale() -> f64 {
    f64::from(primary_monitor().1) / 96.0
}

/// The primary monitor's rectangle in screen pixels and its effective DPI (at least 96).
#[cfg(windows)]
pub(crate) fn primary_monitor() -> (RECT, u32) {
    // SAFETY: Win32 monitor queries with valid out-pointers; MONITORINFO is plain data.
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &raw mut info);
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y);
        (info.rcMonitor, dpi_x.max(96))
    }
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn place(hwnd: HWND) -> Result<(), String> {
    // SAFETY: forwarded caller contract.
    let st = unsafe { state_ref(hwnd) }.ok_or_else(|| "window state missing".to_owned())?;
    let cfg = settings_ui::live::current();
    let (bounds, dpi) = drag::placement_display(&cfg).unwrap_or_else(primary_monitor);
    let scale = f64::from(dpi) / 96.0;
    let (left, width, height) = calculate_centered_bounds(CenteredBoundsRequest {
        screen_left: bounds.left,
        screen_width: bounds.right - bounds.left,
        width_dip: widgets::MAX_PAGE_SIZE.0 + 2.0 * f64::from(EAR_WIDTH_DIP),
        height_dip: widgets::MAX_PAGE_SIZE.1 + st.metrics.get().top_offset_dip(),
        dpi_scale: scale,
    });
    let metrics = st.metrics.get();
    let notch = (metrics.width, metrics.height + metrics.top_offset_dip());
    let frame = drag::SpotFrame {
        bounds,
        scale,
        notch,
    };
    let (left, top) = drag::custom_origin(&cfg, frame, width).unwrap_or((left, bounds.top));
    // SAFETY: forwarded caller contract.
    unsafe { move_window(hwnd, (left, top), (width, height)) };
    let mut rt = st.rt.borrow_mut();
    rt.scale = scale;
    rt.window_left = left;
    rt.window_top = top;
    rt.window_width = width;
    rt.region = None;
    log_geometry(&rt, &st.metrics.get());
    ensure_gfx(
        hwnd,
        &mut rt,
        (width.max(1) as u32, height.max(1) as u32),
        dpi,
    )
}

/// Moves `hwnd` to (`left`, `top`) at `width` x `height` pixels, topmost, without activating it.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn move_window(hwnd: HWND, origin: (i32, i32), size: (i32, i32)) {
    // SAFETY: forwarded caller contract.
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            origin.0,
            origin.1,
            size.0,
            size.1,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

/// Logs the collapsed notch and ear geometry in window pixels, for the smoke test's click probes.
#[cfg(windows)]
fn log_geometry(rt: &Runtime, metrics: &Metrics) {
    let collapsed = metrics.width * rt.scale;
    let left = ((f64::from(rt.window_width) - collapsed) / 2.0).floor() as i32;
    let ear = (f64::from(EAR_WIDTH_DIP) * rt.scale).ceil() as i32;
    let ear_height = (f64::from(EAR_HEIGHT_DIP) * rt.scale).ceil() as i32;
    log::info(
        "NOTCH",
        &format!("geometry collapsed_left={left} ear_w={ear} ear_h={ear_height}"),
    );
}

#[cfg(windows)]
fn ensure_gfx(hwnd: HWND, rt: &mut Runtime, size: (u32, u32), dpi: u32) -> Result<(), String> {
    if rt.gfx.as_ref().map(Gfx::size) == Some(size) {
        return Ok(());
    }
    rt.gfx = Some(Gfx::new(hwnd, size.0, size.1).map_err(|e| format!("GPU init failed: {e}"))?);
    if let Some(gfx) = rt.gfx.as_ref() {
        gfx.set_shadow(settings_ui::live::current().enable_shadow);
    }
    rt.render_failed = false;
    log::info(
        "GFX",
        &format!("swap chain {}x{} (dpi {dpi})", size.0, size.1),
    );
    Ok(())
}

/// Starts the startup greeting (when its setting is on) from the collapsed notch to the current page.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn start_greeting(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    let rt = st.rt.borrow();
    let metrics = st.metrics.get();
    let collapsed = NotchSize {
        width_dip: metrics.width,
        height_dip: metrics.height,
        radius_dip: metrics.radius,
    };
    let (width_dip, height_dip) = st.shell.page_size_now(metrics.island);
    let expanded = NotchSize {
        width_dip,
        height_dip,
        radius_dip: metrics.expanded_radius,
    };
    st.shell.start_greeting(rt.now_ms(), collapsed, expanded);
}

/// The outline the greeting imposes at `now`, if it is playing.
#[cfg(windows)]
fn greeting_overlay(st: &State, now: f64) -> Option<Overlay> {
    st.shell.greeting_outline(now).map(|g| Overlay {
        width: g.width_dip,
        height: g.height_dip,
        radius: g.radius_dip,
        content_alpha: g.content_alpha,
        notch_alpha: g.notch_alpha,
    })
}

/// The collapsed pill grown into the volume HUD at `now`, while it shows or morphs. The HUD draws its own
/// content, so the outline's content opacity is zero.
#[cfg(windows)]
fn volume_overlay(st: &State, now: f64) -> Option<Overlay> {
    let metrics = st.metrics.get();
    let (width, height, radius) = st.shell.volume_outline(
        now,
        (metrics.width, metrics.height, metrics.radius),
        metrics.island,
    )?;
    Some(Overlay {
        width,
        height,
        radius,
        content_alpha: 0.0,
        notch_alpha: 1.0,
    })
}

/// Applies what a banner step asks of the outline.
#[cfg(windows)]
fn apply_step(rt: &mut Runtime, step: Step) {
    match step {
        Step::Morph(morph) => rt.morph_banner(morph),
        Step::Idle => {}
    }
}

/// Whether the pointer is over the outline drawn now, in screen pixels.
#[cfg(windows)]
fn pointer_over_outline(rt: &Runtime, metrics: &Metrics) -> bool {
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: `cursor` is a valid out-pointer.
    unsafe {
        GetCursorPos(&raw mut cursor);
    }
    let (width, height) = rt.shape_px(metrics);
    let (ox, oy) = rt.offset_px(metrics);
    let left = f64::from(rt.window_left) + (f64::from(rt.window_width) - width) / 2.0 + ox;
    let top = f64::from(rt.window_top) + metrics.top_offset_dip() * rt.scale + oy;
    let (x, y) = (f64::from(cursor.x), f64::from(cursor.y));
    (left..=left + width).contains(&x) && (top..=top + height).contains(&y)
}

/// The pointer in window pixels.
#[cfg(windows)]
fn pointer_in_window(rt: &Runtime) -> (f32, f32) {
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: `cursor` is a valid out-pointer.
    unsafe {
        GetCursorPos(&raw mut cursor);
    }
    (
        (cursor.x - rt.window_left) as f32,
        (cursor.y - rt.window_top) as f32,
    )
}

/// The folded pill's liquid motion for the frame at `now`.
#[cfg(windows)]
fn pill_motion(st: &State, rt: &Runtime, now: f64) -> crate::gfx::PillMotion {
    let metrics = st.metrics.get();
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: `cursor` is a valid out-pointer.
    unsafe {
        GetCursorPos(&raw mut cursor);
    }
    let (width, height) = rt.shape_px(&metrics);
    let (ox, oy) = rt.offset_px(&metrics);
    let left = (f64::from(rt.window_width) - width) / 2.0 + ox;
    let top = metrics.top_offset_dip() * rt.scale + oy;
    let at = pill_flow::Placement {
        pill: (left as f32, width as f32, (top + height) as f32),
        cursor: (
            (cursor.x - rt.window_left) as f32,
            (cursor.y - rt.window_top) as f32,
        ),
        scale: rt.scale as f32,
    };
    st.shell.set_pet_pointer(at.cursor);
    let motion = st
        .flow
        .borrow_mut()
        .step(now, &at, &settings_ui::live::current());
    crate::gfx::PillMotion {
        ripple: st.shell.pill_ripple(now),
        ..motion
    }
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn request_frame(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    let mut rt = st.rt.borrow_mut();
    if !rt.frame_pending {
        rt.frame_pending = true;
        // SAFETY: posting to our own live window.
        unsafe {
            PostMessageW(hwnd, WM_FRAME, 0, 0);
        }
    }
}

/// The scene to draw at `now` in `look`, with the folded pill's liquid motion applied to it and to the shell.
#[cfg(windows)]
fn frame_scene(
    st: &State,
    rt: &Runtime,
    now: f64,
    look: crate::widgets::pill_look::PillLook,
) -> crate::gfx::Scene {
    let motion = pill_motion(st, rt, now);
    st.shell.set_pill_motion(motion);
    let mut scene = crate::gfx::Scene {
        pill: motion,
        ..rt.scene(&st.metrics.get())
    };
    look.apply(&mut scene);
    scene
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn render_frame(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    let (keep_going, ambient_ms) = {
        let mut rt = st.rt.borrow_mut();
        rt.frame_pending = false;
        let now = rt.now_ms();
        st.shell.set_frame_time(now);
        rt.set_banner_offset(st.shell.banner_shell_offset(now));
        rt.set_pill_width(st.shell.pill_target_width(), &st.metrics.get());
        rt.set_overlay(greeting_overlay(st, now).or_else(|| volume_overlay(st, now)));
        let look = st.shell.pill_look();
        let scene = frame_scene(st, &rt, now, look);
        // SAFETY: forwarded caller contract.
        unsafe {
            apply_region(
                hwnd,
                &mut rt,
                &scene,
                look == crate::widgets::pill_look::PillLook::Garland,
            );
        };
        draw_hud(st, &mut rt, &scene);
        frame_pacing(st, &rt, now)
    };
    if let Some(ms) = ambient_ms {
        // A timer lets input, timers and paint run between frames; a repost would not.
        // SAFETY: arming our own timer on a live window.
        unsafe { SetTimer(hwnd, TIMER_FRAME, ms, None) };
    } else if keep_going {
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    }
}

/// Paints the scene on the HUD, logging the first failure only.
#[cfg(windows)]
fn draw_hud(st: &State, rt: &mut Runtime, scene: &crate::gfx::Scene) {
    if let Some(gfx) = rt.gfx.as_ref()
        && let Err(e) = st.hud.render(gfx, scene, &st.shell)
        && !rt.render_failed
    {
        log::error("GFX", &format!("render failed: {e}"));
        rt.render_failed = true;
    }
}

/// Whether the next frame is smooth or ambient, and the timer delay that paces it: `(keep going, ambient ms)`.
#[cfg(windows)]
fn frame_pacing(st: &State, rt: &Runtime, now: f64) -> (bool, Option<u32>) {
    let smooth = rt.animating()
        || st.shell.greeting_busy(now)
        || st.shell.banner_animating(now)
        || st.shell.wants_smooth_frames();
    let ambient = !smooth && st.shell.wants_frames();
    let shell_ms = ambient.then(|| st.shell.ambient_frame_ms());
    let timer_ms = if smooth {
        None
    } else {
        st.hud.pace(shell_ms, rt.is_expanded())
    };
    (smooth || ambient, timer_ms)
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn set_expanded(hwnd: HWND, expanded: bool) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    if expanded {
        if !st.rt.borrow().is_expanded() && !settings_ui::live::current().reopen_last_view_on_expand
        {
            st.shell.set_view(NotchView::Media);
        }
        st.shell.dismiss_completion();
        if st.shell.banner_cancel_immediate() {
            st.rt.borrow_mut().cancel_banner();
        }
        st.shell.on_expanded();
    } else {
        st.shell.focus_lost();
        st.shell.on_collapsed();
    }
    st.rt.borrow_mut().set_expanded(expanded, &st.metrics.get());
    log::info("NOTCH", &format!("expanded={expanded}"));
    // SAFETY: forwarded caller contract.
    unsafe { request_frame(hwnd) };
}

/// Pixels of room the window region leaves below the folded pill for its edge reaching toward the cursor.
#[cfg(windows)]
fn reach_pad(rt: &Runtime, ears: bool) -> i32 {
    if ears && !rt.is_expanded() {
        (f64::from(crate::gfx::EDGE_ROOM_DIP) * rt.scale).ceil() as i32
    } else {
        0
    }
}

/// Clips the window to the notch body plus its two top ears, so the transparent remainder of the
/// expanded-size window neither draws nor receives clicks (`HTTRANSPARENT` only reaches windows of
/// this thread).
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn apply_region(hwnd: HWND, rt: &mut Runtime, scene: &crate::gfx::Scene, capsule: bool) {
    let left = ((f64::from(rt.window_width) - f64::from(scene.width)) / 2.0
        + f64::from(scene.offset.0))
    .floor() as i32;
    let top = f64::from(scene.top + scene.offset.1).ceil() as i32;
    let right = left + scene.width.ceil() as i32;
    let bottom = top + scene.height.ceil() as i32;
    let (rects, radius, round) = if capsule {
        crate::widgets::pill_garland::region((left, top, right, bottom), rt.scale)
    } else {
        flared_region(rt, scene, (left, top, right, bottom))
    };
    if rt.region == Some((rects, radius)) {
        return;
    }
    // SAFETY: the combined region is handed to the window, which then owns it.
    unsafe {
        let combined = union_region(&rects, round);
        if SetWindowRgn(hwnd, combined, 0) == 0 {
            DeleteObject(combined);
            return;
        }
    }
    rt.region = Some((rects, radius));
}

/// The region of the flared notch: the body rectangles and the ears, with the rounded bottom corners and the room the
/// edge reaches toward the cursor. Returns the rectangles, the corner radius and the round rectangle.
#[cfg(windows)]
fn flared_region(
    rt: &Runtime,
    scene: &crate::gfx::Scene,
    (left, top, right, bottom): (i32, i32, i32, i32),
) -> crate::widgets::pill_garland::Region {
    let ear = (f64::from(EAR_WIDTH_DIP) * rt.scale).ceil() as i32;
    let ear_height = (f64::from(EAR_HEIGHT_DIP) * rt.scale).ceil() as i32;
    // The bottom corners are rounded: the rectangle stops one radius above the bottom, and the round rectangle
    // below supplies the corners. Its top corners lie under the rectangle, so the union is the panel shape.
    let radius = scene.radius.round() as i32;
    let body = (left, top, right, bottom - radius);
    // Without flares the two ear rectangles are empty, which the combined region ignores.
    let (left_ear, right_ear) = if scene.ears {
        (
            (left - ear, 0, left, ear_height),
            (right, 0, right + ear, ear_height),
        )
    } else {
        ((0, 0, 0, 0), (0, 0, 0, 0))
    };
    let round = (left, top, right, bottom + reach_pad(rt, scene.ears), radius);
    ([body, left_ear, right_ear], radius, round)
}

/// Builds the window region: the rectangles united, plus the round rectangle `round` (`left, top, right, bottom,
/// corner radius`) when its radius is positive.
///
/// # Safety
/// The caller takes ownership of the returned region and must hand it to the window or delete it.
#[cfg(windows)]
unsafe fn union_region(
    rects: &[(i32, i32, i32, i32); 3],
    round: (i32, i32, i32, i32, i32),
) -> HRGN {
    // SAFETY: every region created here is combined into `combined` and deleted before returning.
    unsafe {
        let combined = CreateRectRgn(0, 0, 0, 0);
        for rect in rects {
            let part = CreateRectRgn(rect.0, rect.1, rect.2, rect.3);
            CombineRgn(combined, combined, part, RGN_OR);
            DeleteObject(part);
        }
        let (left, top, right, bottom, radius) = round;
        if radius > 0 {
            let part = CreateRoundRectRgn(left, top, right, bottom, 2 * radius, 2 * radius);
            CombineRgn(combined, combined, part, RGN_OR);
            DeleteObject(part);
        }
        combined
    }
}

/// The page-space point (DIPs from the notch's top-left) of a client pixel, and whether the notch is
/// expanded.
#[cfg(windows)]
fn page_screen_origin(hwnd: HWND, st: &State) -> (f32, f32) {
    let rt = st.rt.borrow();
    let (width, _) = rt.shape_px(&st.metrics.get());
    let left = (f64::from(rt.window_width) - width) / 2.0;
    let top = st.metrics.get().top_offset_dip() * rt.scale;
    let mut pt = POINT {
        x: left.round() as i32,
        y: top.round() as i32,
    };
    // SAFETY: `hwnd` is a live window on this thread.
    unsafe { ClientToScreen(hwnd, &raw mut pt) };
    (
        (f64::from(pt.x) / rt.scale) as f32,
        (f64::from(pt.y) / rt.scale) as f32,
    )
}

#[cfg(windows)]
fn dip_point(st: &State, client_x: f64, client_y: f64) -> (bool, f32, f32) {
    let rt = st.rt.borrow();
    let (width, _) = rt.shape_px(&st.metrics.get());
    let left = (f64::from(rt.window_width) - width) / 2.0;
    (
        rt.is_expanded(),
        ((client_x - left) / rt.scale) as f32,
        (client_y / rt.scale - st.metrics.get().top_offset_dip()) as f32,
    )
}

/// The page-space point of a `WM_LBUTTON*` `lParam` (client pixels, signed 16-bit).
#[cfg(windows)]
fn dip_from_lparam(st: &State, lp: LPARAM) -> (bool, f32, f32) {
    let client_x = f64::from((lp & 0xffff) as u16 as i16);
    let client_y = f64::from(((lp >> 16) & 0xffff) as u16 as i16);
    dip_point(st, client_x, client_y)
}

/// The collapsed pill's size in DIPs.
#[cfg(windows)]
fn pill_size(st: &State) -> (f32, f32) {
    let m = st.metrics.get();
    (st.rt.borrow().outline(&m).width as f32, m.height as f32)
}

/// Client pixels of a `WM_LBUTTON*` / `WM_MOUSEMOVE` `lParam` in window DIPs.
#[cfg(windows)]
fn window_dip_from_lparam(st: &State, lp: LPARAM) -> (f64, f64) {
    let client_x = f64::from((lp & 0xffff) as u16 as i16);
    let client_y = f64::from(((lp >> 16) & 0xffff) as u16 as i16);
    let scale = st.rt.borrow().scale;
    (client_x / scale, client_y / scale)
}

/// Handles a left click at client position `lp`: a page control, a tab, or expanding or collapsing the
/// notch. Clicks are ignored while the greeting or a banner plays.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_click(hwnd: HWND, lp: LPARAM) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    if st.shell.greeting_active(st.rt.borrow().now_ms()) || st.shell.banner_open() {
        return;
    }
    let (expanded, x, y) = dip_from_lparam(st, lp);
    if expanded {
        // SAFETY: forwarded caller contract.
        unsafe { click_page(hwnd, st, x, y) };
    } else {
        st.shell.suppress_compact_wheel();
        if Shell::click_recording(x, y, pill_size(st)) {
            // SAFETY: forwarded caller contract.
            unsafe { request_frame(hwnd) };
        } else {
            match st.shell.click_completion(x, y, pill_size(st)) {
                crate::widgets::timer_page::CompletionClick::Inactive => {
                    // A press on the artwork keeps the notch collapsed with gesture controls on (C#
                    // `CompactThumbnailBorder_MouseLeftButtonDown`).
                    if !artwork_keeps_collapsed(st, x, y) {
                        // SAFETY: forwarded caller contract.
                        unsafe { set_expanded(hwnd, true) };
                    }
                }
                crate::widgets::timer_page::CompletionClick::Swallowed
                | crate::widgets::timer_page::CompletionClick::Dismissed => {
                    // SAFETY: forwarded caller contract.
                    unsafe { request_frame(hwnd) };
                }
                crate::widgets::timer_page::CompletionClick::Restart => {
                    st.shell
                        .set_view(vnotch_core::platform::shell_state::NotchView::Timer);
                    // SAFETY: forwarded caller contract.
                    unsafe { set_expanded(hwnd, true) };
                }
            }
        }
    }
    // SAFETY: forwarded caller contract.
    unsafe { apply_requests(hwnd, st) };
}

/// A click on the open notch: a page control, transport, camera or a tab, or else the notch body, which
/// collapses it.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn click_page(hwnd: HWND, st: &State, x: f32, y: f32) {
    st.shell.set_clipboard_origin(page_screen_origin(hwnd, st));
    // The tab strip is checked before the page: the clipboard page claims the whole header band as its own surface,
    // which swallowed clicks on the tabs once the active tab's label widened the strip.
    let tab = st.shell.tab_at(x, y);
    if status::press(st, x, y) || (tab.is_none() && st.shell.press_page(x, y)) {
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    } else if st.shell.press_transport(x, y) {
        log::info("NOTCH", "transport pressed");
    } else if st.shell.press_camera(x, y) {
        log::info("NOTCH", "camera pressed");
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    } else if let Some(view) = tab {
        st.shell.set_view(view);
        let metrics = st.metrics.get();
        st.rt
            .borrow_mut()
            .set_page_size(st.shell.page_size_now(metrics.island), &metrics);
        log::info("NOTCH", &format!("view={view:?}"));
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    } else if !pin::pinned() {
        // SAFETY: forwarded caller contract.
        unsafe { set_expanded(hwnd, false) };
    }
}

/// A window message on the input path, bundled to keep the handlers' signatures short.
#[derive(Clone, Copy)]
#[cfg(windows)]
struct Msg {
    id: u32,
    wp: WPARAM,
    lp: LPARAM,
}

/// Routes the pointer, wheel and keyboard messages to the shell, then applies the requests it made.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_input(hwnd: HWND, msg: Msg) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    let redraw = match msg.id {
        WM_KEYDOWN | WM_CHAR | WM_ACTIVATE => key_input(st, msg),
        // SAFETY: forwarded caller contract.
        _ => unsafe { pointer_input(hwnd, st, msg) },
    };
    if redraw {
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    }
    // SAFETY: forwarded caller contract.
    unsafe { apply_requests(hwnd, st) };
}

/// Asks Windows to report when the pointer leaves the window, so the Clipboard hover clears.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn track_leave(hwnd: HWND) {
    // SAFETY: `tme` is a plain value filled before the call.
    unsafe {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        TrackMouseEvent(&raw mut tme);
    }
}

/// Pointer movement: keeps any dragged banner, Clipboard hover, or seek drag in step with the pointer.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn pointer_move(hwnd: HWND, st: &State, msg: Msg) -> bool {
    // SAFETY: arms the leave notification for this window on its UI thread.
    unsafe { track_leave(hwnd) };
    let now = st.rt.borrow().now_ms();
    if st.shell.banner_pointer_down_active() {
        let pt = window_dip_from_lparam(st, msg.lp);
        let moved = st.shell.banner_pointer_move(pt, now);
        let offset = st.shell.banner_shell_offset(now);
        st.rt.borrow_mut().set_banner_offset(offset);
        return moved;
    }
    if st.shell.nav_pressed() {
        let (_, x, _) = dip_from_lparam(st, msg.lp);
        return st.shell.nav_move(x, now);
    }
    if drag::step(hwnd, st) {
        return false;
    }
    let (expanded, x, y) = dip_from_lparam(st, msg.lp);
    let hovered = if expanded {
        st.shell.hover_page(x, y)
    } else {
        st.shell.hover_pill(x, y, pill_size(st))
    };
    let dragged = if st.shell.is_dragging() {
        st.shell.drag_to(x);
        true
    } else {
        msg.wp & MK_LBUTTON != 0 && st.shell.drag_move(x, y)
    };
    hovered || dragged
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn banner_down(hwnd: HWND, st: &State, lp: LPARAM) -> bool {
    let now = st.rt.borrow().now_ms();
    if st.shell.greeting_active(now) || !st.shell.banner_interactive() {
        return false;
    }
    let pt = window_dip_from_lparam(st, lp);
    if st.shell.banner_pointer_down(pt, now) {
        // SAFETY: captures the mouse for this window on its UI thread.
        unsafe { SetCapture(hwnd) };
        return true;
    }
    false
}

/// # Safety
/// Must be called on the notch window's UI thread.
#[cfg(windows)]
unsafe fn banner_up(st: &State, lp: LPARAM) -> bool {
    if !st.shell.banner_pointer_down_active() {
        return false;
    }
    // SAFETY: releases this window's own capture.
    unsafe { ReleaseCapture() };
    let now = st.rt.borrow().now_ms();
    let pt = window_dip_from_lparam(st, lp);
    let step = st.shell.banner_pointer_up(pt, now);
    let mut rt = st.rt.borrow_mut();
    apply_step(&mut rt, step);
    rt.set_banner_offset(st.shell.banner_shell_offset(now));
    true
}

#[cfg(windows)]
fn banner_capture_lost(st: &State) -> bool {
    if !st.shell.banner_pointer_down_active() {
        return false;
    }
    let now = st.rt.borrow().now_ms();
    st.shell.banner_pointer_cancel(now);
    let offset = st.shell.banner_shell_offset(now);
    st.rt.borrow_mut().set_banner_offset(offset);
    true
}

/// Ends a tab-reorder press and a window drag at release (C# `NavIcon_PreviewMouseLeftButtonUp`,
/// `NotchWrapper_MouseLeftButtonUp`). Returns whether the press was a drag rather than a click.
#[cfg(windows)]
fn end_press(st: &State) -> bool {
    let now = st.rt.borrow().now_ms();
    let mut dragged = false;
    if st.shell.nav_pressed() {
        dragged = st.shell.nav_release(now);
        // SAFETY: releases this window's own capture, taken when the press began.
        unsafe { ReleaseCapture() };
    }
    let moved = drag::finish(st);
    dragged || moved
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn lbutton_down(hwnd: HWND, st: &State, lp: LPARAM) -> bool {
    // SAFETY: forwarded caller contract.
    if unsafe { banner_down(hwnd, st, lp) } {
        return true;
    }
    if st.shell.dismiss_tooltip() {
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    }
    let now = st.rt.borrow().now_ms();
    let (expanded, x, y) = dip_from_lparam(st, lp);
    if expanded && st.shell.nav_press(x, y, now) {
        // SAFETY: captures the mouse for this window on its UI thread.
        unsafe { SetCapture(hwnd) };
        return true;
    }
    let pill = !expanded && st.shell.press_pill(x, y, pill_size(st));
    let dragging = expanded && (st.shell.press_down(x, y) || st.shell.drag_start(x, y));
    let moving = !dragging && !pill && drag::begin(st);
    if dragging || moving {
        // SAFETY: captures the mouse for this window on its UI thread.
        unsafe { SetCapture(hwnd) };
    }
    dragging || moving
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn lbutton_up(hwnd: HWND, st: &State, lp: LPARAM) -> bool {
    // SAFETY: forwarded caller contract.
    if unsafe { banner_up(st, lp) } {
        return true;
    }
    if end_press(st) {
        return true;
    }
    let (_, x, y) = dip_from_lparam(st, lp);
    let seek = st.shell.release_drag(x, y);
    let ended = st.shell.drag_end();
    if seek || ended.is_some() {
        // SAFETY: releases this window's own capture.
        unsafe { ReleaseCapture() };
    }
    // A drag that never moved is a click (card and chip presses on the Clipboard page).
    if seek || ended == Some(false) {
        return true;
    }
    // SAFETY: forwarded caller contract.
    unsafe { on_click(hwnd, lp) };
    false
}

/// Pointer messages: a press that starts a drag captures the mouse; a release ends a drag or is a click.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn pointer_input(hwnd: HWND, st: &State, msg: Msg) -> bool {
    match msg.id {
        // SAFETY: forwarded caller contract.
        WM_LBUTTONDOWN => unsafe { lbutton_down(hwnd, st, msg.lp) },
        // SAFETY: forwarded caller contract.
        WM_MOUSEMOVE => unsafe { pointer_move(hwnd, st, msg) },
        WM_MOUSELEAVE => {
            let left = st.shell.pointer_left();
            if st.shell.banner_open() {
                st.shell.banner_hover(false);
            }
            left
        }
        WM_CLIPBOARDUPDATE => {
            st.shell.clipboard_changed();
            false
        }
        // SAFETY: forwarded caller contract.
        WM_LBUTTONUP => unsafe { lbutton_up(hwnd, st, msg.lp) },
        // SAFETY: forwarded caller contract.
        WM_MOUSEWHEEL => unsafe { on_wheel(hwnd, st, msg.wp, msg.lp) },
        WM_CAPTURECHANGED => {
            banner_capture_lost(st) || st.shell.drag_end().is_some() || end_press(st)
        }
        _ => false,
    }
}

/// Key messages: printable characters (UTF-16 units joined into characters), the editing keys, and
/// window activation.
#[cfg(windows)]
fn key_input(st: &State, msg: Msg) -> bool {
    match msg.id {
        WM_KEYDOWN => key_down(st, msg.wp),
        WM_CHAR => {
            let mut pending = st.pending_high.take();
            let joined = join_utf16(&mut pending, msg.wp as u16);
            st.pending_high.set(pending);
            joined
                .filter(|c| !c.is_control())
                .is_some_and(|c| st.shell.key(Key::Char(c)))
        }
        _ => {
            if msg.wp & 0xffff == WA_INACTIVE {
                st.shell.focus_lost();
            }
            true
        }
    }
}

/// A virtual key: Ctrl+V pastes the clipboard text into the focused field, other keys map through
/// [`key_from_vk`].
#[cfg(windows)]
fn key_down(st: &State, vk: WPARAM) -> bool {
    if vk == usize::from(b'V') && control_down() {
        return crate::window_kit::clipboard::get_text().is_some_and(|text| {
            text.chars()
                .filter_map(|c| match c {
                    '\n' => Some(Key::Enter),
                    c if c.is_control() => None,
                    c => Some(Key::Char(c)),
                })
                .fold(false, |used, key| st.shell.key(key) | used)
        });
    }
    if vk as u16 == VK_TAB {
        return st.shell.tab_key(shift_down());
    }
    key_from_vk(vk, control_down()).is_some_and(|key| st.shell.key(key))
}

#[cfg(windows)]
fn control_down() -> bool {
    // SAFETY: plain query with no pointers; the high bit is set while the key is down.
    let state = unsafe { GetKeyState(i32::from(VK_CONTROL)) };
    state < 0
}

#[cfg(windows)]
fn shift_down() -> bool {
    // SAFETY: plain query with no pointers; the high bit is set while the key is down.
    let state = unsafe { GetKeyState(i32::from(VK_SHIFT)) };
    state < 0
}

/// The wheel: `lParam` is in screen pixels, `wParam`'s high word the signed delta.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_wheel(hwnd: HWND, st: &State, wp: WPARAM, lp: LPARAM) -> bool {
    let mut point = POINT {
        x: i32::from((lp & 0xffff) as u16 as i16),
        y: i32::from(((lp >> 16) & 0xffff) as u16 as i16),
    };
    // SAFETY: `point` is a valid in-out pointer for the call.
    unsafe { ScreenToClient(hwnd, &raw mut point) };
    let (expanded, x, y) = dip_point(st, f64::from(point.x), f64::from(point.y));
    let raw = i32::from(((wp >> 16) & 0xffff) as u16 as i16);
    if !expanded {
        let now = st.rt.borrow().now_ms();
        return st.shell.compact_wheel(raw, now);
    }
    st.shell.wheel(x, y, raw)
}

/// Maps the editing keys delivered as virtual keys (`ctrl` held for the shortcuts); printable keys
/// come through `WM_CHAR`. The Clipboard page steps its cards with Up and Down as with Left and Right
/// (`ClipboardCardListBox`); the Notes editor moves between lines with them.
#[cfg(windows)]
fn key_from_vk(vk: WPARAM, ctrl: bool) -> Option<Key> {
    match vk as u16 {
        VK_RETURN => Some(Key::Enter),
        VK_ESCAPE => Some(Key::Escape),
        VK_BACK => Some(Key::Backspace),
        VK_DELETE => Some(Key::Delete),
        VK_LEFT => Some(Key::Left),
        VK_UP => Some(Key::Up),
        VK_RIGHT => Some(Key::Right),
        VK_DOWN => Some(Key::Down),
        VK_HOME => Some(Key::Home),
        VK_END => Some(Key::End),
        0x41 if ctrl => Some(Key::SelectAll),
        0x43 if ctrl => Some(Key::Copy),
        0x58 if ctrl => Some(Key::Cut),
        _ => None,
    }
}

/// Applies the keyboard and collapse requests the shell made during the last message.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn apply_requests(hwnd: HWND, st: &State) {
    if st.shell.take_collapse() {
        // SAFETY: forwarded caller contract.
        unsafe { set_expanded(hwnd, false) };
    }
    match st.shell.take_keyboard() {
        // SAFETY: forwarded caller contract.
        Some(KeyboardRequest::Acquire) => unsafe { set_keyboard(hwnd, true) },
        // SAFETY: forwarded caller contract.
        Some(KeyboardRequest::Release) => unsafe { set_keyboard(hwnd, false) },
        None => {}
    }
}

/// Lets the window take keyboard focus (`on`) or returns it to the non-activating state.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn set_keyboard(hwnd: HWND, on: bool) {
    let flag = WS_EX_NOACTIVATE as isize;
    // SAFETY: the window is live; the extended style is read and written back on its UI thread.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = if on { style & !flag } else { style | flag };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        if on {
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
        }
    }
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn glass_tick(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    let changed = st.rt.borrow().gfx.as_ref().is_some_and(Gfx::poll_backdrop);
    if changed {
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    }
}

/// Right click: dismisses the banner on screen, if any.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_right_click(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    if !st.shell.banner_open() {
        return;
    }
    let now = st.rt.borrow().now_ms();
    let step = st.shell.banner_dismiss(now);
    apply_step(&mut st.rt.borrow_mut(), step);
    log::info("NOTIFY", "dismissed by right click");
    // SAFETY: forwarded caller contract.
    unsafe { request_frame(hwnd) };
}

/// Whether a press on the compact artwork keeps the notch collapsed: gesture controls are on and media plays
/// (C# `CompactThumbnailBorder_MouseLeftButtonDown`).
#[cfg(windows)]
fn artwork_keeps_collapsed(st: &State, x: f32, y: f32) -> bool {
    settings_ui::live::current().enable_gesture_controls
        && st.shell.compact_thumb_at(x, y, pill_size(st))
        && st.shell.media_playing()
}

/// Middle click toggles play/pause while gesture controls are on, at most every 250 ms (C#
/// `NotchWrapper_PreviewMouseDown` and the `TogglePlayPauseInstantAsync` debounce).
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_middle_click(hwnd: HWND) {
    use std::sync::atomic::AtomicU64;
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    const DEBOUNCE_MS: u64 = 250;
    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    if !settings_ui::live::current().enable_gesture_controls {
        return;
    }
    // SAFETY: a plain monotonic clock read.
    let now = unsafe { GetTickCount64() };
    if now.saturating_sub(LAST_MS.load(Ordering::Relaxed)) < DEBOUNCE_MS {
        return;
    }
    LAST_MS.store(now, Ordering::Relaxed);
    st.shell.toggle_media_play_pause();
}

/// Whether the notch rests collapsed with no animation running.
#[cfg(windows)]
fn is_resting(rt: &Runtime) -> bool {
    !rt.is_expanded() && !rt.animating()
}

/// Steps the banners and keeps the page size current; returns whether the notch needs another frame.
#[cfg(windows)]
fn banner_tick(st: &State) -> bool {
    let mut rt = st.rt.borrow_mut();
    let now = rt.now_ms();
    let greeting = st.shell.greeting_active(now);
    let gate = Gate {
        can_present: is_resting(&rt) && !greeting,
        closed: rt.banner_closed(),
    };
    let metrics = st.metrics.get();
    let step = st.shell.tick_banners(now, gate, metrics.geometry());
    apply_step(&mut rt, step);
    rt.set_banner_offset(st.shell.banner_shell_offset(now));
    let page = st.shell.page_size_now(metrics.island);
    let (target_width, target_height) = rt.page_target();
    if (page.0 - target_width).abs() > 0.01 || (page.1 - target_height).abs() > 0.01 {
        rt.set_page_size(page, &metrics);
    }
    if st.shell.banner_open() {
        st.shell.banner_hover(pointer_over_outline(&rt, &metrics));
    }
    rt.is_expanded()
        || rt.is_skin_animating()
        || st.shell.wants_frames()
        || st.shell.greeting_busy(now)
        || st.shell.banner_animating(now)
        || st.shell.banner_open()
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn clock_tick(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    if st.shell.tick() {
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    }
    st.rt
        .borrow_mut()
        .set_reduce_motion(st.shell.reduce_motion());
    if st.shell.pet_gaze_stale(pointer_in_window(&st.rt.borrow())) {
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    }
    let now = st.rt.borrow().now_ms();
    if st.shell.volume_tick(now) {
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    }
    let resting = is_resting(&st.rt.borrow());
    st.shell.set_compact(resting);
    // SAFETY: forwarded caller contract.
    unsafe { apply_requests(hwnd, st) };
    if let Some(service) = updates::service() {
        service.pump();
    }
    status::poll_install();
    if banner_tick(st) {
        // SAFETY: forwarded caller contract.
        unsafe { request_frame(hwnd) };
    }
    let quiet = resting && !st.shell.banner_open();
    let rest = if !quiet {
        Rest::Active
    } else if st.shell.wants_frames() {
        Rest::Quiet
    } else {
        Rest::Idle
    };
    // SAFETY: forwarded caller contract.
    unsafe { pace_clock(hwnd, rest) };
}

/// How much the notch is doing: moving or showing something, resting but still animating the
/// visualizer, or fully idle.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg(windows)]
enum Rest {
    Active,
    Quiet,
    Idle,
}

/// Clock period while something is moving, and while the notch rests with nothing to show.
#[cfg(windows)]
const CLOCK_ACTIVE_MS: u32 = 33;
#[cfg(windows)]
const CLOCK_IDLE_MS: u32 = 100;
/// How long the notch must rest before its working set is trimmed.
#[cfg(windows)]
const TRIM_AFTER_MS: u64 = 15_000;

/// Slows the clock timer while idle and trims the working set once after the notch has rested
/// (collapsed, no banner) for a while, even when only the visualizer animates.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn pace_clock(hwnd: HWND, rest: Rest) {
    use std::sync::atomic::{AtomicU32, AtomicU64};
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    static PERIOD: AtomicU32 = AtomicU32::new(CLOCK_ACTIVE_MS);
    static IDLE_SINCE: AtomicU64 = AtomicU64::new(0);
    let period = if rest == Rest::Idle {
        CLOCK_IDLE_MS
    } else {
        CLOCK_ACTIVE_MS
    };
    if PERIOD.swap(period, Ordering::Relaxed) != period {
        // SAFETY: re-arming our own timer on a live window.
        unsafe { SetTimer(hwnd, TIMER_CLOCK, period, None) };
    }
    if rest == Rest::Active {
        IDLE_SINCE.store(0, Ordering::Relaxed);
        return;
    }
    // SAFETY: a plain monotonic clock read.
    let now = unsafe { GetTickCount64() };
    let since = IDLE_SINCE.load(Ordering::Relaxed);
    if since == 0 {
        IDLE_SINCE.store(now.max(1), Ordering::Relaxed);
    } else if since != u64::MAX && now.saturating_sub(since) >= TRIM_AFTER_MS {
        IDLE_SINCE.store(u64::MAX, Ordering::Relaxed);
        // SAFETY: (usize::MAX, usize::MAX) asks Windows to trim the current process's working set.
        unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
    }
}

/// The next frame is due while only the visualizer animates.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn frame_timer(hwnd: HWND) {
    // SAFETY: killing our own timer, then forwarded caller contract.
    unsafe {
        KillTimer(hwnd, TIMER_FRAME);
        request_frame(hwnd);
    }
}

/// Ticks the notch now, so a coding agent's status or request shows without waiting for the idle timer. Safe from any
/// thread: it only posts a timer message to the shell window.
#[cfg(windows)]
pub fn wake() {
    let hwnd = SHELL_WINDOW.load(Ordering::Acquire) as HWND;
    if hwnd.is_null() {
        return;
    }
    // SAFETY: posting to the shell window; a stale handle makes the post fail harmlessly.
    unsafe {
        PostMessageW(hwnd, WM_TIMER, TIMER_CLOCK, 0);
    }
}

/// Asks the shell to close, ending the message loop. Used once an accepted update's installer
/// has been started, so the installer can replace the running files.
#[cfg(windows)]
pub fn request_quit() {
    let hwnd = SHELL_WINDOW.load(Ordering::Acquire) as HWND;
    if hwnd.is_null() {
        crate::notch_ui::request_quit();
        return;
    }
    // SAFETY: posting to the shell window; a stale handle makes the post fail harmlessly.
    unsafe {
        PostMessageW(hwnd, WM_COMMAND, CMD_QUIT, 0);
    }
}

/// Starts an update check with the live prerelease preference.
#[cfg(windows)]
pub(crate) fn check_for_updates() {
    match updates::init() {
        Ok(service) => service.check(settings_ui::live::current().include_prerelease_updates),
        Err(e) => log::error("UPDATE", &e),
    }
}

/// The metrics after a settings change: the fresh values, except that an island change waits
/// for a restart, because it rebuilds the window's clip geometry.
#[cfg(windows)]
fn live_metrics(before: &Metrics, fresh: &Metrics) -> Metrics {
    if fresh.island == before.island {
        return *fresh;
    }
    log::info("NOTCH", "island mode changed; it applies after a restart");
    Metrics {
        hover_margin: fresh.hover_margin,
        speed: fresh.speed,
        glass: fresh.glass,
        ..*before
    }
}

/// Applies a glass change of the live settings: the skin crossfade (the look that is leaving keeps
/// drawing while it fades out), the capture exclusion and the backdrop poll period.
///
/// # Safety
/// `hwnd` must be a live window owned by this module on its UI thread.
#[cfg(windows)]
unsafe fn sync_glass_live(hwnd: HWND, st: &State, before: Option<GlassLook>) {
    let after = st.metrics.get().glass;
    if after.is_some() != before.is_some() {
        st.rt.borrow_mut().set_glass(after.is_some(), before);
        // SAFETY: live window owned by this module on its UI thread.
        unsafe { sync_capture(hwnd, st) };
    }
    // SAFETY: live window owned by this module on its UI thread.
    unsafe {
        match after {
            Some(look) if before.is_none_or(|b| b.poll_ms() != look.poll_ms()) => {
                SetTimer(hwnd, TIMER_GLASS, look.poll_ms(), None);
            }
            None => {
                let _ = KillTimer(hwnd, TIMER_GLASS);
            }
            Some(_) => {}
        }
    }
}

/// Re-reads the live settings the notch uses: geometry, animation speed, hover, tab bar and clock faces.
/// The window keeps its place and its feeds. Skin and island changes rebuild the window's composition,
/// so they apply after a restart; until then the running presentation is kept.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn apply_live(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return;
    };
    let cfg = settings_ui::live::current();
    let before = st.metrics.get();
    let scale = st.rt.borrow().scale;
    let fresh = crate::metrics_from(&cfg, scale);
    let next = live_metrics(&before, &fresh);
    st.metrics.set(next);
    st.shell
        .set_pill_shape(crate::widgets::timer_paint::PillShape {
            radius: next.radius as f32,
            island: next.island,
        });
    st.shell.apply_settings(&cfg);
    st.hud.set_enabled(cfg.enable_debug_mode);
    hub::apply_settings();
    st.rt
        .borrow_mut()
        .set_page_size(widgets::page_size(st.shell.view(), next.island), &next);
    st.rt.borrow_mut().hover.hover_zone_margin = next.hover_margin;
    // SAFETY: forwarded caller contract.
    unsafe { sync_glass_live(hwnd, st, before.glass) };
    // SAFETY: forwarded caller contract.
    unsafe { apply_behaviour(hwnd, st, &cfg) };
    log::info(
        "NOTCH",
        &format!(
            "live settings applied: width {} height {} radius {} speed {}",
            next.width, next.height, next.radius, next.speed
        ),
    );
    // SAFETY: forwarded caller contract.
    unsafe { request_frame(hwnd) };
}

/// Applies the behaviour settings that take effect live: Invisible mode, the Clipboard shortcut, hover timing
/// and the auto-hide timers.
///
/// # Safety
/// `hwnd` must be a live window owned by this module on its UI thread, and `st` its state.
#[cfg(windows)]
unsafe fn apply_behaviour(hwnd: HWND, st: &State, cfg: &NotchSettings) {
    // SAFETY: forwarded caller contract.
    unsafe {
        sync_invisible(hwnd, st, cfg.invisible_mode);
        if let Some(gfx) = st.rt.borrow().gfx.as_ref() {
            gfx.set_shadow(cfg.enable_shadow);
        }
        hotkey::apply_clipboard(hwnd, st, &cfg.clipboard_hotkey);
        hotkey::apply_capture(hwnd, st, cfg);
        hotkey::apply_plain_paste(hwnd, st, &cfg.clipboard_plain_paste_hotkey);
        hotkey::apply_recording(hwnd, st, &cfg.recording_hotkey);
        hotkey::apply_spotlight(hwnd, st, &crate::spotlight_ui::hotkey_gesture(cfg));
        hover::sync_timer(hwnd, st);
        autohide::sync(hwnd, st);
    }
}

/// Runs the tray menu command in `wp`.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_command(hwnd: HWND, wp: WPARAM) -> LRESULT {
    match wp & 0xffff {
        CMD_QUIT => {
            // SAFETY: destroying our own live window from its procedure is allowed.
            unsafe { DestroyWindow(hwnd) };
        }
        CMD_WHATS_NEW => {
            if let Err(e) = changelog_window::open() {
                log::error("TRAY", &e);
            }
        }
        CMD_CHECK_UPDATES => check_for_updates(),
        CMD_RESTART => settings_ui::restart_application(),
        id => {
            // SAFETY: forwarded caller contract.
            unsafe { commands::run(hwnd, id) };
        }
    }
    0
}

/// Runs the Win32 message loop until `WM_QUIT`.
#[cfg(windows)]
pub fn run_message_loop() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, PM_QS_INPUT, PM_REMOVE, PeekMessageW, TranslateMessage,
        WM_PAINT, WM_QUIT, WM_TIMER,
    };
    // SAFETY: MSG is plain data; the loop runs on the thread that owns the window.
    unsafe {
        let mut msg: MSG = zeroed();
        loop {
            // The frame loop re-posts WM_FRAME; posted messages outrank input, timers and paint in
            // the queue, so without this drain the pointer, hit-testing, the cursor and the hover
            // timer starve while it runs.
            let mut drained = true;
            while drained {
                drained = PeekMessageW(&raw mut msg, null_mut(), 0, 0, PM_REMOVE | PM_QS_INPUT)
                    != 0
                    || PeekMessageW(&raw mut msg, null_mut(), WM_TIMER, WM_TIMER, PM_REMOVE) != 0
                    || PeekMessageW(&raw mut msg, null_mut(), WM_PAINT, WM_PAINT, PM_REMOVE) != 0;
                if drained {
                    // PeekMessageW hands out WM_QUIT through any filter; GetMessageW below would then block forever.
                    if msg.message == WM_QUIT {
                        return;
                    }
                    TranslateMessage(&raw const msg);
                    DispatchMessageW(&raw const msg);
                }
            }
            if GetMessageW(&raw mut msg, null_mut(), 0, 0) <= 0 {
                break;
            }
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}

/// Attaches the per-window state pointer in `WM_NCCREATE`, then runs the default procedure.
///
/// # Safety
/// Called by Win32 on the window's UI thread with `lp` a valid `CREATESTRUCTW`.
#[cfg(windows)]
unsafe fn on_nc_create(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the pointer is released in WM_DESTROY.
    unsafe {
        let cs = lp as *const CREATESTRUCTW;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

/// Right button release on the notch: the gear, then the media menu, else the shell's menu.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_right_up(hwnd: HWND, lp: LPARAM) -> LRESULT {
    // SAFETY: forwarded caller contract.
    unsafe {
        if let Some(st) = state_ref(hwnd) {
            let (expanded, x, y) = dip_from_lparam(st, lp);
            if expanded && status::gear_press(st, x, y) {
                return 0;
            }
            if expanded && st.shell.right_click_media(x, y) {
                request_frame(hwnd);
                return 0;
            }
        }
        on_right_click(hwnd);
    }
    0
}

/// # Safety
/// Called by Win32 on the window's UI thread with a valid `hwnd`.
#[cfg(windows)]
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Win32 invokes this on the window's UI thread with a valid `hwnd`; the per-window
    // state pointer is attached in WM_NCCREATE and released in WM_DESTROY.
    unsafe {
        match msg {
            WM_NCCREATE => on_nc_create(hwnd, msg, wp, lp),
            WM_NCHITTEST => HTCLIENT as LRESULT,
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            WM_GETOBJECT => uia::on_get_object(hwnd, wp, lp),
            uia::WM_UIA_CALL => uia::serve(hwnd, wp),
            WM_RBUTTONUP => on_right_up(hwnd, lp),
            WM_MBUTTONDOWN => {
                on_middle_click(hwnd);
                0
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_MOUSEWHEEL | WM_KEYDOWN | WM_CHAR
            | WM_ACTIVATE | WM_CAPTURECHANGED | WM_MOUSELEAVE | WM_CLIPBOARDUPDATE => {
                on_input(hwnd, Msg { id: msg, wp, lp });
                0
            }
            WM_FRAME => {
                render_frame(hwnd);
                0
            }
            WM_DESTROY => {
                on_destroy(hwnd);
                0
            }
            _ => on_non_hot_message(hwnd, msg, wp, lp),
        }
    }
}

/// Runs a launch another process forwarded to this shell; answers TRUE once its action has run.
///
/// # Safety
/// `lp` must be the `COPYDATASTRUCT` pointer Win32 passed with `WM_COPYDATA` on this thread.
#[cfg(windows)]
unsafe fn on_forwarded(lp: LPARAM) -> LRESULT {
    // SAFETY: forwarded caller contract.
    unsafe { cli::handle_forwarded(lp) };
    1
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_non_hot_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: forwarded caller contract.
    unsafe {
        match msg {
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                if let Err(e) = place(hwnd) {
                    log::error("NOTCH", &e);
                }
                request_frame(hwnd);
                0
            }
            WM_TIMER => {
                on_timer(hwnd, wp);
                0
            }
            WM_HOTKEY => {
                hotkey::on_hotkey(hwnd, wp);
                0
            }
            TRAY_MSG => {
                let event = (lp as u32) & 0xffff;
                if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                    commands::show_tray_menu(hwnd);
                }
                0
            }
            WM_COMMAND => on_command(hwnd, wp),
            settings_ui::live::SETTINGS_CHANGED => {
                apply_live(hwnd);
                0
            }
            WM_COPYDATA => on_forwarded(lp),
            _ => on_hub_message(hwnd, msg, wp, lp),
        }
    }
}

/// Runs the timer `wp` that fired (`WM_TIMER`).
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_timer(hwnd: HWND, wp: WPARAM) {
    // SAFETY: forwarded caller contract.
    unsafe {
        match wp {
            TIMER_HOVER => hover::tick(hwnd),
            TIMER_FRAME => frame_timer(hwnd),
            TIMER_CLOCK => clock_tick(hwnd),
            TIMER_GLASS => glass_tick(hwnd),
            TIMER_FULLSCREEN => autohide::on_fullscreen_timer(hwnd),
            TIMER_IDLE => autohide::on_idle_timer(hwnd),
            _ => {}
        }
    }
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_shell_restart(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: forwarded caller contract.
    unsafe {
        if let Some(st) = state_ref(hwnd)
            && st.taskbar_created != 0
            && msg == st.taskbar_created
        {
            if !st.invisible.get() {
                st.tray.add(hwnd);
            }
            return 0;
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_destroy(hwnd: HWND) {
    // SAFETY: forwarded caller contract; the pointer is the Box leaked in `create_window`,
    // reclaimed once.
    unsafe {
        crate::clipboard_drop::revoke(hwnd.cast());
        KillTimer(hwnd, TIMER_HOVER);
        KillTimer(hwnd, TIMER_FRAME);
        KillTimer(hwnd, TIMER_CLOCK);
        KillTimer(hwnd, TIMER_GLASS);
        KillTimer(hwnd, TIMER_FULLSCREEN);
        KillTimer(hwnd, TIMER_IDLE);
        hotkey::release(hwnd);
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
        if !ptr.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let st = Box::from_raw(ptr);
            st.tray.remove(hwnd);
        }
        PostQuitMessage(0);
    }
}

/// Messages of the secondary windows: hub requests. Everything else goes to the shell.
///
/// # Safety
/// `hwnd` must be a live window owned by this module, called on its UI thread.
#[cfg(windows)]
unsafe fn on_hub_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HUB_REQUEST => hub::drain(),
        // SAFETY: forwarded caller contract.
        _ => return unsafe { on_shell_restart(hwnd, msg, wp, lp) },
    }
    0
}

#[cfg(not(windows))]
type HWND = *mut core::ffi::c_void;

/// Monitor rectangle of the Win32 placement; only the fields the placement reads.
#[cfg(not(windows))]
#[derive(Clone, Copy, Debug, Default)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Screen point in pixels, the Linux stand-in for the `windows_sys` `POINT`.
#[cfg(not(windows))]
#[derive(Clone, Copy, Debug, Default)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

/// The notch window is Win32-only; without it there is no shell window to create.
#[cfg(not(windows))]
pub fn create(_metrics: &Metrics, _exe_dir: &Path) -> Result<HWND, String> {
    Err("unsupported on this platform".to_string())
}

/// The notch is not drawn on this platform, so the scale is 100%.
#[cfg(not(windows))]
pub fn primary_scale() -> f64 {
    1.0
}

/// No notch monitor exists on this platform: a zero rectangle at the default 96 DPI.
#[cfg(not(windows))]
pub(crate) fn primary_monitor() -> (RECT, u32) {
    (RECT::default(), 96)
}

/// Wakes the notch window; there is none on this platform.
#[cfg(not(windows))]
pub fn wake() {}

/// Asks the notch to quit; there is no notch window on this platform.
#[cfg(not(windows))]
pub fn request_quit() {}

/// Update checks are started from the Windows tray menu only.
#[cfg(not(windows))]
pub(crate) fn check_for_updates() {}

/// There is no Win32 message loop on this platform.
#[cfg(not(windows))]
pub fn run_message_loop() {}
