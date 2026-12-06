//! Borderless popup windows: creation, placement, focus and routing of Win32 input to a model.
//!
//! A popup is a `WS_POPUP` window that takes keyboard focus, drawn through a [`Surface`] in DIP
//! coordinates and clipped to a rounded region its model can reshape. Its contents are a
//! [`Handler`] model kept in an `Rc<RefCell<_>>`; the hub that owns the model can update it between
//! messages.
//!
//! Re-entrancy rule: a model must not be borrowed while its window is shown, hidden, or focused,
//! because those calls send messages synchronously. Use the [`Host`] methods instead, which post or
//! record state that the window applies after the model returns.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use vnotch_rust::events::WM_VNOTCH_WAKE;
use windows::core::Result as ComResult;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, SetWindowRgn, ValidateRect,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::Ime::ISC_SHOWUICOMPOSITIONWINDOW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_CONTROL, VK_F4, VK_MENU, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId, HWND_TOPMOST,
    IDC_ARROW, IsWindowVisible, KillTimer, LoadCursorW, PostMessageW, RegisterClassExW, SW_HIDE,
    SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CHAR, WM_CLOSE, WM_DESTROY,
    WM_DPICHANGED, WM_ERASEBKGND, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_SETCONTEXT,
    WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCCREATE, WM_PAINT, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSEXW, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::draw::DrawCx;
use crate::log;
use crate::settings_ui::live;
use crate::wide::wide;

use super::ime::{self, CaretRect, Composition};
use super::surface::Surface;

const CLASS_NAME: &str = "VNotchPopup";
const WM_POPUP_HIDE: u32 = WM_APP + 0x10;
/// Paint request: a `WS_EX_NOREDIRECTIONBITMAP` window gets no `WM_PAINT`, so repaints are posted.
const WM_POPUP_PAINT: u32 = WM_APP + 0x11;
const WHEEL_UNIT: f32 = 120.0;
const DEFAULT_DPI: u32 = 96;
/// `MK_LBUTTON`: the left button is held during a mouse message (`wParam`).
const MK_LBUTTON: usize = 0x0001;

/// A size in DIPs.
pub type SizeDip = (f32, f32);
/// A rectangle `(left, top, width, height)` in DIPs.
pub type RectDip = (f32, f32, f32, f32);

/// The kind of a pointer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseKind {
    /// Left button pressed.
    Down,
    /// Pointer moved while the left button is held.
    Drag,
    /// Left button released.
    Up,
    /// Pointer moved with no button held (hover).
    Move,
}

/// Keyboard modifiers held when an event happened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Control.
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
    /// Alt.
    pub alt: bool,
}

/// Something that happened to a popup, delivered to its model.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A non-text key went down (`key` is a Win32 virtual-key code).
    Key {
        /// Virtual-key code.
        key: u16,
        /// Modifiers held.
        mods: Modifiers,
    },
    /// A character was typed (surrogate pairs are combined; control characters are dropped).
    Char(char),
    /// An input method committed `text` at the caret.
    Text(String),
    /// The input method's composition changed; `None` once it ended or became empty.
    Composition(Option<Composition>),
    /// A pointer event in DIPs from the window's top-left.
    Mouse {
        /// Kind of event.
        kind: MouseKind,
        /// Horizontal position in DIPs.
        x: f32,
        /// Vertical position in DIPs.
        y: f32,
        /// Modifiers held.
        mods: Modifiers,
    },
    /// The pointer left the window.
    Leave,
    /// Wheel movement in notches (positive is away from the user).
    Wheel {
        /// Notches scrolled.
        lines: f32,
    },
    /// A timer set with [`Host::set_timer`] fired.
    Timer(usize),
    /// Another thread posted to this window's event queue or mailbox.
    Wake,
    /// The window gained (`true`) or lost (`false`) activation.
    Focus(bool),
    /// The live settings changed; read them again.
    Settings,
}

