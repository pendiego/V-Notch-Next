//! The Camera page on Slint: the preview well, its camera glyph, the live preview with its morph and the "No camera
//! detected" overlay. The capture worker ([`CameraFeed`]) and the morph timeline ([`PreviewMotion`]) are the native
//! page's own; only the drawing moved to `ui/notch/pages/camera.slint`.
//!
//! # How a frame reaches Slint
//!
//! The newest BGRA frame becomes a `slint::Image` from a `SharedPixelBuffer<Rgb8Pixel>` (a swizzle of every pixel,
//! once per new frame; the renderer uploads it as a texture). Slint has no blur, so while the preview morphs the held
//! frame is box-averaged down to at most [`BLUR_WIDTH`] pixels, blurred there and scaled back up by the renderer; at
//! rest the full frame is shown. Cover scaling, zoom and the rounded clip are done by the `.slint` page.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer, Timer, TimerMode};
use vnotch_core::platform::shell_state::NotchView;

use super::{NotchPage, PageCx};
use crate::camera_feed::{CameraFeed, CameraFrame, CameraStatus, CameraView};
use crate::i18n;
use crate::notch_ui::bridge::{FrameRequest, Wake};
use crate::settings_ui::live;
use crate::slint_ui::generated::CameraBridge;
use crate::widgets::camera_motion::{PreviewLook, PreviewMotion};

/// The preview well `(width, height)` in DIPs (480 x 212 at (20, 44) of the 520 x 328 page).
const WELL_DIP: (f32, f32) = (480.0, 212.0);
/// How long the white flash over the well lasts after a capture.
const FLASH_MS: f64 = 120.0;
/// Opacity of the capture flash.
const FLASH_ALPHA: f32 = 0.25;
/// `CameraPreviewBlurRadius`.
const BLUR_RADIUS_DIP: f32 = 16.0;
/// Width of the reduced copy the morph's blur works on.
const BLUR_WIDTH: u32 = 320;
/// Below this standard deviation (in frame pixels) the downscale alone blurs more than asked, so the full frame shows.
const MIN_SIGMA: f32 = 1.0;
/// How often the watchdog checks that a hidden page stopped its camera.
const WATCHDOG: Duration = Duration::from_millis(250);
/// The page is hidden when it was not synced for this long (the shell syncs the visible page every frame).
const HIDDEN_AFTER: Duration = Duration::from_millis(400);

/// What the page last pushed, so unchanged values are not written again.
#[derive(Clone, Copy, PartialEq)]
struct Pushed {
    look: PreviewLook,
    /// The held frame's `seq` and the blur step shown (`None`: the full frame).
    image: Option<(u64, Option<u32>)>,
}

/// The model: capture worker, morph state and the held frame. Shared with the bridge callback and the watchdog.
struct Core {
    feed: CameraFeed,
    motion: PreviewMotion,
    epoch: Instant,
    failures_seen: u64,
    /// The newest frame that reached the screen; kept while the preview is on screen.
    held: Option<Arc<CameraFrame>>,
    pushed: Option<Pushed>,
    last_sync: Option<Instant>,
    /// Ids of the cameras present, listed once per time the page shows; `None` while the listing runs.
    devices: Arc<Mutex<Option<Vec<String>>>>,
    /// The camera the flip button chose; the setting is not changed.
    device_override: Option<String>,
    /// The Camera setting as last seen, to notice a change made in Settings.
    setting_seen: String,
    /// The capture flash ends at this time (`now_ms`).
    flash_until: Option<f64>,
    can_flip_pushed: Option<bool>,
    flash_pushed: f32,
    /// Frames and status come from here instead of the camera (`VNOTCH_CAMERA_FIXTURE`, offscreen snapshots only).
    fixture: Option<CameraView>,
}

impl Core {
    fn now_ms(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64() * 1000.0
    }

    fn view(&self) -> CameraView {
        self.fixture.clone().unwrap_or_else(|| self.feed.view())
    }

