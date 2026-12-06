//! Borderless top-level windows (setup wizard, What's new): a custom title bar framing a [`Page`],
//! presented through the same DirectComposition/Direct2D path as the notch.

use std::mem::size_of;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::core::Result as WinResult;
use windows_sys::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetSystemMetrics,
    GetWindowLongPtrW, HTCAPTION, HTCLIENT, IDC_ARROW, KillTimer, LoadCursorW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, ShowWindow, WM_APP, WM_CLOSE, WM_DESTROY, WM_KEYDOWN,
    WM_LBUTTONUP, WM_NCCREATE, WM_NCHITTEST, WM_TIMER, WNDCLASSEXW, WS_EX_APPWINDOW,
    WS_EX_NOREDIRECTIONBITMAP, WS_POPUP,
};

use crate::draw::{Anchor, Color, DrawCx, FitText, LocalTime, TextStyle, Weight, Widget};
use crate::gfx::Gfx;
use crate::log;
use crate::snapshot;
use crate::theme;
use crate::wide::wide;

/// Height of the custom title bar, in DIPs. The page's area starts below it.
pub const TITLE_BAR_DIP: f32 = 40.0;
/// Corner radius of the window, in DIPs.
const CORNER_DIP: f32 = 14.0;
/// Width of the close button hit box, in DIPs (the box spans the title bar height).
const CLOSE_BOX_DIP: f32 = 40.0;
const CLOSE_GLYPH: char = '\u{E8BB}';
const PANEL: Color = Color(16, 16, 18, 0xFF);
const TITLE_INK: Color = theme::INK;
const CLOSE_INK: Color = theme::INK_DIM;
const TIMER_TICK: usize = 1;
const TICK_MS: u32 = 100;
const WM_RENDER: u32 = WM_APP + 10;
const VK_ESCAPE: WPARAM = 0x1B;

/// Handle a [`Page`] uses to act on its own window. Copyable; every call is posted, so it is safe
/// to make from inside an input handler.
#[derive(Clone, Copy)]
pub struct Ctl {
    hwnd: HWND,
}

impl Ctl {
    /// Closes the window on the next message-loop turn.
    pub fn close(self) {
        // SAFETY: posting to a window handle; a stale handle makes the post fail harmlessly.
        unsafe {
            PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
        }
    }

    /// Repaints the window on the next message-loop turn.
    pub fn redraw(self) {
        // SAFETY: posting to a window handle; a stale handle makes the post fail harmlessly.
        unsafe {
            PostMessageW(self.hwnd, WM_RENDER, 0, 0);
        }
    }
}

/// Content of a top-level window. Pages draw their area (below the title bar) and react to
/// input; all methods take `&self`, so pages keep their state in `Cell`/`RefCell`.
pub trait Page: Widget {
    /// Handles a left click at `(x, y)` DIPs, relative to the top-left of the content area.
    fn click(&self, _ctl: Ctl, _x: f32, _y: f32) {}

    /// Handles a key press with its `VK_*` code.
    fn key(&self, _ctl: Ctl, _vk: u32) {}

    /// Runs every 100 ms while the window is open; use it to poll background work.
    fn tick(&self, _ctl: Ctl) {}

    /// Loads any data the offscreen snapshot needs before its single frame.
    fn prepare_snapshot(&self) {}
}

/// Window chrome plus the page: the widget that is actually drawn.
struct Frame<'a> {
    title: &'a str,
    page: &'a dyn Page,
}

impl Widget for Frame<'_> {
    fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> WinResult<()> {
        let s = cx.scale;
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        cx.rounded_rect((0.0, 0.0, width, height), CORNER_DIP * s, PANEL)?;
        let title = FitText {
            text: self.title,
            size: 13.0 * s,
            line_height: 16.0 * s,
            weight: Weight::Bold,
            color: TITLE_INK,
            centered: false,
        };
        cx.text_anchored(&title, (18.0 * s, TITLE_BAR_DIP * s / 2.0), Anchor::Left)?;
        let close_center = (width - CLOSE_BOX_DIP * s / 2.0, TITLE_BAR_DIP * s / 2.0);
        cx.glyph(
            CLOSE_GLYPH,
            close_center,
            TextStyle {
                size: 10.0 * s,
                color: CLOSE_INK,
            },
        )?;
        let content = D2D_RECT_F {
            left: 0.0,
            top: TITLE_BAR_DIP * s,
            right: width,
            bottom: height,
        };
        self.page.draw(cx, content, time)
    }
}

/// Everything needed to open one window.
pub struct WindowSpec {
    /// Win32 window class name; one class per window kind.
    pub class: &'static str,
    /// Title shown in the title bar.
    pub title: String,
    /// Window size in DIPs, title bar included.
    pub size_dip: (f64, f64),
    /// Whether closing this window ends the message loop (standalone process modes).
    pub quit_on_close: bool,
}

