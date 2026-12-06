//! The capture overlay: a borderless topmost window over one monitor that shows the screen as it was when the
//! shortcut fired. The user drags an area (dimmed backdrop, live size label) or picks a colour (magnifier and a
//! strip of recent colours). Esc or a right click cancels; the result goes to [`super::jobs`].

use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BLACK_BRUSH, BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLORONCOLOR,
    CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
    DEFAULT_GUI_FONT, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CALCRECT, DT_LEFT, DT_NOCLIP, DT_NOPREFIX,
    DT_SINGLELINE, DeleteDC, DeleteObject, DrawTextW, EndPaint, FF_SWISS, FW_SEMIBOLD, FillRect,
    FrameRect, GetDC, GetStockObject, HBITMAP, HDC, HFONT, HGDIOBJ, IntersectClipRect,
    InvalidateRect, OUT_DEFAULT_PRECIS, PAINTSTRUCT, ReleaseDC, SRCCOPY, SelectClipRgn,
    SelectObject, SetBkMode, SetStretchBltMode, SetTextColor, StretchDIBits, TRANSPARENT,
    WHITE_BRUSH,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetCursorPos, GetWindowLongPtrW, IDC_CROSS, LoadCursorW, RegisterClassExW, SW_SHOW, SetCursor,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WM_RBUTTONDOWN, WM_SETCURSOR, WNDCLASSEXW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use super::bitmap::Bitmap;
use super::color;
use super::geometry::{Rect, scale};
use super::jobs;
use super::screen::{self, Monitor, bgra_info};
use super::session::{
    MAGNIFIER_RADIUS, Outcome, Pick, Session, magnifier_box, magnifier_cell, sample_origin,
    swatch_at, swatch_rect,
};
use crate::i18n::tr;
use crate::log;
use crate::wide::wide;

/// Window class of the overlay.
const CLASS_NAME: &str = "VNotchCaptureOverlay";
/// Device-independent height of the overlay's text.
const TEXT_DIP: i32 = 14;
/// Device-independent padding inside a text label.
const LABEL_PAD_DIP: i32 = 6;
/// Device-independent gap between a label and what it describes.
const LABEL_GAP_DIP: i32 = 8;
/// Device-independent distance of the hint from the top edge.
const HINT_TOP_DIP: i32 = 28;

/// Whether an overlay is open; the shortcuts ignore presses while one is.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// What the overlay's result is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Save the dragged area as a PNG.
    Screenshot,
    /// Recognise the text of the dragged area.
    Ocr,
    /// Read the QR code of the dragged area.
    Qr,
    /// Pick the colour under the cursor.
    Color,
}

impl Purpose {
    /// The mouse model this purpose uses.
    const fn pick(self) -> Pick {
        match self {
            Self::Color => Pick::Color,
            Self::Screenshot | Self::Ocr | Self::Qr => Pick::Area,
        }
    }
}

/// Opens the overlay for `purpose` on the monitor under the cursor. Does nothing while another overlay is open.
pub fn start(purpose: Purpose) {
    if ACTIVE.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Err(reason) = open(purpose) {
        log::error("CAPTURE", &format!("capture overlay: {reason}"));
        ACTIVE.store(false, Ordering::Release);
    }
}

/// Captures the monitor under the cursor and shows the overlay over it.
fn open(purpose: Purpose) -> Result<(), String> {
    let monitor = screen::monitor_under_cursor().ok_or("no monitor under the cursor")?;
    let frozen = screen::capture(monitor.rect).ok_or("the screen could not be copied")?;
    let swatches = if purpose == Purpose::Color {
        color::load().colors().to_vec()
    } else {
        Vec::new()
    };
    let state = Box::into_raw(Box::new(Window::new(purpose, monitor, frozen, swatches)?));
    register_class();
    // SAFETY: creates a popup over `monitor`; the window procedure takes ownership of `state` through
    // GWLP_USERDATA and frees it in `finish`. The class is registered by `register_class`.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            wide(CLASS_NAME).as_ptr(),
            wide(vnotch_core::branding::DISPLAY_NAME).as_ptr(),
            WS_POPUP,
            monitor.rect.x,
            monitor.rect.y,
            monitor.rect.width,
            monitor.rect.height,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            state.cast(),
        )
    };
    if hwnd.is_null() {
        // SAFETY: the window was not created, so the procedure never took the pointer; reclaim it.
        drop(unsafe { Box::from_raw(state) });
        return Err("CreateWindowExW failed".to_owned());
    }
    // SAFETY: shows and focuses the overlay we just created; focus lets Esc reach it.
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
    Ok(())
}

