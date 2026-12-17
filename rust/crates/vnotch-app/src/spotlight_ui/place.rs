//! The native side of the bar's window: where it opens, its tool-window style, the foreground switch and the rounded
//! clip that keeps clicks on the transparent corners and below the panel out of the bar.

use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateRectRgn, CreateRoundRectRgn, DeleteObject, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST,
    MONITORINFO,
    MonitorFromPoint, SetWindowRgn,
};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, WS_CAPTION, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW,
};

/// The Windows default DPI, which a scale of 1.0 means.
const DEFAULT_DPI: u32 = 96;
/// The window opens at least this far below the top of the work area, in DIPs.
const MIN_TOP: f32 = 72.0;
/// The window opens this fraction of the work area's height below its top.
const TOP_FRACTION: f32 = 0.18;

/// Where the bar opens: the work area and device scale of the monitor under the pointer.
pub struct Target {
    pub(crate) work: RECT,
    /// The whole monitor, taskbar included: where a notch belongs to this target.
    pub(crate) monitor: RECT,
    /// The pointer in device pixels, when the target was taken.
    pub(crate) cursor: POINT,
    /// Device pixels per DIP on that monitor.
    pub scale: f32,
}

impl Target {
    /// The monitor under the pointer.
    #[must_use]
    pub fn under_pointer() -> Self {
        // SAFETY: monitor queries with valid out-pointers; MONITORINFO is plain data.
        unsafe {
            let mut point = POINT { x: 0, y: 0 };
            GetCursorPos(&raw mut point);
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(monitor, &raw mut info);
            let (mut dpi_x, mut dpi_y) = (DEFAULT_DPI, DEFAULT_DPI);
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) != 0 {
                dpi_x = DEFAULT_DPI;
            }
            Self {
                work: info.rcWork,
                monitor: info.rcMonitor,
                cursor: point,
                scale: dpi_x.max(1) as f32 / DEFAULT_DPI as f32,
            }
        }
    }

    /// Top-left corner in device pixels of a window `width_dip` wide whose panel sits `margin_dip` in from its edges:
    /// the panel is centred on the work area, about 18 % down.
    #[must_use]
    pub fn corner(&self, width_dip: f32, margin_dip: f32) -> (i32, i32) {
        let width = (width_dip * self.scale).round() as i32;
        let work_height = (self.work.bottom - self.work.top) as f32;
        let top_dip = MIN_TOP.max(work_height / self.scale * TOP_FRACTION) - margin_dip;
        (
            self.work.left + (self.work.right - self.work.left - width) / 2,
            self.work.top + (top_dip * self.scale).round() as i32,
        )
    }
}

/// Makes the window a tool window (no taskbar button, no Alt+Tab entry) without a caption, and keeps it topmost.
/// winit keeps `WS_CAPTION` on frameless windows; once the window has a region (`SetWindowRgn`) DWM stops drawing its
/// frame and `DefWindowProc` paints the caption over the client top on `WM_NCACTIVATE`, the transparent margin then
/// shows a title strip. winit restores the style on show, so every show calls this again.
pub fn apply_styles(hwnd: HWND) {
    // SAFETY: `hwnd` is the live window of the bar, changed on its own thread.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new_style = style & !(WS_CAPTION as isize);
        let new = (ex | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize);
        if new != ex || new_style != style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, new_style);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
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
}

/// Gives the window the foreground. When another thread owns it (the keyboard-hook fallback has no foreground right),
/// input is attached to that thread for the switch.
pub fn bring_to_front(hwnd: HWND) {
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

/// Clips the window to the rectangle of `width` by `height` device pixels from its top-left, minus the first `top`
/// rows: they stay transparent and let clicks through.
pub fn clip_rect(hwnd: HWND, (width, height): (i32, i32), top: i32) {
    // SAFETY: the window is live; a region the window accepts is owned by it afterwards, else it is deleted here.
    unsafe {
        let region = CreateRectRgn(0, top, width, height);
        if SetWindowRgn(hwnd, region, 1) == 0 {
            DeleteObject(region);
        }
    }
}

/// Clips the window to a rounded rectangle of `width` by `height` device pixels from its top-left; `diameter` is the
/// corner's diameter. The tray menu uses it too.
pub fn clip_rounded(hwnd: HWND, (width, height): (i32, i32), diameter: i32) {
    // SAFETY: the window is live; a region the window accepts is owned by it afterwards, else it is deleted here.
    unsafe {
        let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter);
        if SetWindowRgn(hwnd, region, 1) == 0 {
            DeleteObject(region);
        }
    }
}
