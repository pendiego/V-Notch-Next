//! The Linux Slint platform: the notch is a `wlr-layer-shell` overlay surface drawn by Slint's software renderer.
//!
//! winit cannot create layer surfaces, so on Linux this platform replaces it: one [`MinimalSoftwareWindow`] (the
//! notch) is rendered into premultiplied RGBA, copied into an ARGB8888 `wl_shm` buffer and attached to an overlay
//! layer anchored to the top edge of the output. Pointer and keyboard events from the seat become Slint
//! [`WindowEvent`]s. The notch host narrows the input region to the notch ([`set_input_rect`]), so clicks anywhere
//! else reach the windows below, and takes the keyboard only while a page wants it ([`set_keyboard`]).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{
    EventLoopProxy, Key, PointerEventButton, WindowAdapter, WindowEvent, duration_until_next_timer_update,
    update_timers_and_animations,
};
use slint::{EventLoopError, LogicalPosition, LogicalSize, PlatformError, SharedString};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::ping::{Ping, make_ping};
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopHandle};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers};
use smithay_client_toolkit::seat::pointer::cursor_shape::CursorShapeManager;
use smithay_client_toolkit::seat::pointer::{
    BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, PointerEvent, PointerEventKind, PointerHandler,
};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure,
};
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm, registry_handlers,
};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle};

use crate::log;

/// Namespace of the layer surface, for compositor rules (`layerrule … match:namespace vnotch`).
const NAMESPACE: &str = "vnotch";
/// Longest sleep while an animation runs and no frame callback is pending.
const ANIMATION_TICK: Duration = Duration::from_millis(16);
/// Logical pixels one wheel notch scrolls (winit's line height for Slint).
const WHEEL_NOTCH_PX: f64 = 60.0;

thread_local! {
    static CURSOR: Cell<Option<(f64, f64)>> = const { Cell::new(None) };
    static INPUT_RECT: Cell<Option<(i32, i32, i32, i32)>> = const { Cell::new(None) };
    static KEYBOARD: Cell<bool> = const { Cell::new(false) };
}

/// The pointer over the notch surface in logical surface pixels; `None` when it is elsewhere. Call on the Slint
/// thread.
pub(crate) fn cursor() -> Option<(f64, f64)> {
    CURSOR.with(Cell::get)
}

/// Narrows the surface's input region to `(x, y, w, h)` in logical surface pixels. Call on the Slint thread.
pub(crate) fn set_input_rect(rect: (i32, i32, i32, i32)) {
    INPUT_RECT.with(|r| r.set(Some(rect)));
}

/// Takes (`true`) or gives back the keyboard. Call on the Slint thread.
pub(crate) fn set_keyboard(on: bool) {
    KEYBOARD.with(|k| k.set(on));
}

type Job = Box<dyn FnOnce() + Send>;

/// What the event loop proxy shares with the loop.
#[derive(Default)]
struct Inbox {
    jobs: Vec<Job>,
    quit: bool,
}

struct Proxy {
    inbox: Arc<Mutex<Inbox>>,
    ping: Mutex<Ping>,
}

impl Proxy {
    fn wake(&self) {
        self.ping.lock().unwrap_or_else(PoisonError::into_inner).ping();
    }
}

impl EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), EventLoopError> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner).quit = true;
        self.wake();
        Ok(())
    }

    fn invoke_from_event_loop(&self, event: Box<dyn FnOnce() + Send>) -> Result<(), EventLoopError> {
        self.inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .jobs
            .push(event);
        self.wake();
        Ok(())
    }
}

/// The layer-shell platform. Hosts one window: the notch.
pub(crate) struct LayerPlatform {
    window: Rc<RefCell<Option<Rc<MinimalSoftwareWindow>>>>,
    inbox: Arc<Mutex<Inbox>>,
    ping: Ping,
    ping_source: RefCell<Option<smithay_client_toolkit::reexports::calloop::ping::PingSource>>,
}

impl LayerPlatform {
    /// A platform whose loop is not running yet.
    ///
    /// # Errors
    /// Returns why the wakeup channel could not be created.
    pub(crate) fn new() -> Result<Self, String> {
        let (ping, source) = make_ping().map_err(|e| format!("event loop wakeup: {e}"))?;
        Ok(Self {
            window: Rc::new(RefCell::new(None)),
            inbox: Arc::new(Mutex::new(Inbox::default())),
            ping,
            ping_source: RefCell::new(Some(source)),
        })
    }
}