/// Registers the overlay window class once per process.
fn register_class() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        // SAFETY: registers a window class whose procedure is `proc`; the name is NUL-terminated and lives for the call.
        unsafe {
            let name = wide(CLASS_NAME);
            let class = WNDCLASSEXW {
                cbSize: u32::try_from(std::mem::size_of::<WNDCLASSEXW>()).unwrap_or(0),
                style: CS_DBLCLKS,
                lpfnWndProc: Some(proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: GetModuleHandleW(null()),
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_CROSS),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: name.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&raw const class);
        }
    });
}

/// The overlay's state, owned by its window through `GWLP_USERDATA`.
struct Window {
    purpose: Purpose,
    session: Session,
    dpi: u32,
    surface: (i32, i32),
    frozen: Bitmap,
    dimmed: Option<Bitmap>,
    swatches: Vec<[u8; 3]>,
    font: HFONT,
    back: Backbuffer,
}

impl Window {
    /// The state of an overlay over `monitor` showing `frozen`, starting at the pointer position.
    fn new(
        purpose: Purpose,
        monitor: Monitor,
        frozen: Bitmap,
        swatches: Vec<[u8; 3]>,
    ) -> Result<Self, String> {
        let surface = (monitor.rect.width, monitor.rect.height);
        let dimmed = (purpose != Purpose::Color).then(|| dim(&frozen));
        let font = ui_font(scale(TEXT_DIP, monitor.dpi));
        let back = Backbuffer::new(surface).ok_or("the back buffer could not be created")?;
        let pointer = pointer_on(monitor.rect);
        Ok(Self {
            purpose,
            session: Session::new(purpose.pick(), monitor.dpi, pointer),
            dpi: monitor.dpi,
            surface,
            frozen,
            dimmed,
            swatches,
            font,
            back,
        })
    }