    /// Starts or stops the preview when the well is pressed; ignored while the camera opens or a stop animates.
    fn press(&mut self) {
        let now = self.now_ms();
        match self.view().status {
            _ if self.motion.is_stopping() => {}
            CameraStatus::Starting => {}
            CameraStatus::Active => {
                self.motion.begin_stop(now);
                self.feed.request_graceful_stop();
            }
            CameraStatus::Idle | CameraStatus::Failed(_) => {
                self.motion.prime();
                self.feed.request_start(&self.device_id());
            }
        }
    }

    /// The camera to open: the flip button's choice, else the setting (empty: the first camera).
    fn device_id(&self) -> String {
        self.device_override
            .clone()
            .unwrap_or_else(|| live::current().camera_device_id.clone())
    }

    /// The cameras present once the listing finished.
    fn camera_ids(&self) -> Vec<String> {
        self.devices
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_default()
    }

    /// Starts the camera after the active one.
    fn flip(&mut self) {
        let ids = self.camera_ids();
        let Some(next) = next_device(&ids, &self.device_id()).map(str::to_owned) else {
            return;
        };
        if !self.feed.is_running() {
            self.motion.prime();
        }
        self.feed.request_start(&next);
        self.device_override = Some(next);
    }

    /// Saves the newest frame as a screenshot and flashes the well.
    fn capture(&mut self) {
        let Some(frame) = self.view().frame else {
            return;
        };
        let Some(bgra) = packed_bgra(&frame) else {
            return;
        };
        if crate::capture::screenshot_frame(frame.width, frame.height, bgra)
            && !crate::power::battery_now().is_battery_saver
        {
            self.flash_until = Some(self.now_ms() + FLASH_MS);
        }
    }

    /// Lists the cameras on a worker thread, as the Devices settings page does; a failure leaves the list empty.
    fn list_cameras(&self) {
        let slot = Arc::clone(&self.devices);
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let spawned = std::thread::Builder::new()
            .name("camera-list".to_owned())
            .spawn(move || {
                let ids = enumerate_ids();
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(ids);
            });
        if let Err(e) = spawned {
            crate::log::error("CAMERA", &format!("listing thread: {e}"));
            *self.devices.lock().unwrap_or_else(PoisonError::into_inner) = Some(Vec::new());
        }
    }

    /// The page is hidden: the camera stops now, the held frame stays until the page shows again.
    fn leave(&mut self) {
        let was_running = self.feed.is_running();
        self.feed.request_stop();
        if was_running || self.motion.holds_frame() || self.motion.is_stopping() {
            self.motion.detach();
        }
        self.last_sync = None;
    }

    /// Follows the Camera setting: a new choice replaces the flip button's and, while a camera runs, reopens on it.
    fn follow_setting(&mut self) {
        let now = live::current().camera_device_id.clone();
        if setting_changed(&mut self.setting_seen, &now, &mut self.device_override)
            && self.feed.is_running()
        {
            self.feed.request_start(&self.device_id());
        }
    }

    /// Whether a camera or a held frame is alive, i.e. whether hiding the page has something to stop.
    fn busy(&self) -> bool {
        self.feed.is_running() || self.motion.holds_frame() || self.motion.is_stopping()
    }

    /// Reacts to a new capture failure and settles finished animations; returns the look at `now`.
    fn advance(&mut self, view: &CameraView, now: f64) -> PreviewLook {
        if view.failures != self.failures_seen {
            self.failures_seen = view.failures;
            if matches!(view.status, CameraStatus::Failed(_)) {
                self.motion.fail();
            }
        }
        self.motion.tick(now);
        if self.motion.accepts_frames()
            && let Some(frame) = &view.frame
        {
            self.held = Some(Arc::clone(frame));
            self.motion.frame_presented(now);
        }
        if !self.motion.holds_frame() {
            self.held = None;
        }
        self.motion.look(now)
    }
}

/// The Camera page.
pub(crate) struct Camera {
    core: Rc<RefCell<Core>>,
    watchdog: Rc<Timer>,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            core: Rc::new(RefCell::new(Core {
                feed: CameraFeed::start(),
                motion: PreviewMotion::default(),
                epoch: Instant::now(),
                failures_seen: 0,
                held: None,
                pushed: None,
                last_sync: None,
                devices: Arc::new(Mutex::new(Some(Vec::new()))),
                device_override: None,
                setting_seen: live::current().camera_device_id.clone(),
                flash_until: None,
                can_flip_pushed: None,
                flash_pushed: 0.0,
                fixture: None,
            })),
            watchdog: Rc::new(Timer::default()),
        }
    }
}