/// The model of a popup window: paints itself and reacts to events.
pub trait Handler {
    /// Paints the window. Coordinates are DIPs with the origin at the top-left corner.
    ///
    /// # Errors
    /// Returns the first failing Direct2D or DirectWrite call.
    fn paint(&mut self, cx: &DrawCx<'_>, size: SizeDip, host: Host) -> ComResult<()>;

    /// Reacts to `event`. The window is repainted afterwards.
    fn event(&mut self, host: Host, event: Event);

    /// Binds the model to its window, which receives the wakeups of its engines and queues.
    ///
    /// Called once, after the window exists and before the first event. A null window handle
    /// (offscreen rendering) is allowed; engines then post nothing.
    ///
    /// # Errors
    /// Returns a message when an engine or store the model needs cannot be created.
    fn attach(&mut self, hwnd: HWND) -> Result<(), String>;
}

/// Handle a model uses to ask its window for work. Every method posts or records state without
/// sending a message, so it is safe to call from inside [`Handler`] methods.
#[derive(Debug, Clone, Copy)]
pub struct Host {
    hwnd: HWND,
}

impl Host {
    /// A handle with no window, for offscreen rendering. Its window methods do nothing.
    #[must_use]
    pub const fn detached() -> Self {
        Self { hwnd: null_mut() }
    }

    /// Schedules a repaint.
    pub fn redraw(self) {
        // SAFETY: `hwnd` is the live window this handle was created for; InvalidateRect only marks it.
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
            PostMessageW(self.hwnd, WM_POPUP_PAINT, 0, 0);
        }
    }

    /// Hides the window after the current message is handled.
    pub fn hide(self) {
        // SAFETY: posting to the live window; the message is handled later on the same thread.
        unsafe {
            PostMessageW(self.hwnd, WM_POPUP_HIDE, 0, 0);
        }
    }

    /// Starts (or restarts) timer `id` firing every `ms` milliseconds.
    pub fn set_timer(self, id: usize, ms: u32) {
        // SAFETY: a timer on the live window with no callback, so it posts WM_TIMER.
        unsafe {
            SetTimer(self.hwnd, id, ms, None);
        }
    }

    /// Stops timer `id`.
    pub fn kill_timer(self, id: usize) {
        // SAFETY: killing a timer of the live window; a missing timer is harmless.
        unsafe {
            KillTimer(self.hwnd, id);
        }
    }

    /// Where the caret is, so an input method opens its candidate list next to it.
    pub fn set_ime_caret(self, caret: CaretRect) {
        if let Some(st) = state(self.hwnd) {
            st.ime_caret.set(Some(caret));
        }
    }

    /// Clips the window to `rect` (DIPs from its top-left) with corners of `radius`, so a model that paints less than
    /// its full size shows only that part. Applied after the model returns.
    pub fn set_shape(self, rect: RectDip, radius: f32) {
        if let Some(st) = state(self.hwnd) {
            st.shape.set((rect, radius));
        }
    }

    /// Whether the window is currently shown.
    #[must_use]
    pub fn is_visible(self) -> bool {
        // SAFETY: a plain query; a null or destroyed handle reports not visible.
        unsafe { IsWindowVisible(self.hwnd) != 0 }
    }
}

/// Size, corner radius and placement of a popup, in DIPs.
#[derive(Debug, Clone, Copy)]
pub struct Spec {
    /// Client size in DIPs: the largest area the window ever draws.
    pub size: SizeDip,
    /// Corner radius of the initial clipping region in DIPs.
    pub corner_radius: f32,
    /// Where the window opens.
    pub placement: Placement,
}

/// Where a popup opens: centred horizontally on the work area of the monitor under the pointer,
/// `max(min_top, top_fraction × work height)` DIPs below its top.
#[derive(Debug, Clone, Copy)]
pub struct Placement {
    /// Smallest distance from the top of the work area, in DIPs.
    pub min_top: f32,
    /// Share of the work area's height kept above the window.
    pub top_fraction: f32,
}

/// Type-erased access to a model, implemented for `RefCell<M>`.
trait Dispatch {
    fn paint(&self, cx: &DrawCx<'_>, size: SizeDip, host: Host);
    fn event(&self, host: Host, event: Event);
}

impl<M: Handler> Dispatch for RefCell<M> {
    fn paint(&self, cx: &DrawCx<'_>, size: SizeDip, host: Host) {
        if let Err(e) = self.borrow_mut().paint(cx, size, host) {
            log::error("POPUP", &format!("paint failed: {e}"));
        }
    }

