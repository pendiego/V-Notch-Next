//! Throwaway window that measures GPUI against the notch's limits (`docs/plans/gpui-gate-report.md`).
//!
//! `--gpui-probe` opens it beside the Slint notch; a click toggles it. `--gpui-probe-warm` first opens and closes it
//! five times, `--gpui-probe-bench` toggles it every 1.5 s, `--gpui-probe-open` leaves it open and
//! `--gpui-probe-invisible` excludes it from captures.

use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, DevicePixels, DynamicTexture, MouseButton, PathBuilder, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, canvas, div,
    linear_color_stop, linear_gradient, point, px, rgb, rgba, size,
};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{DeleteObject, SetWindowRgn};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetWindowLongPtrW, HWND_TOPMOST, MA_NOACTIVATE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    WDA_EXCLUDEFROMCAPTURE, WM_MOUSEACTIVATE, WM_NCACTIVATE, WS_CAPTION,
};

use crate::notch_ui::geometry::{self, Flares, Region};
use crate::notch_ui::host::{apply_styles, summary, union_region};
use crate::pathdata::{self, Seg};
use crate::runtime::{Metrics, Runtime};
use crate::{icon_data, log};

const WINDOW: (f64, f64) = (654.0, 386.0);
const PAGE: (f64, f64) = (620.0, 378.0);
const PILL: (f64, f64) = (200.0, 32.0);
const TOP_DIP: f64 = 60.0;
const SUBCLASS_ID: usize = 0x4750_5542;
const TEXTURE: (i32, i32) = (620, 378);
const METRICS: Metrics = Metrics {
    width: PILL.0,
    height: PILL.1,
    radius: 14.0,
    expanded_radius: 34.0,
    hover_margin: 0,
    speed: 2.0,
    island: false,
    glass: false,
};

/// Opens the probe when `args` ask for it.
pub(crate) fn open(args: &[String]) {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let (warm, bench) = (has("--gpui-probe-warm"), has("--gpui-probe-bench"));
    let (hold, invisible) = (has("--gpui-probe-open"), has("--gpui-probe-invisible"));
    if !(has("--gpui-probe") || warm || bench || hold || invisible) {
        return;
    }
    if let Err(e) = super::runtime::start() {
        log::error("GPUI-PROBE", &format!("gpui runtime unavailable: {e}"));
        return;
    }
    super::runtime::post(move |cx| show(cx, (warm, bench, hold), invisible));
}

fn show(cx: &mut App, (warm, bench, hold): (bool, bool, bool), invisible: bool) {
    let (monitor, dpi) = crate::notch::primary_monitor();
    let scale = f64::from(dpi) / 96.0;
    let (w, h) = (to_px(WINDOW.0 * scale), to_px(WINDOW.1 * scale));
    let left = monitor.left + (monitor.right - monitor.left - w) / 2;
    let top = monitor.top + to_px(TOP_DIP * scale);
    let dip = |v: i32| px((f64::from(v) / scale) as f32);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(dip(left), dip(top)),
            size(px(WINDOW.0 as f32), px(WINDOW.1 as f32)),
        ))),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        inactive_frame_interval: None,
        window_background: WindowBackgroundAppearance::Transparent,
        ..WindowOptions::default()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        let hwnd = HasWindowHandle::window_handle(window).ok().and_then(|h| match h.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        });
        cx.new(|_| Probe::new(hwnd.unwrap_or(0) as HWND))
    });
    cx.spawn(async move |cx| {
        let (window, view) = match opened.await {
            Ok(opened) => opened,
            Err(e) => {
                log::error("GPUI-PROBE", &format!("window: {e}"));
                return;
            }
        };
        // Win32 calls send messages back into GPUI, so they run while the app is not borrowed.
        let hwnd = cx.update(|cx| view.read(cx).hwnd);
        native_setup(hwnd, (left, top, w, h), invisible);
        let toggle = |cx: &mut gpui_kit::AsyncApp| {
            let _ = window.update(cx, |_, window, cx| view.update(cx, |v, cx| v.toggle(window, cx)));
        };
        let timer = cx.background_executor().clone();
        if warm {
            timer.timer(Duration::from_secs(2)).await;
            for _ in 0..10 {
                toggle(cx);
                timer.timer(Duration::from_millis(1500)).await;
            }
            log::info("GPUI-PROBE", "warm: 5 openings done");
        }
        if hold {
            toggle(cx);
        }
        if bench {
            let mut since = Instant::now();
            loop {
                timer.timer(Duration::from_millis(1500)).await;
                toggle(cx);
                if since.elapsed() >= Duration::from_secs(5) {
                    let wall = since.elapsed().as_secs_f64();
                    let text = cx.update(|cx| view.update(cx, |v, _| summary(&mut v.gaps_ms, wall)));
                    log::info("GPUI-PROBE", &format!("tween-gaps {text}"));
                    since = Instant::now();
                }
            }
        }
    })
    .detach();
}

