//! The Camera page: the preview well with its camera glyph, the live preview with its morph, and the
//! "No camera detected" overlay.
//!
//! Layout and timing follow the C# `CameraContent` XAML and `MainWindow.Camera`. Frames are uploaded once
//! each into one reused GPU bitmap; the preview is clipped to the well's rounded corners, zoomed around
//! its centre and blurred with a Gaussian blur while it morphs.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::Matrix3x2;
use std::cell::{Cell, RefCell};
#[cfg(windows)]
use std::mem::ManuallyDrop;
use std::time::Duration;

#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_COMPOSITE_MODE_SOURCE_OVER,
    D2D1_PIXEL_FORMAT,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_OPTIONS_NONE,
    D2D1_BITMAP_PROPERTIES1, D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED,
    D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_PROPERTY_TYPE_ENUM, D2D1_PROPERTY_TYPE_FLOAT, D2D1_ROUNDED_RECT, ID2D1Bitmap1,
    ID2D1Device, ID2D1Effect, ID2D1Geometry, ID2D1Image,
};
#[cfg(windows)]
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
#[cfg(windows)]
use windows::core::{Interface, Result};
#[cfg(windows)]
use windows_numerics::Matrix3x2;

use super::camera_motion::PreviewMotion;
#[cfg(windows)]
use super::camera_motion::PreviewLook;
#[cfg(windows)]
use super::shell::{NotchSpace, text};
use crate::camera_feed::CameraFeed;
#[cfg(windows)]
use crate::camera_feed::{CameraFrame, CameraStatus, CameraView};
use crate::draw::Color;
#[cfg(windows)]
use crate::draw::{Anchor, TextOptions};
#[cfg(windows)]
use crate::draw::DrawCx;
#[cfg(windows)]
use crate::i18n;
#[cfg(windows)]
use crate::icons::Viewbox;
use crate::log;
use crate::theme;
use crate::ticks::now_ticks;

/// `CameraSection` background.
const WELL: Color = theme::CARD;
/// The camera glyph (`Fill="#555555"`).
const GLYPH: Color = Color(0x55, 0x55, 0x55, 255);
/// `CameraErrorOverlay` background.
const ERROR_SHADE: Color = Color(0, 0, 0, 0x60);
/// `UiPalette.IconBrush`, the warning sign's stroke.
const WARNING_INK: Color = Color(255, 255, 255, 0x73);
/// `CameraRetryText` foreground.
const RETRY_INK: Color = Color(255, 255, 255, 0x99);

/// The 28-DIP camera glyph of `CameraOverlay`.
const GLYPH_PATH: &str = "M256,208A64,64,0,1,0,320,272,64,64,0,0,0,256,208Z M432,144H373c-3,0-6.72-1.94-9.62-5L337.44,98.06a15.52,15.52,0,0,0-1.37-1.85C327.11,85.76,315,80,302,80H210c-13,0-25.11,5.76-34.07,16.21a15.52,15.52,0,0,0-1.37,1.85l-25.94,41c-2.22,2.42-5.34,5-8.62,5v-8a16,16,0,0,0-16-16H100a16,16,0,0,0-16,16v8H80a48.05,48.05,0,0,0-48,48V384a48.05,48.05,0,0,0,48,48H432a48.05,48.05,0,0,0,48-48V192A48.05,48.05,0,0,0,432,144ZM256,368a96,96,0,1,1,96-96A96.11,96.11,0,0,1,256,368Z";
/// The glyph path's natural size: a `Path` without `Stretch` measures to its bounds' right and bottom.
const GLYPH_NATURAL: (f32, f32) = (480.0, 432.0);
const GLYPH_BOX_DIP: f32 = 28.0;
/// The error overlay's warning sign.
const WARNING_PATH: &str = "M12 9v4m0 4h.01m-6.938 4h13.856c1.54 0 2.502-1.667 1.732-3L13.732 4c-.77-1.333-2.694-1.333-3.464 0L3.34 17c-.77 1.333.192 3 1.732 3z";
const WARNING_DIP: f32 = 18.0;