    fn event(&self, host: Host, event: Event) {
        self.borrow_mut().event(host, event);
    }
}

/// Per-window state, owned by the window through `GWLP_USERDATA` until `WM_DESTROY`.
type ShapeKey = (i32, i32, i32, i32, i32);

struct State {
    spec: Cell<Spec>,
    anchor: Cell<Option<(f32, f32)>>,
    model: Rc<dyn Dispatch>,
    surface: RefCell<Option<Surface>>,
    scale: Cell<f32>,
    high_surrogate: Cell<Option<u16>>,
    shape: Cell<(RectDip, f32)>,
    applied_shape: Cell<Option<ShapeKey>>,
    ime_caret: Cell<Option<CaretRect>>,
    composing: Cell<bool>,
    tracking_leave: Cell<bool>,
}

/// A popup window. Dropping it destroys the window.
pub struct Popup {
    hwnd: HWND,
}

fn create_popup_window(state: Box<State>) -> Result<HWND, String> {
    let class = wide(CLASS_NAME);
    let title = wide(vnotch_core::branding::DISPLAY_NAME);
    // SAFETY: the class is registered; `title` and `class` outlive the call; `state` is owned
    // by the window from WM_NCCREATE until WM_DESTROY frees it.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            Box::into_raw(state).cast_const().cast(),
        )
    };
    if hwnd.is_null() {
        return Err("CreateWindowExW failed for popup".to_owned());
    }
    Ok(hwnd)
}

impl Popup {
    /// Creates a hidden popup for `model`. Call [`Popup::show`] to display it.
    ///
    /// # Errors
    /// Returns a message when the window class or the window cannot be created.
    pub fn create<M: Handler + 'static>(
        spec: Spec,
        model: &Rc<RefCell<M>>,
    ) -> Result<Self, String> {
        register_class()?;
        let (_, dpi) = target_work_area();
        let state = Box::new(State {
            spec: Cell::new(spec),
            anchor: Cell::new(None),
            model: Rc::clone(model) as Rc<dyn Dispatch>,
            surface: RefCell::new(None),
            scale: Cell::new(dpi as f32 / DEFAULT_DPI as f32),
            high_surrogate: Cell::new(None),
            shape: Cell::new(((0.0, 0.0, spec.size.0, spec.size.1), spec.corner_radius)),
            applied_shape: Cell::new(None),
            ime_caret: Cell::new(None),
            composing: Cell::new(false),
            tracking_leave: Cell::new(false),
        });
        let hwnd = create_popup_window(state)?;
        crate::app_window::track(hwnd);
        live::subscribe(hwnd);
        Ok(Self { hwnd })
    }

    /// Positions the window at `screen_dip` with `size_dip`, makes it visible, and gives it focus.
    pub fn show_at(&self, screen_dip: (f32, f32), size_dip: SizeDip) {
        if let Some(st) = state(self.hwnd) {
            let mut spec = st.spec.get();
            if spec.size != size_dip {
                spec.size = size_dip;
                st.spec.set(spec);
                *st.surface.borrow_mut() = None;
            }
            st.anchor.set(Some(screen_dip));
        }
        self.show();
    }

    /// Positions the window on the monitor under the pointer, makes it visible and gives it
    /// keyboard focus.
    pub fn show(&self) {
        let hwnd = self.hwnd;
        if let Some(st) = state(hwnd) {
            place(hwnd, st);
        }
        bring_to_front(hwnd);
        Host { hwnd }.redraw();
    }

    /// Hides the window; its model keeps its state.
    pub fn hide(&self) {
        // SAFETY: the window is live.
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
        release_surface(self.hwnd);
    }

    /// Whether the window is currently shown.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.host().is_visible()
    }

    /// The handle the model uses to talk to this window.
    #[must_use]
    pub const fn host(&self) -> Host {
        Host { hwnd: self.hwnd }
    }

    /// The window handle, for routing other APIs (event queues, IME) to it.
    #[must_use]
    pub const fn hwnd(&self) -> HWND {
        self.hwnd
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: the window is live until this call; WM_DESTROY frees its state.
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

fn register_class() -> Result<(), String> {
    static REGISTERED: AtomicBool = AtomicBool::new(false);
    if REGISTERED.load(Ordering::Acquire) {
        return Ok(());
    }
    let class = wide(CLASS_NAME);
    // SAFETY: the class name outlives the call; the structure is fully initialized.
    let atom = unsafe {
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
        RegisterClassExW(&raw const wc)
    };
    if atom == 0 {
        return Err("RegisterClassExW failed for popup".to_owned());
    }
    REGISTERED.store(true, Ordering::Release);
    Ok(())
}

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

/// The window's state, or `None` once `WM_DESTROY` has cleared it (or for a null handle).
fn state<'a>(hwnd: HWND) -> Option<&'a State> {
    if hwnd.is_null() {
        return None;
    }
    // SAFETY: GWLP_USERDATA holds the Box<State> leaked in `Popup::create`; it is cleared and freed
    // only in WM_DESTROY on this same thread, so the pointer is valid whenever it is non-null.
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() }
}