impl slint::platform::Platform for LayerPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let mut slot = self.window.borrow_mut();
        if slot.is_some() {
            return Err(PlatformError::Other(
                "only the notch window is available on this platform".into(),
            ));
        }
        let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        *slot = Some(Rc::clone(&window));
        Ok(window)
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(Proxy {
            inbox: Arc::clone(&self.inbox),
            ping: Mutex::new(self.ping.clone()),
        }))
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        let source = self
            .ping_source
            .borrow_mut()
            .take()
            .ok_or_else(|| PlatformError::Other("the event loop already ran".into()))?;
        run(&self.window, &self.inbox, source).map_err(PlatformError::Other)
    }
}

/// The Wayland side of the loop.
struct State {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    shm: Shm,
    layer_shell: LayerShell,
    cursor_shapes: Option<CursorShapeManager>,
    pool: SlotPool,
    /// The buffer presented last.
    buffer: Option<smithay_client_toolkit::shm::slot::Buffer>,
    layer: Option<LayerSurface>,
    configured: bool,
    frame_pending: bool,
    scale: i32,
    /// Logical size of the layer surface as last requested.
    size: (u32, u32),
    window: Option<Rc<MinimalSoftwareWindow>>,
    pixels: Vec<PremultipliedRgbaColor>,
    pixels_size: (usize, usize),
    pointer: Option<wl_pointer::WlPointer>,
    shape_device: Option<WpCursorShapeDeviceV1>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    modifiers: Modifiers,
    input_rect: Option<(i32, i32, i32, i32)>,
    keyboard_on: bool,
    closed: bool,
}

#[allow(
    clippy::too_many_lines,
    reason = "the loop: jobs, the surface, timers, drawing and the wait stay in one sequence"
)]
fn run(
    window: &Rc<RefCell<Option<Rc<MinimalSoftwareWindow>>>>,
    inbox: &Arc<Mutex<Inbox>>,
    ping_source: smithay_client_toolkit::reexports::calloop::ping::PingSource,
) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("wayland unavailable: {e}"))?;
    let (globals, queue) = registry_queue_init::<State>(&conn).map_err(|e| format!("wayland registry: {e}"))?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<'_, State> =
        EventLoop::try_new().map_err(|e| format!("event loop: {e}"))?;
    let handle: LoopHandle<'_, State> = event_loop.handle();
    WaylandSource::new(conn.clone(), queue)
        .insert(handle.clone())
        .map_err(|e| format!("wayland source: {e}"))?;
    handle
        .insert_source(ping_source, |(), (), _| {})
        .map_err(|e| format!("wakeup source: {e}"))?;
    let compositor = CompositorState::bind(&globals, &qh).map_err(|e| format!("wl_compositor: {e}"))?;
    let layer_shell = LayerShell::bind(&globals, &qh)
        .map_err(|e| format!("the compositor has no wlr-layer-shell: {e}"))?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| format!("wl_shm: {e}"))?;
    let pool = SlotPool::new(1 << 20, &shm).map_err(|e| format!("shm pool: {e}"))?;
    let mut state = State {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        shm,
        layer_shell,
        cursor_shapes: CursorShapeManager::bind(&globals, &qh).ok(),
        pool,
        buffer: None,
        layer: None,
        configured: false,
        frame_pending: false,
        scale: 1,
        size: (0, 0),
        window: None,
        pixels: Vec::new(),
        pixels_size: (0, 0),
        pointer: None,
        shape_device: None,
        keyboard: None,
        modifiers: Modifiers::default(),
        input_rect: None,
        keyboard_on: false,
        closed: false,
    };
    // Outputs and seats arrive with the first roundtrip.
    event_loop
        .dispatch(Some(Duration::from_millis(50)), &mut state)
        .map_err(|e| format!("wayland dispatch: {e}"))?;
    loop {
        let (jobs, quit) = {
            let mut inbox = inbox.lock().unwrap_or_else(PoisonError::into_inner);
            (std::mem::take(&mut inbox.jobs), inbox.quit)
        };
        for job in jobs {
            job();
        }
        if quit || state.closed {
            break;
        }
        if state.window.is_none()
            && let Some(w) = window.borrow().clone()
        {
            state.create_layer(&qh, w);
        }
        update_timers_and_animations();
        state.sync_surface();
        if state.configured && !state.frame_pending {
            state.draw(&qh);
        }
        let animating = state
            .window
            .as_ref()
            .is_some_and(|w| w.window().has_active_animations());
        let timeout = match duration_until_next_timer_update() {
            Some(next) if animating => Some(next.min(ANIMATION_TICK)),
            Some(next) => Some(next),
            None if animating => Some(ANIMATION_TICK),
            None => None,
        };
        event_loop
            .dispatch(timeout, &mut state)
            .map_err(|e| format!("wayland dispatch: {e}"))?;
    }
    Ok(())
}