    /// The whole overlay as a rectangle.
    fn surface_rect(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            width: self.surface.0,
            height: self.surface.1,
        }
    }

    /// The part of the overlay a pointer move changes: the selection with its label, or the magnifier.
    fn cursor_bounds(&self) -> Rect {
        match self.purpose {
            Purpose::Color => self.magnifier_area(),
            _ => self
                .session
                .selection()
                .and_then(|s| s.clip(self.surface_rect()))
                .unwrap_or_default(),
        }
    }

    /// The magnifier box for the current cursor, sized for its grid and its colour label.
    fn magnifier_area(&self) -> Rect {
        let grid = magnifier_grid(self.dpi);
        magnifier_box(
            self.session.cursor(),
            self.dpi,
            (grid, grid + grid / 4),
            self.surface,
        )
    }

    /// Turns a finished gesture into work; the overlay itself is torn down by the caller.
    fn complete(&self, outcome: Outcome) {
        match outcome {
            Outcome::Area(rect) => {
                let Some(bitmap) = self.frozen.crop(rect) else {
                    return;
                };
                match self.purpose {
                    Purpose::Ocr => jobs::ocr(bitmap),
                    Purpose::Qr => jobs::qr(bitmap),
                    Purpose::Screenshot | Purpose::Color => jobs::screenshot(bitmap),
                }
            }
            Outcome::Color(point) => {
                if let Some(rgb) = self.frozen.pixel(point.0, point.1) {
                    jobs::color(rgb);
                }
            }
            Outcome::Swatch(index) => {
                if let Some(rgb) = self.swatches.get(index) {
                    jobs::color(*rgb);
                }
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the back buffer's DC must not keep the font selected when it is deleted; the stock GUI font is
        // selected in its place, then our font is deleted.
        unsafe {
            SelectObject(self.back.dc, GetStockObject(DEFAULT_GUI_FONT));
            DeleteObject(self.font);
        }
    }
}

/// The pointer position in the monitor's pixels, or the top-left corner when it cannot be read.
fn pointer_on(monitor: Rect) -> (i32, i32) {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: `point` is a writable POINT for the call.
    unsafe { GetCursorPos(&raw mut point) };
    (point.x - monitor.x, point.y - monitor.y)
}

/// Half-brightness copy of `bitmap` for the area backdrop.
fn dim(bitmap: &Bitmap) -> Bitmap {
    Bitmap::from_bgra(bitmap.width(), bitmap.height(), bitmap.dimmed())
        .unwrap_or_else(|| bitmap.clone())
}

/// Side of the magnifier's grid in pixels.
fn magnifier_grid(dpi: u32) -> i32 {
    (2 * MAGNIFIER_RADIUS + 1) * magnifier_cell(dpi)
}

/// An off-screen DC with a bitmap of the overlay's size, so that paints do not flicker.
struct Backbuffer {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

impl Backbuffer {
    /// A back buffer of `surface` pixels compatible with the screen.
    fn new(surface: (i32, i32)) -> Option<Self> {
        // SAFETY: the screen DC is released below; the memory DC and bitmap are owned by the value returned, or
        // deleted here when they cannot be made.
        unsafe {
            let screen = GetDC(null_mut());
            let dc = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, surface.0, surface.1);
            ReleaseDC(null_mut(), screen);
            if dc.is_null() || bitmap.is_null() {
                DeleteDC(dc);
                DeleteObject(bitmap);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            Some(Self {
                dc,
                bitmap,
                previous,
            })
        }
    }
}

impl Drop for Backbuffer {
    fn drop(&mut self) {
        // SAFETY: deselects the bitmap before deleting it and its DC; neither is in use after the window is gone.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// The overlay's UI font at `height` pixels.
fn ui_font(height: i32) -> HFONT {
    // SAFETY: creates a GDI font from a NUL-terminated face name that lives for the call.
    unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            FW_SEMIBOLD as i32,
            0,
            0,
            0,
            u32::from(DEFAULT_CHARSET),
            u32::from(OUT_DEFAULT_PRECIS),
            u32::from(CLIP_DEFAULT_PRECIS),
            u32::from(CLEARTYPE_QUALITY),
            u32::from(DEFAULT_PITCH) | u32::from(FF_SWISS),
            wide("Segoe UI").as_ptr(),
        )
    }
}

/// A `COLORREF` for an RGB triple.
const fn colorref(rgb: [u8; 3]) -> u32 {
    rgb[0] as u32 | ((rgb[1] as u32) << 8) | ((rgb[2] as u32) << 16)
}

/// Copies `src` of `bitmap` onto `dest` of `dc`, stretching when the sizes differ.
fn blit(dc: HDC, dest: Rect, src: Rect, bitmap: &Bitmap) {
    let info = bgra_info(
        i32::try_from(bitmap.width()).unwrap_or(0),
        i32::try_from(bitmap.height()).unwrap_or(0),
    );
    // SAFETY: `bitmap` holds the top-down BGRA rows `info` describes and outlives the call; `dc` is our back buffer.
    unsafe {
        StretchDIBits(
            dc,
            dest.x,
            dest.y,
            dest.width,
            dest.height,
            src.x,
            src.y,
            src.width,
            src.height,
            bitmap.bgra().as_ptr().cast(),
            &raw const info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

/// Outlines `rect` with a one-pixel white frame.
fn frame(dc: HDC, rect: Rect) {
    let rc = to_rect(rect);
    // SAFETY: the stock white brush needs no release; `rc` lives for the call.
    unsafe { FrameRect(dc, &raw const rc, GetStockObject(WHITE_BRUSH)) };
}

/// Fills `rect` with `rgb`.
fn fill(dc: HDC, rect: Rect, rgb: [u8; 3]) {
    let rc = to_rect(rect);
    // SAFETY: the brush is created and deleted within the call; `rc` lives for it.
    unsafe {
        let brush = CreateSolidBrush(colorref(rgb));
        FillRect(dc, &raw const rc, brush);
        DeleteObject(brush);
    }
}

/// `rect` as a Win32 `RECT`.
const fn to_rect(rect: Rect) -> RECT {
    RECT {
        left: rect.x,
        top: rect.y,
        right: rect.x + rect.width,
        bottom: rect.y + rect.height,
    }
}

/// Size in pixels of `text` drawn with the selected font of `dc`.
fn measure(dc: HDC, text: &str) -> (i32, i32) {
    let units = wide(text);
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `units` is NUL-terminated and `rc` is writable; DT_CALCRECT only measures.
    unsafe {
        DrawTextW(
            dc,
            units.as_ptr(),
            -1,
            &raw mut rc,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
    (rc.right - rc.left, rc.bottom - rc.top)
}

/// Draws `text` as white type on a black box whose top-left corner is `at`, with `pad` around the text;
/// returns the box.
fn text_box(dc: HDC, text: &str, at: (i32, i32), pad: i32) -> Rect {
    let (w, h) = measure(dc, text);
    let rect = Rect {
        x: at.0,
        y: at.1,
        width: w + 2 * pad,
        height: h + 2 * pad,
    };
    fill_black(dc, rect);
    let units = wide(text);
    let mut rc = to_rect(Rect {
        x: rect.x + pad,
        y: rect.y + pad,
        width: w,
        height: h,
    });
    // SAFETY: `units` is NUL-terminated and `rc` lives for the call; the colour and background mode are set on `dc`.
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, colorref([255, 255, 255]));
        DrawTextW(
            dc,
            units.as_ptr(),
            -1,
            &raw mut rc,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP,
        );
    }
    rect
}

/// Fills `rect` with the stock black brush.
fn fill_black(dc: HDC, rect: Rect) {
    let rc = to_rect(rect);
    // SAFETY: the stock black brush needs no release; `rc` lives for the call.
    unsafe { FillRect(dc, &raw const rc, GetStockObject(BLACK_BRUSH)) };
}

/// Moves a label of `size` to `at`, clamped so that it stays on a surface of `surface` pixels.
fn keep_on(at: (i32, i32), size: (i32, i32), surface: (i32, i32)) -> (i32, i32) {
    (
        at.0.clamp(0, (surface.0 - size.0).max(0)),
        at.1.clamp(0, (surface.1 - size.1).max(0)),
    )
}

impl Window {
    /// Draws the overlay into its back buffer, limited to `clip`.
    fn draw(&self, clip: Rect) {
        let dc = self.back.dc;
        // SAFETY: `dc` is the back buffer's DC; the clip is removed below before the buffer is copied out.
        unsafe {
            IntersectClipRect(
                dc,
                clip.x,
                clip.y,
                clip.x + clip.width,
                clip.y + clip.height,
            );
            SelectObject(dc, self.font);
            SetStretchBltMode(dc, COLORONCOLOR);
        }
        match self.purpose {
            Purpose::Color => self.draw_color(dc),
            _ => self.draw_area(dc),
        }
        // SAFETY: removes the clip set above so the next paint starts clean.
        unsafe { SelectClipRgn(dc, null_mut()) };
    }

    /// The area pick: the dimmed screen, the selection at full brightness, its size label and the hint.
    fn draw_area(&self, dc: HDC) {
        let surface = self.surface_rect();
        match &self.dimmed {
            Some(dimmed) => blit(dc, surface, surface, dimmed),
            None => blit(dc, surface, surface, &self.frozen),
        }
        if let Some(sel) = self.session.selection() {
            blit(dc, sel, sel, &self.frozen);
            frame(dc, sel);
            let label = format!("{} × {}", sel.width, sel.height);
            let pad = scale(LABEL_PAD_DIP, self.dpi);
            let (w, h) = measure(dc, &label);
            let below = (sel.x, sel.y + sel.height + scale(LABEL_GAP_DIP, self.dpi));
            text_box(
                dc,
                &label,
                keep_on(below, (w + 2 * pad, h + 2 * pad), self.surface),
                pad,
            );
        }
        self.draw_hint(dc, "capture.overlay.hint");
    }

    /// The colour pick: the screen as it was, the magnifier at the cursor, the colour under it and the recent
    /// colours.
    fn draw_color(&self, dc: HDC) {
        let surface = self.surface_rect();
        blit(dc, surface, surface, &self.frozen);
        let cursor = self.session.cursor();
        let grid = magnifier_grid(self.dpi);
        let cell = magnifier_cell(self.dpi);
        let origin = sample_origin(cursor, self.surface);
        let side = 2 * MAGNIFIER_RADIUS + 1;
        let boxed = self.magnifier_area();
        let dest = Rect {
            x: boxed.x,
            y: boxed.y,
            width: grid,
            height: grid,
        };
        let src = Rect {
            x: origin.0,
            y: origin.1,
            width: side,
            height: side,
        };
        blit(dc, dest, src, &self.frozen);
        frame(
            dc,
            Rect {
                x: dest.x + (cursor.0 - origin.0) * cell,
                y: dest.y + (cursor.1 - origin.1) * cell,
                width: cell,
                height: cell,
            },
        );
        frame(dc, dest);
        self.draw_magnifier_label(dc, dest, cursor);
        self.draw_swatches(dc);
        self.draw_hint(dc, "capture.overlay.colorHint");
    }

    /// The hex text of the colour under the cursor, just below the magnifier.
    fn draw_magnifier_label(&self, dc: HDC, dest: Rect, cursor: (i32, i32)) {
        let Some(rgb) = self.frozen.pixel(cursor.0, cursor.1) else {
            return;
        };
        let pad = scale(LABEL_PAD_DIP, self.dpi);
        let text = color::hex(rgb);
        let (w, h) = measure(dc, &text);
        let at = (dest.x, dest.y + dest.height + pad);
        text_box(
            dc,
            &text,
            keep_on(at, (w + 2 * pad, h + 2 * pad), self.surface),
            pad,
        );
    }

    /// The strip of recent colours at the bottom of the overlay.
    fn draw_swatches(&self, dc: HDC) {
        let count = self.swatches.len();
        for (index, rgb) in self.swatches.iter().enumerate() {
            if let Some(rect) = swatch_rect(index, count, self.dpi, self.surface) {
                fill(dc, rect, *rgb);
                frame(dc, rect);
            }
        }
    }

    /// The instruction line at the top centre, from the string `key`.
    fn draw_hint(&self, dc: HDC, key: &str) {
        let text = tr(key);
        let pad = scale(LABEL_PAD_DIP, self.dpi);
        let (w, _) = measure(dc, &text);
        let x = (self.surface.0 - (w + 2 * pad)) / 2;
        text_box(dc, &text, (x, scale(HINT_TOP_DIP, self.dpi)), pad);
    }
}

/// Paints the invalid part of the overlay: draws it into the back buffer, then copies it to the window.
fn paint(hwnd: HWND, window: &Window) {
    // SAFETY: an all-zero PAINTSTRUCT is valid before BeginPaint fills it.
    let mut ps: PAINTSTRUCT = unsafe { zeroed() };
    // SAFETY: BeginPaint and EndPaint bracket the paint of our own window; `ps` is writable.
    unsafe {
        let hdc = BeginPaint(hwnd, &raw mut ps);
        let rc = ps.rcPaint;
        let clip = Rect {
            x: rc.left,
            y: rc.top,
            width: rc.right - rc.left,
            height: rc.bottom - rc.top,
        };
        window.draw(clip);
        BitBlt(
            hdc,
            clip.x,
            clip.y,
            clip.width,
            clip.height,
            window.back.dc,
            clip.x,
            clip.y,
            SRCCOPY,
        );
        EndPaint(hwnd, &raw const ps);
    }
}

/// Runs `f` on the overlay's state, or does nothing when the state is gone.
fn with_state<R>(hwnd: HWND, f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    // SAFETY: GWLP_USERDATA holds the Box set in WM_NCCREATE until `finish` takes it back; the procedure runs on
    // the UI thread, so this is the only reference to the state while `f` runs.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Window;
    // SAFETY: a non-null pointer is the live Box above and is not aliased while `f` runs.
    unsafe { ptr.as_mut() }.map(f)
}

/// Tears the overlay down and hands its outcome, when the gesture produced one, to the jobs.
fn finish(hwnd: HWND, outcome: Option<Outcome>) {
    // SAFETY: clears the pointer before the window goes away, so the procedure never sees a freed state.
    let ptr = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) } as *mut Window;
    // SAFETY: destroys our own window; its messages are no longer delivered once it is gone.
    unsafe { DestroyWindow(hwnd) };
    ACTIVE.store(false, Ordering::Release);
    if ptr.is_null() {
        return;
    }
    // SAFETY: the pointer came from `Box::into_raw` in `open` and is taken back exactly once, here.
    let window = unsafe { Box::from_raw(ptr) };
    if let Some(outcome) = outcome {
        window.complete(outcome);
    }
}

/// The client point a mouse message carries.
fn point_of(lp: LPARAM) -> (i32, i32) {
    let x = (lp & 0xffff) as u16 as i16;
    let y = ((lp >> 16) & 0xffff) as u16 as i16;
    (i32::from(x), i32::from(y))
}

/// Invalidates what a move changed: the old and the new cursor bounds.
fn invalidate_moved(hwnd: HWND, window: &Window, before: Rect) {
    let rc = to_rect(union(before, window.cursor_bounds()));
    // SAFETY: invalidates a rectangle of our own window; the paint covers it, so no erase is requested.
    unsafe { InvalidateRect(hwnd, &raw const rc, 0) };
}

/// The smallest rectangle that holds both `a` and `b`; an empty rectangle adds nothing.
fn union(a: Rect, b: Rect) -> Rect {
    if a.width == 0 || a.height == 0 {
        return b;
    }
    if b.width == 0 || b.height == 0 {
        return a;
    }
    let left = a.x.min(b.x);
    let top = a.y.min(b.y);
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

/// The overlay's window procedure.
///
/// # Safety
/// Called by the system for the overlay window on its UI thread.
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // SAFETY: forwarded caller contract; the system passes the CREATESTRUCTW for this message.
        WM_NCCREATE => unsafe { on_nc_create(hwnd, msg, wp, lp) },
        WM_ERASEBKGND => 1,
        WM_SETCURSOR => {
            // SAFETY: shows the crosshair cursor that the class already names.
            unsafe { SetCursor(LoadCursorW(null_mut(), IDC_CROSS)) };
            1
        }
        WM_PAINT | WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_KEYDOWN => {
            on_input(hwnd, msg, wp, lp);
            0
        }
        // SAFETY: default processing for messages the overlay does not handle.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Stores the overlay state that the creation call passed, then runs the default processing.
///
/// # Safety
/// `lp` must be the `CREATESTRUCTW` of the window creation, on the UI thread.
unsafe fn on_nc_create(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: `lp` is the CREATESTRUCTW the system passes for this message.
    unsafe {
        let cs = lp as *const CREATESTRUCTW;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

/// The paint and input messages of the overlay.
fn on_input(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
    match msg {
        WM_PAINT => {
            with_state(hwnd, |w| paint(hwnd, w));
        }
        WM_LBUTTONDOWN => on_press(hwnd, point_of(lp)),
        WM_MOUSEMOVE => on_move(hwnd, point_of(lp)),
        WM_LBUTTONUP => on_release(hwnd, point_of(lp)),
        WM_RBUTTONDOWN => finish(hwnd, None),
        WM_KEYDOWN if wp == usize::from(VK_ESCAPE) => finish(hwnd, None),
        _ => {}
    }
}

/// A button press: a colour pick or a swatch click finishes; an area drag starts.
fn on_press(hwnd: HWND, point: (i32, i32)) {
    let outcome = with_state(hwnd, |w| {
        let swatch = swatch_at(point, w.swatches.len(), w.dpi, w.surface);
        w.session.press(point, swatch)
    })
    .flatten();
    match outcome {
        Some(outcome) => finish(hwnd, Some(outcome)),
        None => redraw(hwnd),
    }
}

/// A pointer move: the selection or the magnifier follows, and only the changed part is repainted.
fn on_move(hwnd: HWND, point: (i32, i32)) {
    with_state(hwnd, |w| {
        let before = w.cursor_bounds();
        w.session.move_to(point);
        invalidate_moved(hwnd, w, before);
    });
}

/// A button release: the drag ends, and a large enough area finishes the overlay.
fn on_release(hwnd: HWND, point: (i32, i32)) {
    let outcome = with_state(hwnd, |w| w.session.release(point)).flatten();
    match outcome {
        Some(outcome) => finish(hwnd, Some(outcome)),
        None => redraw(hwnd),
    }
}

/// Repaints the whole overlay.
fn redraw(hwnd: HWND) {
    // SAFETY: invalidates our own window; a null rectangle means its whole client area.
    unsafe { InvalidateRect(hwnd, null(), 0) };
}