fn physical(size: SizeDip, scale: f32) -> (i32, i32) {
    (
        (size.0 * scale).round() as i32,
        (size.1 * scale).round() as i32,
    )
}

/// Moves the window to its place on the monitor under the pointer, shows it, and sizes its surface.
///
/// The new scale is recorded before the move, so the `WM_DPICHANGED` the move may send is
/// recognised as already handled.
fn place(hwnd: HWND, st: &State) {
    let (work, dpi) = target_work_area();
    let scale = dpi as f32 / DEFAULT_DPI as f32;
    if (st.scale.get() - scale).abs() > f32::EPSILON {
        st.scale.set(scale);
        *st.surface.borrow_mut() = None;
        st.applied_shape.set(None);
    }
    let spec = st.spec.get();
    let (width, height) = physical(spec.size, scale);
    let (left, top) = if let Some((ax, ay)) = st.anchor.get() {
        let left =
            ((ax * scale).round() as i32).clamp(work.left, (work.right - width).max(work.left));
        let top =
            ((ay * scale).round() as i32).clamp(work.top, (work.bottom - height).max(work.top));
        (left, top)
    } else {
        let work_height = (work.bottom - work.top) as f32;
        let top_dip = spec
            .placement
            .min_top
            .max(work_height / scale * spec.placement.top_fraction);
        (
            work.left + (work.right - work.left - width) / 2,
            work.top + (top_dip * scale).round() as i32,
        )
    };
    // SAFETY: the window is live.
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, left, top, width, height, SWP_SHOWWINDOW);
    }
    apply_shape(hwnd, st);
    ensure_surface(hwnd, st);
}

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

/// Clips the window to the model's shape at the current scale when it changed.
fn apply_shape(hwnd: HWND, st: &State) {
    let ((left, top, width, height), radius) = st.shape.get();
    let scale = st.scale.get();
    let px = |v: f32| (v * scale).round() as i32;
    let key = (
        px(left),
        px(top),
        px(left + width),
        px(top + height),
        px(radius * 2.0),
    );
    if st.applied_shape.get() == Some(key) {
        return;
    }
    st.applied_shape.set(Some(key));
    let (left_px, top_px, right_px, bottom_px, diam_px) = key;
    // SAFETY: the window is live; the region is handed to the window, which owns it afterwards.
    unsafe {
        let region = CreateRoundRectRgn(
            left_px,
            top_px,
            right_px + 1,
            bottom_px + 1,
            diam_px,
            diam_px,
        );
        SetWindowRgn(hwnd, region, 1);
    }
}

/// Creates the surface on first use after a size or DPI change. Returns whether one exists.
fn ensure_surface(hwnd: HWND, st: &State) -> bool {
    if st.surface.borrow().is_some() {
        return true;
    }
    let (width, height) = physical(st.spec.get().size, st.scale.get());
    match Surface::new(hwnd.cast::<c_void>(), width as u32, height as u32) {
        Ok(surface) => {
            *st.surface.borrow_mut() = Some(surface);
            true
        }
        Err(e) => {
            log::error("POPUP", &format!("surface create failed: {e}"));
            false
        }
    }
}

/// Drops the window's device chain and swap chain while it is hidden; `show` builds them again.
fn release_surface(hwnd: HWND) {
    if let Some(st) = state(hwnd) {
        *st.surface.borrow_mut() = None;
    }
}

fn render(hwnd: HWND) {
    // SAFETY: a plain visibility query; a hidden window keeps no GPU surface.
    let shown = unsafe { IsWindowVisible(hwnd) } != 0;
    if let Some(st) = state(hwnd)
        && shown
        && ensure_surface(hwnd, st)
    {
        let host = Host { hwnd };
        let size = st.spec.get().size;
        let painted = st.surface.borrow().as_ref().map(|surface| {
            surface.paint(st.scale.get(), |cx| {
                st.model.paint(cx, size, host);
                Ok(())
            })
        });
        if let Some(Err(e)) = painted {
            log::error("POPUP", &format!("present failed, surface rebuilt: {e}"));
            *st.surface.borrow_mut() = None;
        }
        after_model(hwnd, st);
    }
    // SAFETY: validating the live window's paint region after drawing it.
    unsafe {
        ValidateRect(hwnd, null());
    }
}

