//! The settings window: a captioned window painted through `Gfx`, and a hidden message window that
//! lets any thread ask the UI thread to show it.
//!
//! Opening starts the edit session ([`live::begin_session`]); closing reverts what was not saved
//! (the close button and Escape) or keeps it (Save), then ends the session.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicUsize, Ordering};

use vnotch_core::settings::model::NotchSettings;
use windows_sys::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, ValidateRect,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{HCURSOR, LoadIconW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
    GetWindowLongPtrW, HWND_MESSAGE, IDC_ARROW, KillTimer, LoadCursorW, PostMessageW,
    RegisterClassExW, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_APP, WM_CHAR, WM_CLOSE, WM_DESTROY,
    WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_SIZE, WM_SYSKEYDOWN,
    WM_TIMER, WNDCLASSEXW, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_NOREDIRECTIONBITMAP, WS_MINIMIZEBOX,
    WS_OVERLAPPED, WS_SYSMENU,
};

use super::hotkey::Mods;
use super::keys::Key;
use super::paint::{self, WINDOW_SIZE};
use super::ui::{Focus, Reaction, Ui};
use super::{devices, live, pages};
use crate::gfx::Gfx;
use crate::log;
use crate::wide::wide;

const HOST_CLASS: &str = "VNotchSettingsHost";
const WINDOW_CLASS: &str = "VNotchSettingsWindow";
const WM_OPEN: u32 = WM_APP + 4;
/// Posted when the pointer leaves the client area after a `TrackMouseEvent(TME_LEAVE)` request.
const WM_MOUSELEAVE: u32 = 0x02A3;
const WHEEL_DELTA: f32 = 120.0;
/// Timer that drops button feedback once it has been shown long enough.
const NOTICE_TIMER: usize = 1;
const NOTICE_TICK_MS: u32 = 250;
/// Repaints that follow one input when the first paint scrolled a focused control into view.
const MAX_PASSES: usize = 2;
const WINDOW_STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
const WINDOW_EX_STYLE: u32 = WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW;

/// The performance preset this PC's hardware fits (`-1` until detected).
static RECOMMENDED_TIER: AtomicI32 = AtomicI32::new(-1);
/// Hardware detection starts once per process.
static TIER_STARTED: AtomicBool = AtomicBool::new(false);

static HOST: AtomicIsize = AtomicIsize::new(0);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// The page the next window show selects, set by [`open_page`] before it posts [`open`].
static PENDING_PAGE: AtomicUsize = AtomicUsize::new(NO_PAGE);
/// Marks [`PENDING_PAGE`] as holding no page.
const NO_PAGE: usize = usize::MAX;

/// Posted by worker threads when data a page shows changed (devices, downloads, checks).
pub const WM_REPAINT: u32 = WM_APP + 5;

/// Asks the settings window, when open, to repaint. Safe to call from any thread.
pub fn request_repaint() {
    let hwnd = WINDOW.load(Ordering::Acquire);
    if hwnd != 0 {
        // SAFETY: a stale handle makes PostMessageW fail harmlessly; it is never dereferenced.
        unsafe { PostMessageW(hwnd as HWND, WM_REPAINT, 0, 0) };
    }
}

/// Per-window state, owned by the window through `GWLP_USERDATA`.
struct Window {
    ui: RefCell<Ui>,
    gfx: RefCell<Option<Gfx>>,
    tracking: Cell<bool>,
    /// Set when the window closes through Save: the edits stay.
    saved: Cell<bool>,
    /// High half of a surrogate pair delivered by `WM_CHAR`, until its low half arrives.
    high_surrogate: Cell<u16>,
}

/// Shows the settings window, creating it if needed. Safe to call from any thread.
///
/// Returns `false` when the message window is not registered (startup has not reached it yet).
pub fn open() -> bool {
    let host = HOST.load(Ordering::Acquire);
    if host == 0 {
        log::error(
            "SETTINGS",
            "open requested before the settings host window exists",
        );
        return false;
    }
    // SAFETY: posting to the message window; the handle is live until process exit.
    unsafe { PostMessageW(host as HWND, WM_OPEN, 0, 0) != 0 }
}