/// While the camera runs, checks every [`WATCHDOG`] that the page is still being shown. The shell does not tell a
/// page that the notch collapsed, and a collapsed notch is not synced, so a page that stopped being synced stops its
/// camera here (the LED goes off within a quarter second, as `Shell::collapse` did at once). Stops itself when idle.
fn arm_watchdog(core: &Rc<RefCell<Core>>, timer: &Rc<Timer>) {
    let core = Rc::clone(core);
    let me: Weak<Timer> = Rc::downgrade(timer);
    timer.start(TimerMode::Repeated, WATCHDOG, move || {
        let Ok(mut core) = core.try_borrow_mut() else {
            return;
        };
        if core.last_sync.is_some_and(|t| t.elapsed() > HIDDEN_AFTER) {
            core.leave();
        }
        if !core.busy()
            && let Some(timer) = me.upgrade()
        {
            timer.stop();
        }
    });
}

impl NotchPage for Camera {
    fn id(&self) -> &'static str {
        "camera"
    }

    fn view(&self) -> NotchView {
        NotchView::Camera
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        let core = Rc::clone(&self.core);
        let watchdog = Rc::clone(&self.watchdog);
        let frames: FrameRequest = cx.frames.clone();
        cx.ui.global::<CameraBridge<'_>>().on_pressed(move || {
            if let Ok(mut c) = core.try_borrow_mut() {
                c.press();
            }
            arm_watchdog(&core, &watchdog);
            frames.request();
        });
        bind_buttons(&self.core, &self.watchdog, cx);
        if let Ok(mut c) = self.core.try_borrow_mut() {
            c.fixture = fixture_from_env();
            if c.fixture.is_some() {
                prime_fixture(&mut c);
            }
        }
    }

    fn shown(&mut self, cx: &PageCx<'_>, shown: bool) {
        let Ok(mut core) = self.core.try_borrow_mut() else {
            return;
        };
        if shown {
            core.motion.finish_teardown();
            let bridge = cx.ui.global::<CameraBridge<'_>>();
            bridge.set_error_text(i18n::tr("notch.camera.error").into());
            bridge.set_retry_text(i18n::tr("notch.camera.retry").into());
            core.pushed = None;
            core.can_flip_pushed = None;
            core.list_cameras();
        } else {
            core.leave();
        }
    }

    fn sync(&mut self, cx: &PageCx<'_>, _now: Instant) -> Wake {
        let Ok(mut core) = self.core.try_borrow_mut() else {
            return Wake::Idle;
        };
        core.last_sync = Some(Instant::now());
        core.follow_setting();
        // The shell did not call `shown(true)` after a collapse the watchdog already handled.
        core.motion.finish_teardown();
        let view = core.view();
        let now = core.now_ms();
        let look = core.advance(&view, now);
        let blur_dip = if live::current().enable_blur_effects {
            look.blur as f32 * BLUR_RADIUS_DIP
        } else {
            0.0
        };
        let image = core.held.as_ref().map(|f| (f.seq, blur_step(f, blur_dip)));
        let next = Pushed {
            look: PreviewLook {
                // The glyph is drawn only while it is shown at all.
                overlay: if look.overlay_shown {
                    look.overlay
                } else {
                    0.0
                },
                ..look
            },
            image,
        };
        if core.pushed != Some(next) {
            push(&mut core, cx, next, blur_dip);
        }
        push_extras(&mut core, cx, now)
    }
}

/// Records the camera setting `now`; when it differs from the one `seen`, the flip button's choice is dropped
/// so the camera the user just picked in Settings wins. Returns whether it changed.
fn setting_changed(seen: &mut String, now: &str, flipped: &mut Option<String>) -> bool {
    if seen == now {
        return false;
    }
    now.clone_into(seen);
    *flipped = None;
    true
}