impl State {
    /// Creates the overlay layer for the notch window; the first configure makes it drawable.
    fn create_layer(&mut self, qh: &QueueHandle<Self>, window: Rc<MinimalSoftwareWindow>) {
        let scale = self
            .outputs
            .outputs()
            .filter_map(|o| self.outputs.info(&o).map(|i| i.scale_factor))
            .max()
            .unwrap_or(1)
            .max(1);
        self.scale = scale;
        #[allow(clippy::cast_precision_loss, reason = "an output scale is a small integer")]
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale as f32 });
        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(qh, surface, Layer::Overlay, Some(NAMESPACE), None);
        layer.set_anchor(Anchor::TOP);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        let (w, h) = logical_size(&window, scale);
        layer.set_size(w.max(1), h.max(1));
        self.size = (w, h);
        layer.wl_surface().set_buffer_scale(scale);
        // An empty input region until the host reports where the notch is.
        if let Ok(region) = Region::new(&self.compositor) {
            layer.wl_surface().set_input_region(Some(region.wl_region()));
        }
        layer.commit();
        self.layer = Some(layer);
        self.window = Some(window);
        log::info("NOTCH", &format!("layer surface created ({w}x{h} @{scale}x)"));
    }

    /// Applies the window size, the input region and the keyboard mode the host asked for.
    fn sync_surface(&mut self) {
        let (Some(layer), Some(window)) = (&self.layer, &self.window) else {
            return;
        };
        let mut dirty = false;
        let size = logical_size(window, self.scale);
        if size != self.size && size.0 > 0 && size.1 > 0 {
            layer.set_size(size.0, size.1);
            self.size = size;
            dirty = true;
        }
        let rect = INPUT_RECT.with(Cell::get);
        if rect != self.input_rect
            && let Some((x, y, w, h)) = rect
            && let Ok(region) = Region::new(&self.compositor)
        {
            region.add(x, y, w, h);
            layer.wl_surface().set_input_region(Some(region.wl_region()));
            self.input_rect = rect;
            dirty = true;
        }
        let keyboard = KEYBOARD.with(Cell::get);
        if keyboard != self.keyboard_on {
            layer.set_keyboard_interactivity(if keyboard {
                KeyboardInteractivity::OnDemand
            } else {
                KeyboardInteractivity::None
            });
            self.keyboard_on = keyboard;
            dirty = true;
        }
        if dirty {
            // Commit the state now: a commit without a new buffer keeps the one presented, and waiting for the next
            // frame would leave the old region or keyboard mode in place while nothing redraws.
            layer.commit();
        }
    }

    /// Renders what changed and presents the whole buffer.
    fn draw(&mut self, qh: &QueueHandle<Self>) {
        let (Some(layer), Some(window)) = (&self.layer, &self.window) else {
            return;
        };
        let physical = window.window().size();
        let (w, h) = (physical.width as usize, physical.height as usize);
        if w == 0 || h == 0 {
            return;
        }
        if self.pixels_size != (w, h) {
            self.pixels = vec![PremultipliedRgbaColor::default(); w * h];
            self.pixels_size = (w, h);
            window.request_redraw();
        }
        let pixels = &mut self.pixels;
        let mut dirty = Vec::new();
        let drawn = window.draw_if_needed(|renderer| {
            let region = renderer.render(pixels, w);
            dirty.extend(region.iter().map(|(p, s)| (p.x, p.y, s.width, s.height)));
        });
        if !drawn {
            return;
        }
        let (wi, hi) = (
            i32::try_from(w).unwrap_or(i32::MAX),
            i32::try_from(h).unwrap_or(i32::MAX),
        );
        // The buffer presented last holds the previous frame: once the compositor released it, only the dirty
        // rectangles change. A busy or missing buffer is replaced and filled whole.
        let reuse = self
            .buffer
            .as_ref()
            .filter(|b| b.height() == hi && b.stride() == wi * 4)
            .is_some_and(|b| b.canvas(&mut self.pool).is_some());
        if !reuse {
            match self.pool.create_buffer(wi, hi, wi * 4, wl_shm::Format::Argb8888) {
                Ok((buffer, _)) => self.buffer = Some(buffer),
                Err(e) => {
                    log::error("NOTCH", &format!("shm buffer: {e}"));
                    return;
                }
            }
            dirty = vec![(0, 0, physical.width, physical.height)];
        }
        let Some(buffer) = &self.buffer else {
            return;
        };
        let Some(canvas) = buffer.canvas(&mut self.pool) else {
            return;
        };

        let surface = layer.wl_surface();
        for &(x, y, rw, rh) in &dirty {
            let (x0, y0) = (usize::try_from(x).unwrap_or(0), usize::try_from(y).unwrap_or(0));
            let x1 = (x0 + rw as usize).min(w);
            let y1 = (y0 + rh as usize).min(h);
            for row in y0..y1 {
                let src = &self.pixels[row * w + x0..row * w + x1];
                let dst = &mut canvas[(row * w + x0) * 4..(row * w + x1) * 4];
                for (d, p) in dst.chunks_exact_mut(4).zip(src) {
                    d.copy_from_slice(&[p.blue, p.green, p.red, p.alpha]);
                }
            }
            #[allow(clippy::cast_possible_wrap, reason = "a dirty rectangle fits in the surface")]
            surface.damage_buffer(x, y, rw as i32, rh as i32);
        }
        surface.set_buffer_scale(self.scale);
        surface.frame(qh, surface.clone());
        if let Err(e) = buffer.attach_to(surface) {
            log::error("NOTCH", &format!("buffer attach: {e}"));
            return;
        }
        layer.commit();
        self.frame_pending = true;
    }

    fn dispatch(&self, event: WindowEvent) {
        if let Some(window) = &self.window {
            window.dispatch_event(event);
        }
    }

    fn set_scale(&mut self, scale: i32) {
        let Some(window) = self.window.clone() else {
            return;
        };
        if scale == self.scale || scale < 1 {
            return;
        }
        let logical = logical_size(&window, self.scale);
        self.scale = scale;
        #[allow(clippy::cast_precision_loss, reason = "an output scale is a small integer")]
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale as f32 });
        #[allow(clippy::cast_precision_loss, reason = "a window size in logical pixels fits in f32")]
        window.set_size(LogicalSize::new(logical.0 as f32, logical.1 as f32));
        window.request_redraw();
        log::info("NOTCH", &format!("scale {scale}x"));
    }
}