/// Shows the settings window on the page with `id` (a `PAGES` id such as `aiusage`); an empty `id` shows
/// it as [`open`] does. Safe to call from any thread.
///
/// Returns `false` when `id` names no page, or when the window is not ready.
#[must_use]
pub fn open_page(id: &str) -> bool {
    if id.is_empty() {
        return open();
    }
    let Some(index) = pages::index_of(id) else {
        log::error("SETTINGS", &format!("unknown settings page {id}"));
        return false;
    };
    PENDING_PAGE.store(index, Ordering::Release);
    let posted = open();
    if !posted {
        PENDING_PAGE.store(NO_PAGE, Ordering::Release);
    }
    posted
}

/// Takes the page the last [`open_page`] asked for, if any.
fn take_pending_page() -> Option<usize> {
    let index = PENDING_PAGE.swap(NO_PAGE, Ordering::AcqRel);
    (index != NO_PAGE).then_some(index)
}

/// Creates the hidden message window that receives [`open`] requests and the live-settings change
/// notifications. Call on the UI thread.
///
/// # Errors
/// Returns a message when the window class or the window cannot be created.
pub fn register_host() -> Result<(), String> {
    let class = wide(HOST_CLASS);
    // SAFETY: `GetModuleHandleW(null)` returns this executable's module handle.
    let hinst = unsafe { GetModuleHandleW(null()) };
    register_class(&class, hinst, host_proc, null_mut())?;
    // SAFETY: a message-only window has no parent or menu; all pointers are null or NUL-terminated.
    let host = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            hinst,
            null(),
        )
    };
    if host.is_null() {
        return Err("CreateWindowExW failed for the settings host".to_owned());
    }
    HOST.store(host as isize, Ordering::Release);
    live::subscribe(host);
    Ok(())
}

/// Registers a window class whose procedure is `proc`. Registering an existing class is not an error,
/// because the settings window is created again each time it is reopened.
fn register_class(
    name: &[u16],
    hinst: HINSTANCE,
    proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    cursor: HCURSOR,
) -> Result<(), String> {
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: app_icon(hinst),
        hCursor: cursor,
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: name.as_ptr(),
        hIconSm: app_icon(hinst),
    };
    // SAFETY: `wc` and the class name it points to are valid for the call.
    let registered = unsafe { RegisterClassExW(&raw const wc) } != 0;
    // SAFETY: reads the calling thread's last error immediately after the failed call.
    if !registered && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS {
        return Err("RegisterClassExW failed for the settings windows".to_owned());
    }
    Ok(())
}

/// # Safety
/// Called by Win32 on the host window's UI thread.
unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_OPEN => {
            show_or_create(take_pending_page());
            return 0;
        }
        live::SETTINGS_CHANGED => {
            on_settings_changed();
            return 0;
        }
        _ => {}
    }
    // SAFETY: forwarded from the window procedure contract.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// The open settings window, if any.
fn open_window() -> Option<HWND> {
    let hwnd = WINDOW.load(Ordering::Acquire);
    (hwnd != 0).then_some(hwnd as HWND)
}

fn on_settings_changed() {
    let Some(hwnd) = open_window() else {
        return;
    };
    if with_ui(hwnd, |ui, _| ui.settings_changed()).is_some() {
        render(hwnd);
    }
}

fn show_or_create(page: Option<usize>) {
    if let Some(hwnd) = open_window() {
        if let Some(index) = page {
            with_ui(hwnd, |ui, _| ui.show_page(index));
            render(hwnd);
        }
        // SAFETY: the window is live while its handle is stored in WINDOW.
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
        return;
    }
    if let Err(e) = create(page.unwrap_or(0)) {
        live::end_session();
        log::error("SETTINGS", &e);
    }
}