/// The id of the camera after `active` in `ids`; an `active` that is not listed counts as the first camera. `None`
/// when there is no other camera to flip to.
fn next_device<'a>(ids: &'a [String], active: &str) -> Option<&'a str> {
    if ids.len() < 2 {
        return None;
    }
    let at = ids.iter().position(|id| id == active).unwrap_or(0);
    ids.get((at + 1) % ids.len()).map(String::as_str)
}

/// The ids of the cameras present; empty when they cannot be listed.
#[cfg(windows)]
fn enumerate_ids() -> Vec<String> {
    match vnotch_rust::sys::webcam::devices::enumerate_color_devices() {
        Ok(devices) => devices.into_iter().map(|d| d.id).collect(),
        Err(e) => {
            crate::log::error("CAMERA", &format!("listing failed: {e}"));
            Vec::new()
        }
    }
}

/// No webcam backend on this platform.
#[cfg(not(windows))]
fn enumerate_ids() -> Vec<String> {
    Vec::new()
}

/// The frame's pixels as tightly packed rows (`width * 4` bytes each); `None` for a malformed frame.
fn packed_bgra(frame: &CameraFrame) -> Option<Vec<u8>> {
    let (w, h, stride) = (
        frame.width as usize * 4,
        frame.height as usize,
        frame.stride as usize,
    );
    if w == 0 || h == 0 || stride < w || frame.bgra.len() < stride.checked_mul(h)? {
        return None;
    }
    Some(
        frame
            .bgra
            .chunks(stride)
            .take(h)
            .flat_map(|row| &row[..w])
            .copied()
            .collect(),
    )
}

/// Wires the capture and flip buttons.
fn bind_buttons(core: &Rc<RefCell<Core>>, watchdog: &Rc<Timer>, cx: &PageCx<'_>) {
    let (core_c, frames) = (Rc::clone(core), cx.frames.clone());
    let bridge = cx.ui.global::<CameraBridge<'_>>();
    bridge.on_capture(move || {
        if let Ok(mut c) = core_c.try_borrow_mut() {
            c.capture();
        }
        frames.request();
    });
    let (core, watchdog, frames) = (Rc::clone(core), Rc::clone(watchdog), cx.frames.clone());
    bridge.on_flip(move || {
        if let Ok(mut c) = core.try_borrow_mut() {
            c.flip();
        }
        arm_watchdog(&core, &watchdog);
        frames.request();
    });
}

/// Pushes the capture flash and the flip button; returns when the page wants its next tick.
fn push_extras(core: &mut Core, cx: &PageCx<'_>, now: f64) -> Wake {
    let flashing = core.flash_until.is_some_and(|t| t > now);
    if !flashing {
        core.flash_until = None;
    }
    let flash = if flashing { FLASH_ALPHA } else { 0.0 };
    if core.flash_pushed.to_bits() != flash.to_bits() {
        core.flash_pushed = flash;
        cx.ui.global::<CameraBridge<'_>>().set_flash(flash);
    }
    let listing = core
        .devices
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_none();
    let can_flip = core.camera_ids().len() >= 2;
    if core.can_flip_pushed != Some(can_flip) {
        core.can_flip_pushed = Some(can_flip);
        cx.ui.global::<CameraBridge<'_>>().set_can_flip(can_flip);
    }
    if listing {
        Wake::After(Duration::from_millis(200))
    } else if core.feed.is_running() && core.fixture.is_none()
        || core.motion.is_animating()
        || flashing
    {
        Wake::Frame
    } else {
        Wake::Idle
    }
}

/// Writes `next` to the bridge; the image is rebuilt only when the frame or the blur step changed.
fn push(core: &mut Core, cx: &PageCx<'_>, next: Pushed, blur_dip: f32) {
    let bridge = cx.ui.global::<CameraBridge<'_>>();
    if core.pushed.map(|p| p.image) != Some(next.image) {
        bridge.set_preview(match (&core.held, next.image) {
            (Some(frame), Some((_, step))) => frame_image(frame, step.map(|_| blur_dip)),
            _ => Image::default(),
        });
    }
    bridge.set_preview_opacity(next.look.opacity as f32);
    bridge.set_zoom(next.look.zoom as f32);
    bridge.set_overlay(next.look.overlay as f32);
    bridge.set_error(next.look.error);
    core.pushed = Some(next);
}