fn to_px(v: f64) -> i32 {
    v.round() as i32
}

/// Removes the caption GPUI always adds, adds the notch's no-activate behaviour and shows the window.
fn native_setup(hwnd: HWND, (left, top, w, h): (i32, i32, i32, i32), invisible: bool) {
    // SAFETY: `hwnd` is the live probe window and this is its UI thread.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) & !(WS_CAPTION as isize);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        apply_styles(hwnd);
        SetWindowPos(hwnd, HWND_TOPMOST, left, top, w, h, SWP_NOACTIVATE | SWP_FRAMECHANGED);
        SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0);
        if invisible && SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
            log::error("GPUI-PROBE", "SetWindowDisplayAffinity failed");
        }
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    log::info("GPUI-PROBE", &format!("window hwnd={} at {left},{top} {w}x{h}", hwnd as isize));
}

/// # Safety
/// Called by Win32 on the window's UI thread with the arguments of a message for `hwnd`.
unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        // SAFETY: the default handling with its documented "do not repaint" value.
        WM_NCACTIVATE => unsafe { DefSubclassProc(hwnd, msg, wp, -1) },
        // SAFETY: forwarded caller contract.
        _ => unsafe { DefSubclassProc(hwnd, msg, wp, lp) },
    }
}

struct Probe {
    hwnd: HWND,
    runtime: Runtime,
    region: Option<Region>,
    texture: Option<DynamicTexture>,
    pixels: Vec<u8>,
    /// Whether the 30 fps texture task runs.
    streaming: bool,
    last_frame: Option<Instant>,
    gaps_ms: Vec<f64>,
}

impl Probe {
    fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            runtime: Runtime::new(&METRICS, PAGE),
            region: None,
            texture: None,
            pixels: vec![0x40; (TEXTURE.0 * TEXTURE.1 * 4) as usize],
            streaming: false,
            last_frame: None,
            gaps_ms: Vec::new(),
        }
    }

    fn toggle(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let expanded = !self.runtime.is_expanded();
        self.runtime.set_expanded(expanded, &METRICS);
        if expanded && !self.streaming {
            self.streaming = true;
            self.stream(window, cx);
        }
        cx.notify();
    }

    /// Uploads the whole texture 30 times a second while the probe is open, as the glass backdrop does.
    fn stream(&self, window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(33)).await;
                let more = this.update_in(cx, |v, window, _| {
                    v.upload(window);
                    v.streaming = v.runtime.is_expanded() || v.runtime.animating();
                    v.streaming
                });
                if !more.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    fn upload(&mut self, window: &mut Window) {
        let shade = (self.runtime.now_ms() / 33.0) as u8;
        for (i, p) in self.pixels.chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(&[(i / 620) as u8 ^ shade, (i % 620) as u8, 0x50, 0xFF]);
        }
        let area = size(DevicePixels(TEXTURE.0), DevicePixels(TEXTURE.1));
        let stride = (TEXTURE.0 * 4) as u32;
        let result = match self.texture {
            Some(texture) => {
                let bounds = Bounds::new(point(DevicePixels(0), DevicePixels(0)), area);
                window.update_dynamic_texture(texture, bounds, &self.pixels, stride)
            }
            None => window
                .create_dynamic_texture(area, &self.pixels, stride)
                .map(|texture| self.texture = Some(texture)),
        };
        if let Err(e) = result {
            log::error("GPUI-PROBE", &format!("texture: {e}"));
        }
    }

    /// Hands the window its new region from a task: `SetWindowRgn` sends messages back into GPUI.
    fn sync_region(&mut self, region: Region, cx: &Context<'_, Self>) {
        if self.region == Some(region) {
            return;
        }
        self.region = Some(region);
        let hwnd = self.hwnd;
        cx.spawn(async move |_, _| {
            // SAFETY: the region is handed to the live window, which then owns it, or deleted on failure.
            unsafe {
                let combined = union_region(&region);
                if SetWindowRgn(hwnd, combined, 0) == 0 {
                    DeleteObject(combined);
                }
            }
        })
        .detach();
    }

    fn note_frame(&mut self, animating: bool) {
        let now = Instant::now();
        let last = self.last_frame.take();
        if animating {
            if let Some(last) = last {
                self.gaps_ms.push((now - last).as_secs_f64() * 1000.0);
            }
            self.last_frame = Some(now);
        }
    }
}