struct WinState {
    title: String,
    page: Box<dyn Page>,
    gfx: Option<Gfx>,
    scale: f32,
    width_px: i32,
    quit_on_close: bool,
}

fn dip_to_px(dip: f64, scale: f32) -> i32 {
    (dip * f64::from(scale)).round() as i32
}

/// Creates, centers and shows a window that hosts `page`.
///
/// # Errors
/// Returns a message when the window class, the window or the GPU chain cannot be created.
pub fn open(spec: &WindowSpec, page: Box<dyn Page>) -> Result<HWND, String> {
    let class = wide(spec.class);
    register_class(&class)?;
    let scale = system_scale();
    let size = (
        dip_to_px(spec.size_dip.0, scale),
        dip_to_px(spec.size_dip.1, scale),
    );
    let state = Box::new(WinState {
        title: spec.title.clone(),
        page,
        gfx: None,
        scale,
        width_px: size.0,
        quit_on_close: spec.quit_on_close,
    });
    let hwnd = create_window(&class, &spec.title, size, state)?;
    attach_and_show(hwnd, size)?;
    log::info(
        "WINDOW",
        &format!("opened {} ({}x{} px)", spec.class, size.0, size.1),
    );
    Ok(hwnd)
}

/// Renders `page` in a window frame described by `spec` at `scale` to a PNG, for
/// `--snapshot-window`.
///
/// # Errors
/// Returns a message for GPU failures or when the file cannot be written.
pub fn write_snapshot(
    spec: &WindowSpec,
    page: &dyn Page,
    scale: f32,
    path: &Path,
) -> Result<(), String> {
    page.prepare_snapshot();
    let size = (
        dip_to_px(spec.size_dip.0, scale) as u32,
        dip_to_px(spec.size_dip.1, scale) as u32,
    );
    snapshot::write_surface_png(
        &Frame {
            title: &spec.title,
            page,
        },
        size,
        scale,
        path,
    )
}

/// DIP-to-pixel scale of the system DPI; the process is per-monitor aware, so new windows follow it.
#[must_use]
pub fn system_scale() -> f32 {
    // SAFETY: `GetDpiForSystem` has no preconditions.
    let dpi = unsafe { GetDpiForSystem() };
    (dpi.max(96) as f32) / 96.0
}

fn centered_origin(width: i32, height: i32) -> (i32, i32) {
    // SAFETY: `GetSystemMetrics` has no preconditions.
    let (screen_w, screen_h) =
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    ((screen_w - width) / 2, (screen_h - height) / 2)
}

fn register_class(class: &[u16]) -> Result<(), String> {
    // SAFETY: `class` is NUL-terminated and outlives the call; the struct is fully initialized.
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(null()),
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
            hIconSm: null_mut(),
        };
        if RegisterClassExW(&raw const wc) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS {
            Ok(())
        } else {
            Err("RegisterClassExW failed".to_owned())
        }
    }
}

/// Creates the popup window centered on the primary screen; ownership of `state` moves to it.
fn create_window(
    class: &[u16],
    title: &str,
    size: (i32, i32),
    state: Box<WinState>,
) -> Result<HWND, String> {
    let title = wide(title);
    let (left, top) = centered_origin(size.0, size.1);
    // SAFETY: every pointer outlives the call; `state` is reclaimed in WM_DESTROY.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            left,
            top,
            size.0,
            size.1,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            Box::into_raw(state).cast_const().cast(),
        )
    };
    if hwnd.is_null() {
        return Err("CreateWindowExW failed".to_owned());
    }
    crate::app_window::track(hwnd);
    Ok(hwnd)
}

/// Builds the GPU chain for the fresh window, then shows and activates it.
fn attach_and_show(hwnd: HWND, size: (i32, i32)) -> Result<(), String> {
    // SAFETY: `hwnd` is the live window created by `create_window`; its state was attached in WM_NCCREATE.
    unsafe {
        let Some(st) = state_mut(hwnd) else {
            DestroyWindow(hwnd);
            return Err("window state missing".to_owned());
        };
        match Gfx::new(hwnd, size.0 as u32, size.1 as u32) {
            Ok(gfx) => st.gfx = Some(gfx),
            Err(e) => {
                DestroyWindow(hwnd);
                return Err(format!("GPU init failed: {e}"));
            }
        }
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetTimer(hwnd, TIMER_TICK, TICK_MS, None);
        render(hwnd);
    }
    Ok(())
}

/// # Safety
/// `hwnd` must be a live window created by [`open`], called on its UI thread.
unsafe fn state_mut<'a>(hwnd: HWND) -> Option<&'a mut WinState> {
    // SAFETY: the caller guarantees `hwnd` is live; GWLP_USERDATA holds our Box<WinState> or 0.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WinState;
    // SAFETY: a non-null pointer came from `Box::into_raw` and is freed only in WM_DESTROY, on this thread.
    unsafe { ptr.as_mut() }
}