/// The blur step of a held frame at `blur_dip`: `None` shows the full frame; otherwise the blur in tenths of a DIP,
/// so the reduced copy is rebuilt only when the blur visibly changed.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a blur of 0..16 DIPs in tenths is a small positive integer"
)]
fn blur_step(frame: &CameraFrame, blur_dip: f32) -> Option<u32> {
    (sigma_frame(frame, blur_dip) >= MIN_SIGMA).then(|| (blur_dip * 10.0).round() as u32)
}

/// The Gaussian standard deviation of `blur_dip` in frame pixels (`CameraPreviewBlurRadius / 3`, cover-scaled).
fn sigma_frame(frame: &CameraFrame, blur_dip: f32) -> f32 {
    let cover =
        (WELL_DIP.0 / frame.width.max(1) as f32).max(WELL_DIP.1 / frame.height.max(1) as f32);
    blur_dip / 3.0 / cover
}

/// The frame as a Slint image: full size, or box-averaged down and blurred when `blur_dip` is given.
fn frame_image(frame: &CameraFrame, blur_dip: Option<f32>) -> Image {
    let buffer = match blur_dip {
        None => rgb_full(frame),
        Some(dip) => rgb_blurred(frame, sigma_frame(frame, dip)),
    };
    buffer.map_or_else(Image::default, Image::from_rgb8)
}

/// Swizzles the whole BGRA frame to RGB.
fn rgb_full(frame: &CameraFrame) -> Option<SharedPixelBuffer<Rgb8Pixel>> {
    let (w, h, stride) = (
        frame.width as usize,
        frame.height as usize,
        frame.stride as usize,
    );
    if w == 0 || h == 0 || frame.bgra.len() < stride.checked_mul(h)? || stride < w * 4 {
        return None;
    }
    let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(frame.width, frame.height);
    for (dst, src) in buffer
        .make_mut_slice()
        .chunks_exact_mut(w)
        .zip(frame.bgra.chunks_exact(stride))
    {
        for (d, s) in dst.iter_mut().zip(src.as_chunks::<4>().0) {
            *d = Rgb8Pixel::new(s[2], s[1], s[0]);
        }
    }
    Some(buffer)
}

/// The frame averaged down to at most [`BLUR_WIDTH`] pixels wide and blurred with `sigma` (in frame pixels).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "pixel coordinates and sizes of a camera frame fit f32 and usize"
)]
fn rgb_blurred(frame: &CameraFrame, sigma: f32) -> Option<SharedPixelBuffer<Rgb8Pixel>> {
    let (fw, fh, stride) = (
        frame.width as usize,
        frame.height as usize,
        frame.stride as usize,
    );
    if fw == 0 || fh == 0 || frame.bgra.len() < stride.checked_mul(fh)? || stride < fw * 4 {
        return None;
    }
    let sw = fw.min(BLUR_WIDTH as usize);
    let sh = (fh * sw / fw).max(1);
    let mut small = reduce(frame, (sw, sh));
    let radius = box_radius(sigma * sw as f32 / fw as f32);
    for _ in 0..3 {
        box_pass(&mut small, (sw, sh), radius, true);
        box_pass(&mut small, (sw, sh), radius, false);
    }
    let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(sw as u32, sh as u32);
    for (d, s) in buffer.make_mut_slice().iter_mut().zip(&small) {
        let byte = |c: f32| c.round().clamp(0.0, 255.0) as u8;
        *d = Rgb8Pixel::new(byte(s[0]), byte(s[1]), byte(s[2]));
    }
    Some(buffer)
}