impl Render for Probe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let animating = self.runtime.animating();
        self.note_frame(animating);
        if animating {
            window.request_animation_frame();
        }
        let outline = self.runtime.outline(&METRICS);
        let rect = geometry::notch_rect(WINDOW.0, &outline, 0.0);
        let scale = f64::from(window.scale_factor());
        let region = geometry::region((to_px(WINDOW.0 * scale), scale), &rect, Flares::None);
        self.sync_region(region, cx);
        let open = outline.content_alpha;
        let mut body = div()
            .id("probe")
            .absolute()
            .left(px(rect.x as f32))
            .top(px(rect.y as f32))
            .w(px(rect.w as f32))
            .h(px(rect.h as f32))
            .rounded_b(px(rect.radius as f32))
            .overflow_hidden()
            .bg(rgb(0x0000_0000))
            .on_mouse_down(MouseButton::Left, cx.listener(|v, _, window, cx| v.toggle(window, cx)));
        if open > 0.0 {
            body = body.child(div().absolute().size_full().opacity(open).child(page(self.texture)));
        }
        if open < 1.0 {
            body = body.child(pill().opacity(1.0 - open));
        }
        div().size_full().font_family("Segoe UI").text_color(rgb(0x00FF_FFFF)).child(body)
    }
}

/// The folded pill: five icons, the clock and five bars.
fn pill() -> gpui_kit::Div {
    let icons = [
        icon_data::HOME,
        icon_data::NOTES,
        icon_data::CLIPBOARD,
        icon_data::TIMER,
        icon_data::AUDIO,
    ];
    div()
        .absolute()
        .w_full()
        .h(px(PILL.1 as f32))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .children(icons.map(|data| icon(data, 13.0)))
        .child(div().text_size(px(12.0)).child(clock()))
        .children([6.0, 12.0, 9.0, 14.0, 7.0].map(|h| {
            div().w(px(3.0)).h(px(h)).rounded(px(1.5)).bg(rgb(0x0030_D158))
        }))
}

fn clock() -> String {
    jiff::Zoned::now().strftime("%H:%M").to_string()
}

/// The open page: the streamed texture under twelve gradient cards and thirty lines of text.
fn page(texture: Option<DynamicTexture>) -> AnyElement {
    let cards = (0..12u16).map(|i| {
        let (col, row) = (f32::from(i % 4), f32::from(i / 4));
        div()
            .absolute()
            .left(px(16.0 + col * 148.0))
            .top(px(44.0 + row * 60.0))
            .w(px(140.0))
            .h(px(52.0))
            .rounded(px(12.0))
            .overflow_hidden()
            .border_1()
            .border_color(rgba(0xFFFF_FF20))
            .bg(linear_gradient(
                180.0,
                linear_color_stop(rgba(0xFFFF_FF30), 0.0),
                linear_color_stop(rgba(0xFFFF_FF08), 1.0),
            ))
    });
    let lines = (0..30u16).map(|i| {
        let (col, row) = (f32::from(i % 3), f32::from(i / 3));
        div()
            .absolute()
            .left(px(16.0 + col * 200.0))
            .top(px(228.0 + row * 14.0))
            .text_size(px(10.0))
            .child(format!("Linha {i}: ação, pêssego, maçã"))
    });
    div()
        .size_full()
        .children(texture.map(|texture| {
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let _ = window.paint_dynamic_texture(bounds, texture);
                },
            )
            .absolute()
            .size_full()
        }))
        .children(cards)
        .children(lines)
        .into_any_element()
}

/// One 256-unit icon drawn as a path.
fn icon(data: &'static str, side: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let Some(path) = pathdata::parse(data) else {
                return;
            };
            let k = side / 256.0;
            let at = |x: f32, y: f32| bounds.origin + point(px(x * k), px(y * k));
            let mut builder = PathBuilder::fill();
            for seg in &path.segs {
                match *seg {
                    Seg::Move(x, y) => builder.move_to(at(x, y)),
                    Seg::Line(x, y) => builder.line_to(at(x, y)),
                    Seg::Cubic(a, b, to) => {
                        builder.cubic_bezier_to(at(to[0], to[1]), at(a[0], a[1]), at(b[0], b[1]));
                    }
                    Seg::Arc(arc) => builder.arc_to(
                        point(px(arc.rx * k), px(arc.ry * k)),
                        px(arc.rotation),
                        arc.large,
                        arc.sweep,
                        at(arc.to[0], arc.to[1]),
                    ),
                    Seg::Close => builder.close(),
                }
            }
            if let Ok(path) = builder.build() {
                window.paint_path(path, rgb(0x00FF_FFFF));
            }
        },
    )
    .w(px(side))
    .h(px(side))
}