fn create(page: usize) -> Result<(), String> {
    let class = wide(WINDOW_CLASS);
    // SAFETY: `GetModuleHandleW(null)` returns this executable's module handle.
    let hinst = unsafe { GetModuleHandleW(null()) };
    // SAFETY: IDC_ARROW is a predefined cursor; a null instance selects the system cursor.
    let cursor = unsafe { LoadCursorW(null_mut(), IDC_ARROW) };
    register_class(&class, hinst, window_proc, cursor)?;
    let dpi = primary_dpi();
    let (w, h) = frame_size(dpi);
    let (x, y) = centered_on_primary(w, h);
    let draft = live::begin_session();
    let hwnd = spawn_window(&class, hinst, (x, y, w, h), (page, draft))?;
    WINDOW.store(hwnd as isize, Ordering::Release);
    with_ui(hwnd, |ui, _| ui.hwnd = hwnd);
    // SAFETY: `hwnd` is the live window created above; the timer is killed in WM_DESTROY.
    unsafe {
        SetTimer(hwnd, NOTICE_TIMER, NOTICE_TICK_MS, None);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
    devices::refresh();
    detect_recommended_tier();
    log::info("SETTINGS", &format!("window opened (dpi {dpi})"));
    Ok(())
}

/// Probes RAM, cores, GPU memory and battery on a worker (C# `DetectRecommendedPerformancePresetAsync`)
/// and repaints with the performance preset it recommends.
fn detect_recommended_tier() {
    if TIER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        let tier = vnotch_rust::sys::m03::perf::recommend_hardware_tier();
        log::info(
            "SETTINGS",
            &format!("recommended performance preset {tier}"),
        );
        RECOMMENDED_TIER.store(tier, Ordering::Release);
        request_repaint();
    });
}

/// Creates the settings window at `rect` (x, y, w, h), on page `page`, editing `draft`, and attaches its
/// state to it.
fn spawn_window(
    class: &[u16],
    hinst: HINSTANCE,
    rect: (i32, i32, i32, i32),
    (page, draft): (usize, NotchSettings),
) -> Result<HWND, String> {
    let title = wide(&format!("{} Settings", vnotch_core::branding::DISPLAY_NAME));
    let state = Box::new(Window {
        ui: RefCell::new(Ui::new(page, draft, null_mut())),
        gfx: RefCell::new(None),
        tracking: Cell::new(false),
        saved: Cell::new(false),
        high_surrogate: Cell::new(0),
    });
    // SAFETY: every pointer outlives the call; ownership of `state` moves to the window and is
    // reclaimed in WM_NCDESTROY.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE,
            class.as_ptr(),
            title.as_ptr(),
            WINDOW_STYLE,
            rect.0,
            rect.1,
            rect.2,
            rect.3,
            null_mut(),
            null_mut(),
            hinst,
            Box::into_raw(state).cast::<c_void>(),
        )
    };
    if hwnd.is_null() {
        return Err("CreateWindowExW failed for the settings window".to_owned());
    }
    apply_dark_caption(hwnd);
    crate::app_window::track(hwnd);
    Ok(hwnd)
}

/// The application icon embedded by build.rs (resource id 1); null when the exe has none.
fn app_icon(hinst: HINSTANCE) -> *mut c_void {
    // SAFETY: integer resource id passed as MAKEINTRESOURCE, as LoadIconW expects.
    unsafe { LoadIconW(hinst, 1usize as *const u16) }
}

/// Paints the title bar black with white text to match the content. Dark mode works on Windows
/// 10 20H1+, the caption colors on Windows 11 only; unsupported calls are ignored.
fn apply_dark_caption(hwnd: HWND) {
    let dark: u32 = 1;
    let caption: u32 = 0x000A_0A0A;
    let text: u32 = 0x00F2_F2F2;
    for (attr, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, dark),
        (DWMWA_CAPTION_COLOR, caption),
        (DWMWA_TEXT_COLOR, text),
    ] {
        // SAFETY: `value` is a live u32 of the size passed.
        unsafe {
            DwmSetWindowAttribute(hwnd, attr as u32, (&raw const value).cast(), 4);
        }
    }
}

/// Outer size of the settings window for `dpi`, so that its client area is [`WINDOW_SIZE`] DIPs.
fn frame_size(dpi: u32) -> (i32, i32) {
    let scale = dpi as f32 / 96.0;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: (WINDOW_SIZE.0 * scale).round() as i32,
        bottom: (WINDOW_SIZE.1 * scale).round() as i32,
    };
    // SAFETY: `rect` is a valid in/out rectangle for the call.
    unsafe { AdjustWindowRectExForDpi(&raw mut rect, WINDOW_STYLE, 0, WINDOW_EX_STYLE, dpi) };
    (rect.right - rect.left, rect.bottom - rect.top)
}