/// `frame` (checked by the caller) averaged into a `size` grid of RGB, 3 x 3 samples per cell.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "pixel coordinates of a camera frame fit f32 and usize"
)]
fn reduce(frame: &CameraFrame, (sw, sh): (usize, usize)) -> Vec<[f32; 3]> {
    let (fw, fh, stride) = (
        frame.width as usize,
        frame.height as usize,
        frame.stride as usize,
    );
    let (kx, ky) = (fw as f32 / sw as f32, fh as f32 / sh as f32);
    let mut small = vec![[0.0_f32; 3]; sw * sh];
    for (i, px) in small.iter_mut().enumerate() {
        let (x0, y0) = ((i % sw) as f32 * kx, (i / sw) as f32 * ky);
        for sy in 0..3 {
            for sx in 0..3 {
                let x = ((x0 + kx * (sx as f32 + 0.5) / 3.0) as usize).min(fw - 1);
                let y = ((y0 + ky * (sy as f32 + 0.5) / 3.0) as usize).min(fh - 1);
                let p = y * stride + x * 4;
                px[0] += f32::from(frame.bgra[p + 2]);
                px[1] += f32::from(frame.bgra[p + 1]);
                px[2] += f32::from(frame.bgra[p]);
            }
        }
        for c in px.iter_mut() {
            *c /= 9.0;
        }
    }
    small
}

/// Radius of the box that, applied three times, approximates a Gaussian of standard deviation `sigma`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a small positive radius"
)]
fn box_radius(sigma: f32) -> usize {
    let width = (4.0 * sigma * sigma + 1.0).sqrt();
    ((width - 1.0) / 2.0).round().max(0.0) as usize
}

/// One box-blur pass of `radius` along a row (`horizontal`) or column, clamping at the edges.
fn box_pass(px: &mut [[f32; 3]], (w, h): (usize, usize), radius: usize, horizontal: bool) {
    if radius == 0 {
        return;
    }
    let (lines, len, step, line_step) = if horizontal {
        (h, w, 1, w)
    } else {
        (w, h, w, 1)
    };
    let window = (2 * radius + 1) as f32;
    let mut line = vec![[0.0_f32; 3]; len];
    for l in 0..lines {
        let at = |i: usize| l * line_step + i * step;
        for (i, out) in line.iter_mut().enumerate() {
            *out = px[at(i)];
        }
        let sample = |i: isize| line[i.clamp(0, len as isize - 1) as usize];
        let mut sum = [0.0_f32; 3];
        for k in -(radius as isize)..=(radius as isize) {
            let s = sample(k);
            for c in 0..3 {
                sum[c] += s[c];
            }
        }
        for i in 0..len {
            px[at(i)] = [sum[0] / window, sum[1] / window, sum[2] / window];
            let (add, sub) = (
                sample(i as isize + radius as isize + 1),
                sample(i as isize - radius as isize),
            );
            for c in 0..3 {
                sum[c] += add[c] - sub[c];
            }
        }
    }
}

/// `VNOTCH_CAMERA_FIXTURE=live|morph|error`: a synthetic frame or failure for offscreen snapshots.
fn fixture_from_env() -> Option<CameraView> {
    let kind = std::env::var("VNOTCH_CAMERA_FIXTURE").ok()?;
    match kind.as_str() {
        "live" | "morph" => Some(CameraView {
            status: CameraStatus::Active,
            frame: Some(Arc::new(fixture_frame())),
            failures: 0,
        }),
        "error" => Some(CameraView {
            status: CameraStatus::Failed("fixture".to_owned()),
            frame: None,
            failures: 1,
        }),
        _ => None,
    }
}

/// Puts the motion in the state the fixture shows: live, mid-morph or failed.
fn prime_fixture(core: &mut Core) {
    let live = std::env::var("VNOTCH_CAMERA_FIXTURE").is_ok_and(|v| v == "live");
    core.motion.prime();
    let now = core.now_ms();
    core.motion
        .frame_presented(if live { now - 10_000.0 } else { now - 90.0 });
}