/// Preview well `(left, top, width, height)` in DIPs (`Margin="16,36,16,16"` of a 520 x 328 page).
pub const WELL_DIP: (f32, f32, f32, f32) = (16.0, 36.0, 488.0, 276.0);
/// The well's corner radius: the card radius of the page.
const WELL_CORNER_DIP: f32 = theme::RADIUS_CARD;
/// `CameraPreviewBlurRadius`.
const BLUR_RADIUS_DIP: f32 = 16.0;

/// Whether `(x, y)` in DIPs from the notch's top-left lies on the preview well.
#[must_use]
pub fn well_contains(x: f32, y: f32) -> bool {
    let (left, top, width, height) = WELL_DIP;
    (left..=left + width).contains(&x) && (top..=top + height).contains(&y)
}

fn now_ms() -> f64 {
    now_ticks() as f64 / 10_000.0
}

/// The GPU copy of the newest frame, valid for one Direct2D device.
struct Surface {
    #[cfg(windows)]
    device: ID2D1Device,
    #[cfg(windows)]
    bitmap: ID2D1Bitmap1,
    #[cfg(windows)]
    blur: ID2D1Effect,
    size: (u32, u32),
    seq: u64,
}

impl Surface {
    #[cfg(windows)]
    /// The bitmap, through the blur effect at standard deviation `deviation` when `blurred`.
    fn image(&self, deviation: f32, blurred: bool) -> Result<ID2D1Image> {
        if !blurred {
            return self.bitmap.cast();
        }
        // SAFETY: plain COM calls on the live effect; the value bytes outlive the call.
        unsafe {
            self.blur.SetValue(
                D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &deviation.to_le_bytes(),
            )?;
            self.blur.GetOutput()
        }
    }
}

/// The Camera page: capture worker, morph state and the frame's GPU copy.
pub struct CameraPage {
    feed: CameraFeed,
    device_id: RefCell<String>,
    blur_enabled: Cell<bool>,
    motion: Cell<PreviewMotion>,
    failures_seen: Cell<u64>,
    surface: RefCell<Option<Surface>>,
}

impl CameraPage {
    /// Creates the idle page for camera `device_id` (empty for the first camera).
    #[must_use]
    pub fn new(device_id: &str, blur_enabled: bool) -> Self {
        Self {
            feed: CameraFeed::start(),
            device_id: RefCell::new(device_id.to_owned()),
            blur_enabled: Cell::new(blur_enabled),
            motion: Cell::new(PreviewMotion::default()),
            failures_seen: Cell::new(0),
            surface: RefCell::new(None),
        }
    }

    /// Applies `CameraDeviceId` (used by the next start) and `EnableBlurEffects`.
    pub fn apply_settings(&self, device_id: &str, blur_enabled: bool) {
        if *self.device_id.borrow() != device_id {
            device_id.clone_into(&mut self.device_id.borrow_mut());
        }
        self.blur_enabled.set(blur_enabled);
    }

    /// Whether the camera is opening or delivering frames (the LED is on).
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.feed.is_running()
    }

    /// Whether the page must keep repainting: the camera runs or the preview is morphing.
    #[must_use]
    pub fn wants_frames(&self) -> bool {
        self.feed.is_running() || self.motion.get().is_animating()
    }
}

#[cfg(windows)]
impl CameraPage {
    /// Starts or stops the preview when the well is clicked; returns whether the well was hit.
    ///
    /// Clicks are ignored while the camera opens or a stop animates (`CameraSection_Click`).
    pub fn press(&self, x: f32, y: f32) -> bool {
        if !well_contains(x, y) {
            return false;
        }
        let mut motion = self.motion.get();
        match self.feed.view().status {
            _ if motion.is_stopping() => {}
            CameraStatus::Starting => {}
            CameraStatus::Active => {
                motion.begin_stop(now_ms());
                self.feed.request_graceful_stop();
            }
            CameraStatus::Idle | CameraStatus::Failed(_) => {
                motion.prime();
                self.feed.request_start(&self.device_id.borrow());
            }
        }
        self.motion.set(motion);
        true
    }