/// # Safety
/// `hwnd` must be a live window created by [`open`], called on its UI thread.
unsafe fn render(hwnd: HWND) {
    // SAFETY: forwarded caller contract.
    let Some(st) = (unsafe { state_mut(hwnd) }) else {
        return;
    };
    let frame = Frame {
        title: &st.title,
        page: st.page.as_ref(),
    };
    if let Some(gfx) = st.gfx.as_ref()
        && let Err(e) = gfx.render_full(&frame, st.scale)
    {
        log::error("WINDOW", &format!("render failed: {e}"));
    }
}

/// # Safety
/// Called by Win32 on the window's UI thread with a valid `hwnd`.
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Win32 invokes this on the window's UI thread with a valid `hwnd`; the state pointer
    // is attached in WM_NCCREATE and released in WM_DESTROY.
    unsafe {
        match msg {
            WM_NCCREATE => {
                let cs = lp as *const CREATESTRUCTW;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_NCHITTEST => hit_test(hwnd, lp),
            WM_LBUTTONUP => {
                on_click(hwnd, lp);
                0
            }
            WM_KEYDOWN => {
                on_key(hwnd, wp);
                0
            }
            WM_TIMER if wp == TIMER_TICK => {
                if let Some(st) = state_mut(hwnd) {
                    st.page.tick(Ctl { hwnd });
                }
                render(hwnd);
                0
            }
            WM_RENDER => {
                render(hwnd);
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

/// The click or hover point of `lp` (screen coordinates) as client DIPs, with the window width.
///
/// # Safety
/// `hwnd` must be a live window created by [`open`], called on its UI thread.
unsafe fn client_dip(hwnd: HWND, lp: LPARAM) -> Option<(f32, f32, f32)> {
    // SAFETY: forwarded caller contract.
    let st = unsafe { state_mut(hwnd) }?;
    let mut pt = POINT {
        x: i32::from((lp & 0xffff) as u16 as i16),
        y: i32::from(((lp >> 16) & 0xffff) as u16 as i16),
    };
    // SAFETY: `pt` is a valid in/out point for this live window.
    unsafe {
        ScreenToClient(hwnd, &raw mut pt);
    }
    let scale = st.scale;
    Some((
        pt.x as f32 / scale,
        pt.y as f32 / scale,
        st.width_px as f32 / scale,
    ))
}

/// # Safety
/// `hwnd` must be a live window created by [`open`], called on its UI thread.
unsafe fn hit_test(hwnd: HWND, lp: LPARAM) -> LRESULT {
    // SAFETY: forwarded caller contract.
    let Some((x, y, width)) = (unsafe { client_dip(hwnd, lp) }) else {
        return HTCLIENT as LRESULT;
    };
    let in_bar = (0.0..TITLE_BAR_DIP).contains(&y);
    let on_close = x >= width - CLOSE_BOX_DIP;
    if in_bar && !on_close {
        HTCAPTION as LRESULT
    } else {
        HTCLIENT as LRESULT
    }
}

/// # Safety
/// `hwnd` must be a live window created by [`open`], called on its UI thread.
unsafe fn on_click(hwnd: HWND, lp: LPARAM) {
    // SAFETY: forwarded caller contract.
    let Some((x, y, width)) = (unsafe { client_dip(hwnd, lp) }) else {
        return;
    };
    let ctl = Ctl { hwnd };
    if y < TITLE_BAR_DIP {
        if x >= width - CLOSE_BOX_DIP {
            ctl.close();
        }
        return;
    }
    // SAFETY: forwarded caller contract.
    if let Some(st) = unsafe { state_mut(hwnd) } {
        st.page.click(ctl, x, y - TITLE_BAR_DIP);
    }
    ctl.redraw();
}

/// # Safety
/// `hwnd` must be a live window created by [`open`], called on its UI thread.
unsafe fn on_key(hwnd: HWND, wp: WPARAM) {
    let ctl = Ctl { hwnd };
    if wp == VK_ESCAPE {
        ctl.close();
        return;
    }
    // SAFETY: forwarded caller contract.
    if let Some(st) = unsafe { state_mut(hwnd) } {
        st.page.key(ctl, wp as u32);
    }
    ctl.redraw();
}

/// # Safety
/// `hwnd` must be a live window created by [`open`], called on its UI thread.
unsafe fn on_destroy(hwnd: HWND) {
    // SAFETY: forwarded caller contract; the pointer is the Box leaked in `create_window`, reclaimed once.
    unsafe {
        KillTimer(hwnd, TIMER_TICK);
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WinState;
        if ptr.is_null() {
            return;
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let st = Box::from_raw(ptr);
        if st.quit_on_close {
            PostQuitMessage(0);
        }
    }
}