/// The window's size in logical pixels at `scale`.
fn logical_size(window: &MinimalSoftwareWindow, scale: i32) -> (u32, u32) {
    let physical = window.window().size();
    let s = u32::try_from(scale.max(1)).unwrap_or(1);
    (physical.width / s, physical.height / s)
}

impl CompositorHandler for State {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, factor: i32) {
        self.set_scale(factor);
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_pending = false;
    }

    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {
    }

    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {
    }
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for State {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        log::info("NOTCH", "layer surface closed by the compositor");
        self.closed = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
        // The notch keeps the size it asked for; the configure only allows the first buffer.
        if !self.configured {
            self.configured = true;
            self.frame_pending = false;
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }
}

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            match self.seats.get_pointer(qh, &seat) {
                Ok(pointer) => {
                    self.shape_device = self
                        .cursor_shapes
                        .as_ref()
                        .map(|m| m.get_shape_device(&pointer, qh));
                    self.pointer = Some(pointer);
                }
                Err(e) => log::error("NOTCH", &format!("pointer unavailable: {e}")),
            }
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            match self.seats.get_keyboard(qh, &seat, None) {
                Ok(keyboard) => self.keyboard = Some(keyboard),
                Err(e) => log::error("NOTCH", &format!("keyboard unavailable: {e}")),
            }
        }
    }

    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Pointer
            && let Some(pointer) = self.pointer.take()
        {
            if let Some(device) = self.shape_device.take() {
                device.destroy();
            }
            pointer.release();
        }
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for State {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for event in events {
            if self.layer.as_ref().is_none_or(|l| l.wl_surface() != &event.surface) {
                continue;
            }
            let (x, y) = event.position;
            #[allow(clippy::cast_possible_truncation, reason = "surface coordinates fit in f32")]
            let position = LogicalPosition::new(x as f32, y as f32);
            match event.kind {
                PointerEventKind::Enter { serial } => {
                    if let Some(device) = &self.shape_device {
                        device.set_shape(serial, Shape::Default);
                    }
                    CURSOR.with(|c| c.set(Some((x, y))));
                    self.dispatch(WindowEvent::PointerMoved { position });
                }
                PointerEventKind::Leave { .. } => {
                    CURSOR.with(|c| c.set(None));
                    self.dispatch(WindowEvent::PointerExited);
                }
                PointerEventKind::Motion { .. } => {
                    CURSOR.with(|c| c.set(Some((x, y))));
                    self.dispatch(WindowEvent::PointerMoved { position });
                }
                PointerEventKind::Press { button, .. } => {
                    self.dispatch(WindowEvent::PointerPressed { position, button: button_of(button) });
                }
                PointerEventKind::Release { button, .. } => {
                    self.dispatch(WindowEvent::PointerReleased { position, button: button_of(button) });
                }
                PointerEventKind::Axis { horizontal, vertical, .. } => {
                    let delta = |a: smithay_client_toolkit::seat::pointer::AxisScroll| {
                        if a.discrete == 0 {
                            -a.absolute
                        } else {
                            -f64::from(a.discrete) * WHEEL_NOTCH_PX
                        }
                    };
                    #[allow(clippy::cast_possible_truncation, reason = "a scroll delta in pixels fits in f32")]
                    self.dispatch(WindowEvent::PointerScrolled {
                        position,
                        delta_x: delta(horizontal) as f32,
                        delta_y: delta(vertical) as f32,
                    });
                }
            }
        }
    }
}