/// Applies what the model recorded through its [`Host`]: the window shape and the IME position.
fn after_model(hwnd: HWND, st: &State) {
    apply_shape(hwnd, st);
    if st.composing.get()
        && let Some(caret) = st.ime_caret.get()
    {
        ime::place_windows(hwnd, caret, st.scale.get());
    }
}

fn dispatch(hwnd: HWND, event: Event) {
    if let Some(st) = state(hwnd) {
        st.model.event(Host { hwnd }, event);
        after_model(hwnd, st);
        Host { hwnd }.redraw();
    }
}

fn modifiers() -> Modifiers {
    // SAFETY: keyboard state queries have no preconditions.
    let down = |vk: u16| unsafe { GetKeyState(i32::from(vk)) < 0 };
    Modifiers {
        ctrl: down(VK_CONTROL),
        shift: down(VK_SHIFT),
        alt: down(VK_MENU),
    }
}

/// Converts a signed 16-bit coordinate pair packed in `lp` to DIPs.
fn packed_point(lp: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lp & 0xffff) as i16;
    let y = ((lp >> 16) & 0xffff) as i16;
    (f32::from(x) / scale, f32::from(y) / scale)
}

fn on_char(hwnd: HWND, unit: u16) {
    let Some(st) = state(hwnd) else { return };
    match unit {
        0xD800..=0xDBFF => st.high_surrogate.set(Some(unit)),
        0xDC00..=0xDFFF => {
            let pair = st.high_surrogate.take().map(|hi| [hi, unit]);
            if let Some(c) = pair
                .and_then(|p| char::decode_utf16(p).next())
                .and_then(Result::ok)
            {
                dispatch(hwnd, Event::Char(c));
            }
        }
        _ => {
            st.high_surrogate.set(None);
            if let Some(c) = char::from_u32(u32::from(unit)).filter(|c| !c.is_control()) {
                dispatch(hwnd, Event::Char(c));
            }
        }
    }
}

fn mouse_kind(hwnd: HWND, msg: u32, wp: WPARAM) -> MouseKind {
    match msg {
        WM_LBUTTONDOWN => {
            // SAFETY: capturing the live window keeps drags reporting after the pointer leaves it.
            unsafe { SetCapture(hwnd) };
            MouseKind::Down
        }
        WM_LBUTTONUP => {
            // SAFETY: releases this thread's own capture; harmless when none is held.
            unsafe { ReleaseCapture() };
            MouseKind::Up
        }
        _ if (wp & MK_LBUTTON) != 0 => MouseKind::Drag,
        _ => MouseKind::Move,
    }
}

fn on_mouse(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
    let Some(st) = state(hwnd) else { return };
    let kind = mouse_kind(hwnd, msg, wp);
    if !st.tracking_leave.replace(true) {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        // SAFETY: the structure is fully initialized for the live window.
        unsafe { TrackMouseEvent(&raw mut track) };
    }
    let (x, y) = packed_point(lp, st.scale.get());
    dispatch(
        hwnd,
        Event::Mouse {
            kind,
            x,
            y,
            mods: modifiers(),
        },
    );
}

fn on_wheel(hwnd: HWND, wp: WPARAM) {
    let delta = ((wp >> 16) & 0xffff) as i16;
    dispatch(
        hwnd,
        Event::Wheel {
            lines: f32::from(delta) / WHEEL_UNIT,
        },
    );
}

/// Input messages: keyboard, text, pointer and wheel.
fn on_input(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_KEYDOWN => dispatch(
            hwnd,
            Event::Key {
                key: wp as u16,
                mods: modifiers(),
            },
        ),
        // Alt+F4 keeps its default meaning (WM_CLOSE, which hides the window).
        WM_SYSKEYDOWN if wp as u16 != VK_F4 => dispatch(
            hwnd,
            Event::Key {
                key: wp as u16,
                mods: modifiers(),
            },
        ),
        WM_CHAR => on_char(hwnd, wp as u16),
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE => on_mouse(hwnd, msg, wp, lp),
        WM_MOUSELEAVE => {
            if let Some(st) = state(hwnd) {
                st.tracking_leave.set(false);
            }
            dispatch(hwnd, Event::Leave);
        }
        WM_MOUSEWHEEL => on_wheel(hwnd, wp),
        _ => return on_ime(hwnd, msg, wp, lp),
    }
    Some(0)
}