    /// The notch collapses or another page opens: the camera stops now, the held frame stays until
    /// [`Self::enter`] (`StopCameraPreviewForViewTransition`).
    pub fn leave(&self) {
        let mut motion = self.motion.get();
        let was_running = self.feed.is_running();
        self.feed.request_stop();
        if was_running || motion.holds_frame() || motion.is_stopping() {
            motion.detach();
        }
        self.motion.set(motion);
    }

    /// The page shows again: finish a pending teardown (`FinalizePendingCameraPreviewTeardown`).
    pub fn enter(&self) {
        let mut motion = self.motion.get();
        motion.finish_teardown();
        self.motion.set(motion);
    }

    /// The camera tab was hidden: stop and reset at once (`StopCameraPreviewForViewExit`).
    pub fn close(&self) {
        self.feed.request_stop();
        let mut motion = self.motion.get();
        motion.reset();
        self.motion.set(motion);
    }
}

impl CameraPage {
    /// Opens the camera and waits for its first frame or failure, settled to the live look; used by the
    /// offscreen snapshot.
    pub fn prepare_snapshot(&self, timeout: Duration) {
        let view = self.feed.start_and_wait(&self.device_id.borrow(), timeout);
        let mut motion = self.motion.get();
        motion.prime();
        if view.frame.is_some() {
            motion.frame_presented(now_ms() - 10_000.0);
        }
        self.motion.set(motion);
        log::info(
            "CAMERA",
            &format!(
                "snapshot status={:?} frame={}",
                view.status,
                view.frame.is_some()
            ),
        );
    }

    #[cfg(windows)]
    /// Draws the page.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub(super) fn draw(&self, cx: &DrawCx<'_>, space: &NotchSpace) -> Result<()> {
        let now = now_ms();
        let view = self.feed.view();
        let mut motion = self.advance(&view, now);
        let well = space.rect((WELL_DIP.0, WELL_DIP.1), (WELL_DIP.2, WELL_DIP.3));
        let corner = WELL_CORNER_DIP * cx.scale;
        cx.rounded_rect(well, corner, WELL)?;
        if motion.accepts_frames()
            && let Some(frame) = view.frame.as_deref()
        {
            self.upload(cx, frame)?;
            motion.frame_presented(now);
        }
        self.motion.set(motion);
        let look = motion.look(now);
        if motion.holds_frame() && look.opacity > 0.004 {
            self.draw_preview(cx, well, &look)?;
        }
        if look.overlay_shown && look.overlay > 0.004 {
            draw_glyph(&cx.faded(look.overlay as f32), space)?;
        }
        if look.error {
            draw_error(cx, space, well)?;
        }
        Ok(())
    }
}

#[cfg(windows)]
impl CameraPage {
    /// Reacts to a new capture failure and settles finished animations.
    fn advance(&self, view: &CameraView, now: f64) -> PreviewMotion {
        let mut motion = self.motion.get();
        if view.failures != self.failures_seen.get() {
            self.failures_seen.set(view.failures);
            if matches!(view.status, CameraStatus::Failed(_)) {
                motion.fail();
            }
        }
        motion.tick(now);
        motion
    }

    /// Copies `frame` into the GPU bitmap, recreating it only when the device or the frame size changed.
    fn upload(&self, cx: &DrawCx<'_>, frame: &CameraFrame) -> Result<()> {
        // SAFETY: plain COM getter on the live device context.
        let device = unsafe { cx.dc.GetDevice()? };
        let mut slot = self.surface.borrow_mut();
        let size = (frame.width, frame.height);
        match slot.as_mut() {
            Some(surface) if surface.device == device && surface.size == size => {
                if surface.seq != frame.seq {
                    // SAFETY: `frame.bgra` holds `stride * height` bytes for the bitmap's size and
                    // outlives the call, which copies them.
                    unsafe {
                        surface.bitmap.CopyFromMemory(
                            None,
                            frame.bgra.as_ptr().cast(),
                            frame.stride,
                        )?;
                    }
                    surface.seq = frame.seq;
                }
            }
            _ => *slot = Some(create_surface(cx, device, frame)?),
        }
        Ok(())
    }

