//! The capture overlay's window on the shared Slint thread: the frozen screen, the mouse callbacks and the
//! scene they draw. Other threads reach it through `runtime::post`; the result of a gesture goes to the jobs.

use std::cell::RefCell;
use std::time::Duration;

use slint::{
    CloseRequestResponse, Color, ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer,
    SharedString, Timer, VecModel, Weak,
};
use vnotch_core::branding::DISPLAY_NAME;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, WS_EX_TOOLWINDOW,
};

use super::model::{self, Magnifier, Scene, Shot};
use super::{Purpose, mark_idle};
use crate::capture::bitmap::Bitmap;
use crate::capture::geometry::{Rect, scale};
use crate::capture::jobs;
use crate::capture::session::{Outcome, Session};
use crate::log;
use crate::slint_ui::generated::{CaptureBridge, CaptureWindow, SwatchItem};
use crate::slint_ui::native;

const TAG: &str = "CAPTURE";

thread_local! {
    /// The open overlay, if any. A closed one stays until [`drop_closed`] runs on a later turn.
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// The open overlay: the shot, the mouse state and the window that shows them.
struct Open {
    shot: Shot,
    session: Session,
    view: CaptureWindow,
    shown: Scene,
    /// The overlay was hidden; it is dropped on a later turn.
    closed: bool,
}

/// Opens the overlay over `shot`, on top of its monitor, with keyboard focus.
pub(super) fn show(shot: Shot) {
    let monitor = shot.monitor;
    let session = shot.session();
    let scene = model::scene(&shot, &session);
    let view = match CaptureWindow::new() {
        Ok(view) => view,
        Err(e) => {
            log::error(TAG, &format!("overlay could not open: {e}"));
            mark_idle();
            return;
        }
    };
    crate::slint_ui::sync_accent(&view);
    frame(&view, &shot);
    apply(&view, &scene);
    place(&view, monitor);
    wire(&view);
    if let Err(e) = view.show() {
        log::error(TAG, &format!("overlay could not show: {e}"));
        mark_idle();
        return;
    }
    let weak = view.as_weak();
    let replaced = OPEN.with(|cell| {
        cell.replace(Some(Open {
            shot,
            session,
            view,
            shown: scene,
            closed: false,
        }))
    });
    drop(replaced);
    native::when_native(weak.clone(), TAG, ready(weak, monitor));
    log::info(TAG, "overlay opened");
}

/// The native setup once the window exists: no taskbar button, exactly the monitor's rectangle (Slint may
/// have sized it for another monitor's scale), foreground, then keys go to the scope.
fn ready(weak: Weak<CaptureWindow>, monitor: Rect) -> impl FnOnce(HWND) + 'static {
    move |hwnd| {
        // SAFETY: `hwnd` is the live native handle handed over by `native::when_native`; the style is read
        // and written back, and the window moved, for that window only.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_TOOLWINDOW as isize);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                monitor.x,
                monitor.y,
                monitor.width,
                monitor.height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            SetForegroundWindow(hwnd);
        }
        if let Some(view) = weak.upgrade() {
            view.invoke_focus_root();
        }
    }
}

/// Covers `monitor` exactly, in its physical pixels.
fn place(view: &CaptureWindow, monitor: Rect) {
    let window = view.window();
    window.set_position(slint::PhysicalPosition::new(monitor.x, monitor.y));
    window.set_size(slint::PhysicalSize::new(
        u32::try_from(monitor.width).unwrap_or(0),
        u32::try_from(monitor.height).unwrap_or(0),
    ));
}

/// Sets what does not change while the overlay is open: the title, the frozen screen and the text metrics.
pub(super) fn frame(view: &CaptureWindow, shot: &Shot) {
    view.set_window_title(DISPLAY_NAME.into());
    view.set_frozen(frozen_image(&shot.frozen));
    view.set_font_px(scale(model::TEXT_DIP, shot.dpi));
    view.set_pad_px(scale(model::LABEL_PAD_DIP, shot.dpi));
    view.set_hint_top_px(scale(model::HINT_TOP_DIP, shot.dpi));
}

/// The frozen screen as a Slint image, one opaque RGBA pixel per BGRA pixel.
fn frozen_image(bitmap: &Bitmap) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(bitmap.width(), bitmap.height());
    for (dst, src) in buffer
        .make_mut_slice()
        .iter_mut()
        .zip(bitmap.bgra().as_chunks::<4>().0)
    {
        *dst = Rgba8Pixel {
            r: src[2],
            g: src[1],
            b: src[0],
            a: u8::MAX,
        };
    }
    Image::from_rgba8(buffer)
}

/// Connects the bridge's mouse callbacks and the close request to the open overlay. Pointer positions arrive
/// in physical pixels of the monitor, which is what the session works in.
fn wire(view: &CaptureWindow) {
    let bridge = view.global::<CaptureBridge<'_>>();
    bridge.on_press(|x, y| act(|o| on_press(o, (x, y))));
    bridge.on_drag(|x, y| {
        act(|o| {
            o.session.move_to((x, y));
            push(o);
        });
    });
    bridge.on_release(|x, y| act(|o| on_release(o, (x, y))));
    bridge.on_cancel(|| act(|o| finish(o, None)));
    view.window().on_close_requested(|| {
        act(|o| finish(o, None));
        CloseRequestResponse::KeepWindowShown
    });
}

/// A press: a swatch click or a colour pick finishes; an area drag starts here.
fn on_press(o: &mut Open, point: (i32, i32)) {
    let swatch = model::swatch_index(&o.shot, point);
    match o.session.press(point, swatch) {
        Some(outcome) => finish(o, Some(outcome)),
        None => push(o),
    }
}