/// Input method messages. The composition is drawn by the model, so the IME's own composition
/// window is suppressed and committed text arrives as [`Event::Text`] instead of `WM_CHAR`.
fn on_ime(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_IME_SETCONTEXT => {
            let without_window = (lp as u32 & !ISC_SHOWUICOMPOSITIONWINDOW) as LPARAM;
            // SAFETY: default processing with the composition window flag cleared.
            return Some(unsafe { DefWindowProcW(hwnd, msg, wp, without_window) });
        }
        WM_IME_STARTCOMPOSITION => {
            if let Some(st) = state(hwnd) {
                st.composing.set(true);
                if let Some(caret) = st.ime_caret.get() {
                    ime::place_windows(hwnd, caret, st.scale.get());
                }
            }
        }
        WM_IME_COMPOSITION => {
            let update = ime::read_update(hwnd, lp);
            if let Some(text) = update.committed {
                dispatch(hwnd, Event::Text(text));
            }
            match update.composing {
                ime::CompositionChange::Active(comp) => {
                    dispatch(hwnd, Event::Composition(Some(comp)));
                }
                ime::CompositionChange::Cleared => dispatch(hwnd, Event::Composition(None)),
                ime::CompositionChange::Unchanged => {}
            }
        }
        WM_IME_ENDCOMPOSITION => {
            if let Some(st) = state(hwnd) {
                st.composing.set(false);
            }
            dispatch(hwnd, Event::Composition(None));
        }
        _ => return None,
    }
    Some(0)
}

/// Window-level messages: focus, timers, wakeups, placement and lifetime.
fn on_window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_PAINT | WM_POPUP_PAINT => render(hwnd),
        WM_ERASEBKGND => {}
        WM_ACTIVATE => dispatch(hwnd, Event::Focus((wp & 0xffff) as u32 != WA_INACTIVE)),
        WM_TIMER => dispatch(hwnd, Event::Timer(wp)),
        WM_VNOTCH_WAKE => dispatch(hwnd, Event::Wake),
        live::SETTINGS_CHANGED => dispatch(hwnd, Event::Settings),
        WM_POPUP_HIDE | WM_CLOSE => {
            // SAFETY: hiding the live window; WM_CLOSE is turned into a hide so the model survives.
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            release_surface(hwnd);
        }
        WM_DPICHANGED => on_dpi_changed(hwnd, wp, lp),
        WM_DESTROY => on_destroy(hwnd),
        _ => return None,
    }
    Some(0)
}

/// The window moved to a monitor with another DPI: take Windows' suggested rectangle, rebuild the
/// surface at the new pixel size and reshape the region. A move made by [`place`] has already
/// recorded the new scale and is left alone.
fn on_dpi_changed(hwnd: HWND, wp: WPARAM, lp: LPARAM) {
    let Some(st) = state(hwnd) else { return };
    let dpi = ((wp >> 16) & 0xffff) as u32;
    let scale = dpi.max(1) as f32 / DEFAULT_DPI as f32;
    if (st.scale.get() - scale).abs() <= f32::EPSILON {
        return;
    }
    st.scale.set(scale);
    *st.surface.borrow_mut() = None;
    st.applied_shape.set(None);
    // SAFETY: WM_DPICHANGED passes a valid RECT in lParam for the duration of the message.
    let rect = unsafe { *(lp as *const RECT) };
    let (width, height) = physical(st.spec.get().size, scale);
    // SAFETY: positioning the live window at the suggested origin with the size of the new scale.
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            rect.left,
            rect.top,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    apply_shape(hwnd, st);
    Host { hwnd }.redraw();
}

fn on_destroy(hwnd: HWND) {
    // SAFETY: reads and clears our own GWLP_USERDATA; the pointer came from Box::into_raw in
    // `Popup::create`, so it is reclaimed exactly once.
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
        if !ptr.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
        }
    }
}

/// # Safety
/// Called by Win32 on the window's thread with a valid `hwnd`.
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        // SAFETY: for WM_NCCREATE, lParam points at the CREATESTRUCTW that `Popup::create` passed.
        let create = unsafe { &*(lp as *const CREATESTRUCTW) };
        // SAFETY: storing our state pointer in the window's user data before any other message.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
    }
    if let Some(result) = on_input(hwnd, msg, wp, lp).or_else(|| on_window(hwnd, msg, wp, lp)) {
        return result;
    }
    // SAFETY: default processing for messages this window does not handle.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