fn primary_dpi() -> u32 {
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    // SAFETY: monitor queries with valid out-pointers.
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let (mut dx, mut dy) = (96u32, 96u32);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &raw mut dx, &raw mut dy);
        dx.max(96)
    }
}

/// Top-left corner that centres a `w` by `h` window on the primary monitor's work area.
fn centered_on_primary(w: i32, h: i32) -> (i32, i32) {
    // SAFETY: MONITORINFO is plain data and is fully initialized by the call.
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &raw mut info);
        let work = info.rcWork;
        (
            work.left + (work.right - work.left - w) / 2,
            work.top + (work.bottom - work.top - h) / 2,
        )
    }
}

/// # Safety
/// Called by Win32 on the window's UI thread with a valid `hwnd`.
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if handle_input(hwnd, msg, wp, lp) {
        return 0;
    }
    // SAFETY: Win32 invokes this on the window's UI thread; the state pointer is attached in
    // WM_NCCREATE and released in WM_NCDESTROY.
    unsafe {
        match msg {
            WM_NCCREATE => attach_state(hwnd, lp),
            WM_NCDESTROY => {
                detach_state(hwnd);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                render(hwnd);
                ValidateRect(hwnd, null());
                0
            }
            WM_SIZE | WM_REPAINT => {
                render(hwnd);
                0
            }
            WM_TIMER if wp == NOTICE_TIMER => {
                on_tick(hwnd);
                0
            }
            WM_DPICHANGED => {
                on_dpi_changed(hwnd, lp);
                0
            }
            WM_DESTROY => {
                on_destroy(hwnd);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Routes pointer, keyboard and focus messages to the UI state. Returns whether `msg` was one of them.
fn handle_input(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    match msg {
        WM_LBUTTONDOWN => on_press(hwnd, lp),
        WM_LBUTTONUP => on_release(hwnd, lp),
        WM_MOUSEMOVE => on_move(hwnd, lp),
        WM_MOUSELEAVE => on_leave(hwnd),
        WM_MOUSEWHEEL => on_wheel(hwnd, wp),
        WM_KEYDOWN => on_key(hwnd, wp),
        WM_SYSKEYDOWN if typing(hwnd) => on_key(hwnd, wp),
        WM_CHAR => on_char(hwnd, wp),
        WM_KILLFOCUS => on_blur(hwnd),
        WM_CLOSE => on_close(hwnd),
        _ => return false,
    }
    true
}

/// # Safety
/// `lp` must be the `CREATESTRUCTW` of the window being created.
unsafe fn attach_state(hwnd: HWND, lp: LPARAM) -> LRESULT {
    let cs = lp as *const CREATESTRUCTW;
    // SAFETY: Win32 passes the creation structure in `lp` during WM_NCCREATE.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
        DefWindowProcW(hwnd, WM_NCCREATE, 0, lp)
    }
}

/// # Safety
/// `hwnd` must be the window whose state was attached in `WM_NCCREATE`.
unsafe fn detach_state(hwnd: HWND) {
    // SAFETY: the pointer is the Box leaked in `create`; it is reclaimed exactly once here.
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Window;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if !ptr.is_null() {
            drop(Box::from_raw(ptr));
        }
    }
}

/// Moves the window to the rectangle Windows suggests after a DPI change.
///
/// # Safety
/// `lp` must point to the suggested `RECT` supplied with `WM_DPICHANGED`.
unsafe fn on_dpi_changed(hwnd: HWND, lp: LPARAM) {
    // SAFETY: Win32 guarantees `lp` points to a valid RECT for WM_DPICHANGED.
    if let Some(r) = unsafe { (lp as *const RECT).as_ref() } {
        // SAFETY: a live window handle.
        unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

/// Reverts the edits that were not saved, ends the edit session and forgets the window.
fn on_destroy(hwnd: HWND) {
    // SAFETY: the timer belongs to this window; killing a missing timer is harmless.
    unsafe { KillTimer(hwnd, NOTICE_TIMER) };
    // SAFETY: called on the UI thread for the window being destroyed.
    let saved = unsafe { state(hwnd) }.is_some_and(|win| win.saved.get());
    if !saved {
        live::revert();
    }
    live::end_session();
    WINDOW.store(0, Ordering::Release);
    log::info("SETTINGS", &format!("window closed (saved: {saved})"));
}

/// # Safety
/// `hwnd` must be the live settings window, on its UI thread.
unsafe fn state<'a>(hwnd: HWND) -> Option<&'a Window> {
    // SAFETY: the pointer is the Box leaked in `create`, freed only in WM_NCDESTROY.
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Window).as_ref() }
}

/// Runs `f` on the UI state. `None` when the window has no state, or the state is in use: a modal
/// dialog opened by a button pumps messages while the click that opened it is still being handled.
fn with_ui<R>(hwnd: HWND, f: impl FnOnce(&mut Ui, &Window) -> R) -> Option<R> {
    // SAFETY: called on the UI thread for a live window.
    let win = unsafe { state(hwnd) }?;
    let mut ui = win.ui.try_borrow_mut().ok()?;
    Some(f(&mut ui, win))
}

fn dpi_scale(hwnd: HWND) -> f32 {
    // SAFETY: a live window handle.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    dpi.max(96) as f32 / 96.0
}

fn client_px(hwnd: HWND) -> (u32, u32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `rc` is a valid out-rectangle for the call.
    unsafe { GetClientRect(hwnd, &raw mut rc) };
    (
        (rc.right - rc.left).max(0) as u32,
        (rc.bottom - rc.top).max(0) as u32,
    )
}

fn render(hwnd: HWND) {
    let (w, h) = client_px(hwnd);
    if w == 0 || h == 0 {
        return;
    }
    let scale = dpi_scale(hwnd);
    for _ in 0..MAX_PASSES {
        let again = with_ui(hwnd, |ui, win| {
            ensure_gfx(hwnd, win, (w, h));
            ui.recommended = RECOMMENDED_TIER.load(Ordering::Acquire);
            draw(win, ui, scale)
        });
        if again != Some(true) {
            break;
        }
    }
}

/// Paints `ui` once; returns whether the paint scrolled the view, so it must be painted again.
fn draw(win: &Window, ui: &mut Ui, scale: f32) -> bool {
    let gfx = win.gfx.borrow();
    let Some(gfx) = gfx.as_ref() else {
        return false;
    };
    if let Err(e) = gfx.present(|painter| paint::paint(painter, ui, scale)) {
        log::error("SETTINGS", &format!("render failed: {e}"));
        return false;
    }
    std::mem::take(&mut ui.repaint)
}

/// Creates or resizes the swap chain of `win` to `size` pixels.
fn ensure_gfx(hwnd: HWND, win: &Window, size: (u32, u32)) {
    let mut gfx = win.gfx.borrow_mut();
    if gfx.as_ref().map(Gfx::size) == Some(size) {
        return;
    }
    match Gfx::new(hwnd, size.0, size.1) {
        Ok(g) => *gfx = Some(g),
        Err(e) => log::error("SETTINGS", &format!("GPU init failed: {e}")),
    }
}

fn point(lp: LPARAM, scale: f32) -> (f32, f32) {
    let x = f32::from((lp & 0xffff) as u16 as i16);
    let y = f32::from(((lp >> 16) & 0xffff) as u16 as i16);
    (x / scale, y / scale)
}

fn on_press(hwnd: HWND, lp: LPARAM) {
    let (x, y) = point(lp, dpi_scale(hwnd));
    // SAFETY: capture keeps the drag going outside the client area; released on button up.
    unsafe { SetCapture(hwnd) };
    if let Some(reaction) = with_ui(hwnd, |ui, _| ui.press(x, y)) {
        apply(hwnd, reaction);
    }
}

fn on_release(hwnd: HWND, lp: LPARAM) {
    let (x, y) = point(lp, dpi_scale(hwnd));
    // SAFETY: releases the capture taken in `on_press`.
    unsafe { ReleaseCapture() };
    if let Some(reaction) = with_ui(hwnd, |ui, _| ui.release(x, y)) {
        apply(hwnd, reaction);
    }
}

fn on_move(hwnd: HWND, lp: LPARAM) {
    let (x, y) = point(lp, dpi_scale(hwnd));
    let redraw = with_ui(hwnd, |ui, win| {
        track_leave(hwnd, win);
        let hover = ui.hover_at(x, y);
        let drag = ui.drag_to(x, y) != Reaction::None;
        hover || drag
    });
    if redraw == Some(true) {
        render(hwnd);
    }
}

/// Asks for a `WM_MOUSELEAVE` once per pointer visit.
fn track_leave(hwnd: HWND, win: &Window) {
    if win.tracking.get() {
        return;
    }
    let mut tme = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: `tme` is fully initialized and lives for the call.
    unsafe { TrackMouseEvent(&raw mut tme) };
    win.tracking.set(true);
}

fn on_leave(hwnd: HWND) {
    let changed = with_ui(hwnd, |ui, win| {
        win.tracking.set(false);
        ui.pointer_left()
    });
    if changed == Some(true) {
        render(hwnd);
    }
}

fn on_wheel(hwnd: HWND, wp: WPARAM) {
    let delta = f32::from(((wp >> 16) & 0xffff) as u16 as i16);
    if let Some(reaction) = with_ui(hwnd, |ui, _| ui.wheel(delta / WHEEL_DELTA)) {
        apply(hwnd, reaction);
    }
}

/// Whether a text box has the keyboard, so Alt combinations belong to it (shortcut capture).
fn typing(hwnd: HWND) -> bool {
    with_ui(hwnd, |ui, _| ui.focus != Focus::None) == Some(true)
}

fn key_down(vk: u16) -> bool {
    // SAFETY: reads the calling thread's keyboard state.
    unsafe { GetKeyState(i32::from(vk)) < 0 }
}

fn modifiers() -> Mods {
    Mods {
        ctrl: key_down(VK_CONTROL),
        alt: key_down(VK_MENU),
        shift: key_down(VK_SHIFT),
        win: key_down(VK_LWIN) || key_down(VK_RWIN),
    }
}

fn on_key(hwnd: HWND, wp: WPARAM) {
    let key = Key {
        vk: wp as u32,
        mods: modifiers(),
    };
    if let Some(reaction) = with_ui(hwnd, |ui, _| ui.key(key)) {
        apply(hwnd, reaction);
    }
}

fn on_char(hwnd: HWND, wp: WPARAM) {
    // SAFETY: called on the UI thread for a live window.
    let Some(win) = (unsafe { state(hwnd) }) else {
        return;
    };
    let Some(c) = decode_char(win, wp as u16) else {
        return;
    };
    if let Some(reaction) = with_ui(hwnd, |ui, _| ui.text(c)) {
        apply(hwnd, reaction);
    }
}

/// The character `unit` completes, pairing surrogate halves across messages.
fn decode_char(win: &Window, unit: u16) -> Option<char> {
    let high = win.high_surrogate.replace(0);
    if (0xD800..0xDC00).contains(&unit) {
        win.high_surrogate.set(unit);
        return None;
    }
    if high != 0 {
        return char::decode_utf16([high, unit]).next()?.ok();
    }
    char::from_u32(u32::from(unit))
}

fn on_blur(hwnd: HWND) {
    if with_ui(hwnd, |ui, _| ui.blur_field()).is_some() {
        render(hwnd);
    }
}

fn on_tick(hwnd: HWND) {
    let changed = with_ui(hwnd, |ui, _| ui.expire_notices() | ui.tooltip_due());
    if changed == Some(true) {
        render(hwnd);
    }
}

/// Destroys the window; `saved` keeps the edits, otherwise they are reverted in `on_destroy`.
fn close(hwnd: HWND, saved: bool) {
    if saved {
        with_ui(hwnd, |_, win| win.saved.set(true));
    }
    // SAFETY: destroying our own live window from its procedure is allowed.
    unsafe { DestroyWindow(hwnd) };
}

/// The close button: asks before discarding unsaved edits (see [`Ui::request_close`]).
fn on_close(hwnd: HWND) {
    match with_ui(hwnd, |ui, _| ui.request_close()) {
        Some(reaction) => apply(hwnd, reaction),
        None => close(hwnd, false),
    }
}

fn apply(hwnd: HWND, reaction: Reaction) {
    match reaction {
        Reaction::None => {}
        Reaction::Redraw => render(hwnd),
        Reaction::Close => close(hwnd, false),
        Reaction::CloseSaved => close(hwnd, true),
    }
}