/// A release: a large enough area finishes; a smaller one is dropped and the overlay waits for another drag.
fn on_release(o: &mut Open, point: (i32, i32)) {
    match o.session.release(point) {
        Some(outcome) => finish(o, Some(outcome)),
        None => push(o),
    }
}

/// Pushes the scene to the window, only when it changed.
fn push(o: &mut Open) {
    let scene = model::scene(&o.shot, &o.session);
    if scene != o.shown {
        apply(&o.view, &scene);
        o.shown = scene;
    }
}

/// Sets every scene property of the window; the scene's physical pixels are the window's units.
pub(super) fn apply(view: &CaptureWindow, scene: &Scene) {
    view.set_hint(SharedString::from(scene.hint.as_str()));
    view.set_dim(scene.dim);
    apply_selection(view, scene.selection, scene.lit);
    apply_size_label(view, scene.size_label.as_ref());
    apply_magnifier(view, scene.magnifier.as_ref());
    apply_swatches(view, &scene.swatches);
}

/// The selection's frame, and its on-screen part at full brightness: a window onto the frozen screen.
fn apply_selection(view: &CaptureWindow, selection: Option<Rect>, lit: Option<Rect>) {
    let Some(r) = selection else {
        view.set_sel_visible(false);
        view.set_lit_visible(false);
        return;
    };
    view.set_sel_visible(true);
    view.set_sel_x(r.x);
    view.set_sel_y(r.y);
    view.set_sel_w(r.width);
    view.set_sel_h(r.height);
    let Some(l) = lit else {
        view.set_lit_visible(false);
        return;
    };
    view.set_lit_visible(true);
    view.set_lit_x(l.x);
    view.set_lit_y(l.y);
    view.set_lit_w(l.width);
    view.set_lit_h(l.height);
}

/// The size label below the selection.
fn apply_size_label(view: &CaptureWindow, label: Option<&model::Label>) {
    let Some(label) = label else {
        view.set_size_visible(false);
        return;
    };
    view.set_size_visible(true);
    view.set_size_text(SharedString::from(label.text.as_str()));
    view.set_size_x(label.at.0);
    view.set_size_y(label.at.1);
}

/// The magnifier, its cell frame and the hex label of a colour pick.
fn apply_magnifier(view: &CaptureWindow, magnifier: Option<&Magnifier>) {
    let Some(m) = magnifier else {
        view.set_mag_visible(false);
        view.set_hex_visible(false);
        return;
    };
    view.set_mag_visible(true);
    view.set_mag_x(m.bounds.x);
    view.set_mag_y(m.bounds.y);
    view.set_mag_size(m.bounds.width);
    view.set_mag_src_x(m.sample.0);
    view.set_mag_src_y(m.sample.1);
    view.set_mag_src_side(m.side);
    view.set_cell_x(m.cell.x);
    view.set_cell_y(m.cell.y);
    view.set_cell_size(m.cell.width);
    match &m.hex {
        Some(hex) => {
            view.set_hex_visible(true);
            view.set_hex_text(SharedString::from(hex.text.as_str()));
            view.set_hex_x(hex.at.0);
            view.set_hex_y(hex.at.1);
        }
        None => view.set_hex_visible(false),
    }
}

/// The recent-colour strip.
fn apply_swatches(view: &CaptureWindow, swatches: &[model::Swatch]) {
    let items: Vec<SwatchItem> = swatches
        .iter()
        .map(|s| SwatchItem {
            x: s.bounds.x,
            y: s.bounds.y,
            size: s.bounds.width,
            color: Color::from_rgb_u8(s.rgb[0], s.rgb[1], s.rgb[2]),
        })
        .collect();
    view.set_swatches(ModelRc::new(VecModel::from(items)));
}

/// Finishes the overlay: hides it, frees the capture state, and hands the outcome to the jobs.
fn finish(o: &mut Open, outcome: Option<Outcome>) {
    if o.closed {
        return;
    }
    o.closed = true;
    mark_idle();
    if let Err(e) = o.view.hide() {
        log::error(TAG, &format!("hide: {e}"));
    }
    if let Some(outcome) = outcome {
        complete(&o.shot, outcome);
    }
    log::info(TAG, "overlay closed");
    Timer::single_shot(Duration::ZERO, drop_closed);
}

/// Turns a finished gesture into work on the frozen screen.
fn complete(shot: &Shot, outcome: Outcome) {
    match outcome {
        Outcome::Area(rect) => {
            let Some(bitmap) = shot.frozen.crop(rect) else {
                return;
            };
            match shot.purpose {
                Purpose::Ocr => jobs::ocr(bitmap),
                Purpose::Qr => jobs::qr(bitmap),
                Purpose::Screenshot | Purpose::Color => jobs::screenshot(bitmap),
            }
        }
        Outcome::Color(point) => {
            if let Some(rgb) = shot.frozen.pixel(point.0, point.1) {
                jobs::color(rgb);
            }
        }
        Outcome::Swatch(index) => {
            if let Some(rgb) = shot.swatches.get(index) {
                jobs::color(*rgb);
            }
        }
    }
}

/// Drops the overlay if it is still closed (a later open may have replaced it already).
fn drop_closed() {
    let dropped = OPEN.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_some_and(|o| o.closed) {
            slot.take()
        } else {
            None
        }
    });
    drop(dropped);
}

/// Closes the overlay at process exit.
pub(super) fn close_for_shutdown() {
    act(|o| finish(o, None));
}

/// Runs `f` on the open overlay, unless there is none, it is closed, or a callback is still using it.
fn act(f: impl FnOnce(&mut Open)) {
    let _ = OPEN.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        slot.as_mut().filter(|o| !o.closed).map(f)
    });
}