/// A 640 x 360 gradient with a bright disc, so cover scaling, zoom and blur are visible.
fn fixture_frame() -> CameraFrame {
    let (width, height) = (640_u32, 360_u32);
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (x as f32 - 400.0, y as f32 - 150.0);
            let disc = dx * dx + dy * dy < 70.0 * 70.0;
            let (r, g, b) = if disc {
                (250, 220, 90)
            } else {
                ((x * 255 / width) as u8, 90, (y * 255 / height) as u8)
            };
            bgra.extend_from_slice(&[b, g, r, 255]);
        }
    }
    CameraFrame {
        width,
        height,
        stride: width * 4,
        bgra,
        seq: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32, bgr: [u8; 3]) -> CameraFrame {
        let bgra = (0..width * height)
            .flat_map(|_| [bgr[0], bgr[1], bgr[2], 255])
            .collect();
        CameraFrame {
            width,
            height,
            stride: width * 4,
            bgra,
            seq: 1,
        }
    }

    #[test]
    fn a_changed_camera_setting_drops_the_flip_choice_once() {
        let mut seen = String::new();
        let mut flipped = Some("b".to_owned());
        assert!(!setting_changed(&mut seen, "", &mut flipped), "unchanged keeps the flip");
        assert_eq!(flipped.as_deref(), Some("b"));
        assert!(setting_changed(&mut seen, "c", &mut flipped));
        assert_eq!(flipped, None);
        flipped = Some("a".to_owned());
        assert!(!setting_changed(&mut seen, "c", &mut flipped));
        assert_eq!(flipped.as_deref(), Some("a"));
    }

    #[test]
    fn flipping_goes_to_the_next_camera_and_wraps() {
        let ids: Vec<String> = ["a", "b", "c"].map(str::to_owned).into();
        assert_eq!(next_device(&ids, "c"), Some("a"));
        assert_eq!(next_device(&ids, "a"), Some("b"));
        assert_eq!(
            next_device(&ids, ""),
            Some("b"),
            "the first camera is the default"
        );
        assert_eq!(next_device(&ids[..1], "a"), None);
    }

    #[test]
    fn a_padded_frame_is_packed_row_by_row() {
        let mut f = frame(2, 2, [1, 2, 3]);
        f.stride = 12;
        f.bgra = vec![
            1, 1, 1, 1, 2, 2, 2, 2, 9, 9, 9, 9, 3, 3, 3, 3, 4, 4, 4, 4, 9, 9, 9, 9,
        ];
        assert_eq!(
            packed_bgra(&f),
            Some(vec![1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4])
        );
        f.bgra.truncate(10);
        assert_eq!(packed_bgra(&f), None);
    }

    #[test]
    fn the_full_frame_swaps_blue_and_red() {
        let image = rgb_full(&frame(4, 2, [10, 20, 30])).map(|b| b.as_bytes()[..3].to_vec());
        assert_eq!(image, Some(vec![30, 20, 10]));
    }

    #[test]
    fn a_short_buffer_gives_no_image() {
        let mut f = frame(4, 2, [0, 0, 0]);
        f.bgra.truncate(8);
        assert!(rgb_full(&f).is_none() && rgb_blurred(&f, 3.0).is_none());
    }

    #[test]
    fn blurring_keeps_a_flat_frame_and_reduces_its_size() {
        let buffer = rgb_blurred(&frame(1280, 720, [10, 20, 30]), 14.0);
        let (w, h, bytes) = buffer.map_or_else(Default::default, |b| {
            (b.width(), b.height(), b.as_bytes().to_vec())
        });
        assert_eq!((w, h), (BLUR_WIDTH, 180));
        assert!(bytes.as_chunks::<3>().0.iter().all(|p| *p == [30, 20, 10]));
    }

    #[test]
    fn blurring_spreads_an_edge() {
        let mut f = frame(320, 180, [0, 0, 0]);
        for (i, byte) in f.bgra.iter_mut().enumerate() {
            if (i / 4) % 320 >= 160 {
                *byte = 255;
            }
        }
        let bytes = rgb_blurred(&f, 3.0).map_or_else(Vec::new, |b| b.as_bytes().to_vec());
        let at = |x: usize| bytes[90 * 320 * 3 + x * 3];
        assert!(at(5) == 0 && at(315) == 255);
        assert!(at(159) > 10 && at(160) < 245, "the edge is soft");
    }

    #[test]
    fn the_blur_ramps_with_the_sigma_and_vanishes_at_rest() {
        let f = frame(1280, 720, [0, 0, 0]);
        assert_eq!(blur_step(&f, 0.0), None);
        assert_eq!(blur_step(&f, 0.3), None, "too small for the reduced copy");
        assert_eq!(blur_step(&f, 16.0), Some(160));
        assert_eq!(box_radius(0.4), 0);
        assert!(box_radius(3.0) >= 2);
    }
}