    /// The held frame, cover-scaled into the well, zoomed around its centre, blurred and clipped to the
    /// well's rounded corners.
    fn draw_preview(
        &self,
        cx: &DrawCx<'_>,
        well: (f32, f32, f32, f32),
        look: &PreviewLook,
    ) -> Result<()> {
        let slot = self.surface.borrow();
        let Some(surface) = slot.as_ref() else {
            return Ok(());
        };
        let (transform, cover) = cover_transform(well, surface.size, look.zoom as f32);
        let blur_dip = if self.blur_enabled.get() {
            look.blur as f32 * BLUR_RADIUS_DIP
        } else {
            0.0
        };
        let image = surface.image(blur_dip / 3.0 * cx.scale / cover, blur_dip > 0.05)?;
        with_rounded_layer(cx, well, cx.alpha * look.opacity as f32, || {
            let identity = Matrix3x2::identity();
            // SAFETY: drawing between BeginDraw/EndDraw on a live context; the transform is restored.
            unsafe {
                cx.dc.SetTransform(&raw const transform);
                cx.dc.DrawImage(
                    &image,
                    None,
                    None,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
                cx.dc.SetTransform(&raw const identity);
            }
            Ok(())
        })
    }
}

/// The transform that cover-scales a `size` frame into `well`, zoomed around its centre, and the
/// cover scale alone.
fn cover_transform(well: (f32, f32, f32, f32), size: (u32, u32), zoom: f32) -> (Matrix3x2, f32) {
    let (frame_w, frame_h) = (size.0 as f32, size.1 as f32);
    let cover = (well.2 / frame_w).max(well.3 / frame_h);
    let scale = cover * zoom;
    let transform = Matrix3x2 {
        M11: scale,
        M12: 0.0,
        M21: 0.0,
        M22: scale,
        M31: well.0 + (well.2 - frame_w * scale) / 2.0,
        M32: well.1 + (well.3 - frame_h * scale) / 2.0,
    };
    (transform, cover)
}

#[cfg(windows)]
/// Opaque 96-dpi BGRA bitmap properties.
fn bitmap_properties() -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: ManuallyDrop::new(None),
    }
}

#[cfg(windows)]
/// Uploads `frame` as an opaque BGRA bitmap for `device` and wires it into a speed-optimised blur.
fn create_surface(cx: &DrawCx<'_>, device: ID2D1Device, frame: &CameraFrame) -> Result<Surface> {
    let props = bitmap_properties();
    let size = D2D_SIZE_U {
        width: frame.width,
        height: frame.height,
    };
    let optimization = D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED.0 as u32;
    // SAFETY: `frame.bgra` holds `stride * height` bytes and outlives the call, which copies them; the
    // effect calls are plain COM calls on live objects with value bytes that outlive them.
    unsafe {
        let bitmap = cx.dc.CreateBitmap(
            size,
            Some(frame.bgra.as_ptr().cast()),
            frame.stride,
            &raw const props,
        )?;
        let blur = cx.dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        blur.SetInput(0, &bitmap.cast::<ID2D1Image>()?, true);
        blur.SetValue(
            D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 as u32,
            D2D1_PROPERTY_TYPE_ENUM,
            &optimization.to_le_bytes(),
        )?;
        Ok(Surface {
            device,
            bitmap,
            blur,
            size: (frame.width, frame.height),
            seq: frame.seq,
        })
    }
}