fn button_of(code: u32) -> PointerEventButton {
    match code {
        BTN_LEFT => PointerEventButton::Left,
        BTN_RIGHT => PointerEventButton::Right,
        BTN_MIDDLE => PointerEventButton::Middle,
        _ => PointerEventButton::Other,
    }
}

impl KeyboardHandler for State {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {
        self.update_modifiers_to(Modifiers::default());
    }

    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        if let Some(text) = key_text(&event) {
            self.dispatch(WindowEvent::KeyPressed { text });
        }
    }

    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        if let Some(text) = key_text(&event) {
            self.dispatch(WindowEvent::KeyReleased { text });
        }
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: u32,
    ) {
        self.update_modifiers_to(modifiers);
    }
}

impl State {
    /// Sends Slint a press or release for each modifier that changed.
    fn update_modifiers_to(&mut self, next: Modifiers) {
        let prev = self.modifiers;
        for (was, now, key) in [
            (prev.shift, next.shift, Key::Shift),
            (prev.ctrl, next.ctrl, Key::Control),
            (prev.alt, next.alt, Key::Alt),
            (prev.logo, next.logo, Key::Meta),
        ] {
            if was != now {
                let text: SharedString = key.into();
                self.dispatch(if now {
                    WindowEvent::KeyPressed { text }
                } else {
                    WindowEvent::KeyReleased { text }
                });
            }
        }
        self.modifiers = next;
    }
}

/// The Slint key text of `event`: a named key, else the text it types.
fn key_text(event: &KeyEvent) -> Option<SharedString> {
    let named = match event.keysym {
        Keysym::BackSpace => Some(Key::Backspace),
        Keysym::Delete => Some(Key::Delete),
        Keysym::Return | Keysym::KP_Enter => Some(Key::Return),
        Keysym::Escape => Some(Key::Escape),
        Keysym::Tab => Some(Key::Tab),
        Keysym::ISO_Left_Tab => Some(Key::Backtab),
        Keysym::Left => Some(Key::LeftArrow),
        Keysym::Right => Some(Key::RightArrow),
        Keysym::Up => Some(Key::UpArrow),
        Keysym::Down => Some(Key::DownArrow),
        Keysym::Home => Some(Key::Home),
        Keysym::End => Some(Key::End),
        Keysym::Page_Up => Some(Key::PageUp),
        Keysym::Page_Down => Some(Key::PageDown),
        _ => None,
    };
    if let Some(key) = named {
        return Some(key.into());
    }
    event
        .utf8
        .as_ref()
        .filter(|t| !t.is_empty() && !t.chars().all(char::is_control))
        .map(|t| SharedString::from(t.as_str()))
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(State);
delegate_output!(State);
delegate_shm!(State);
delegate_seat!(State);
delegate_keyboard!(State);
delegate_pointer!(State);
delegate_layer!(State);
delegate_registry!(State);