#[cfg(windows)]
/// Runs `f` inside a layer masked to the well's rounded rectangle at `opacity`.
fn with_rounded_layer(
    cx: &DrawCx<'_>,
    well: (f32, f32, f32, f32),
    opacity: f32,
    f: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let corner = WELL_CORNER_DIP * cx.scale;
    let bounds = D2D_RECT_F {
        left: well.0,
        top: well.1,
        right: well.0 + well.2,
        bottom: well.1 + well.3,
    };
    let shape = D2D1_ROUNDED_RECT {
        rect: bounds,
        radiusX: corner,
        radiusY: corner,
    };
    // SAFETY: `shape` outlives the call.
    let mask = unsafe {
        cx.paths
            .factory()
            .CreateRoundedRectangleGeometry(&raw const shape)?
    };
    let params = D2D1_LAYER_PARAMETERS1 {
        contentBounds: bounds,
        geometricMask: ManuallyDrop::new(Some(mask.cast::<ID2D1Geometry>()?)),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2::identity(),
        opacity,
        opacityBrush: ManuallyDrop::new(None),
        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
    };
    // SAFETY: the layer is pushed and popped on the live context between BeginDraw/EndDraw; `params`
    // outlives the push.
    unsafe { cx.dc.PushLayer(&raw const params, None) };
    let result = f();
    // SAFETY: pairs the push above on the same context.
    unsafe { cx.dc.PopLayer() };
    drop(ManuallyDrop::into_inner(params.geometricMask));
    result
}

#[cfg(windows)]
/// The camera glyph: a 28-DIP `Viewbox` centred on the well, nudged up by its `-2` top margin.
fn draw_glyph(cx: &DrawCx<'_>, space: &NotchSpace) -> Result<()> {
    let center_x = WELL_DIP.0 + WELL_DIP.2 / 2.0;
    let center_y = WELL_DIP.1 + f32::midpoint(WELL_DIP.3, 2.0) - 2.0;
    let dest = space.centered((center_x, center_y), (GLYPH_BOX_DIP, GLYPH_BOX_DIP));
    let view = Viewbox {
        canvas: GLYPH_NATURAL,
        dest,
    };
    cx.icon_canvas(GLYPH_PATH, &view, GLYPH)
}

#[cfg(windows)]
/// `CameraErrorOverlay`: a shade over the well and, centred, the warning sign, the message and the
/// italic retry hint stacked with a 4-DIP gap under the sign.
fn draw_error(cx: &DrawCx<'_>, space: &NotchSpace, well: (f32, f32, f32, f32)) -> Result<()> {
    cx.rounded_rect(well, WELL_CORNER_DIP * cx.scale, ERROR_SHADE)?;
    let message_text = i18n::tr("notch.camera.error");
    let message = text(&message_text, 11.0, Color::WHITE, cx);
    let retry_text = i18n::tr("notch.camera.retry");
    let retry = text(&retry_text, 10.5, RETRY_INK, cx);
    let (message_h, retry_h) = (11.0 * 1.3, 10.5 * 1.3);
    let center_x = WELL_DIP.0 + WELL_DIP.2 / 2.0;
    let top = WELL_DIP.1 + (WELL_DIP.3 - (WARNING_DIP + 4.0 + message_h + retry_h)) / 2.0;
    let sign = space.rect(
        (center_x - WARNING_DIP / 2.0, top),
        (WARNING_DIP, WARNING_DIP),
    );
    cx.icon_stroke(WARNING_PATH, sign, (1.5 * cx.scale, WARNING_INK))?;
    let message_y = top + WARNING_DIP + 4.0 + message_h / 2.0;
    cx.text_anchored(
        &message,
        (space.x(center_x), space.y(message_y)),
        Anchor::Center,
    )?;
    let retry_y = top + WARNING_DIP + 4.0 + message_h + retry_h / 2.0;
    let italic = TextOptions {
        anchor: Anchor::Center,
        italic: true,
        max_width: None,
    };
    cx.text_with(&retry, (space.x(center_x), space.y(retry_y)), italic)?;
    Ok(())
}
