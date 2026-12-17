//! Offscreen rendering for the `--snapshot-window` modes: Slint draws into memory, never a screen.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};

/// Set once the offscreen platform is installed: this process only renders snapshots.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether this process renders snapshots (`install` ran), so snapshot-only fixtures may run.
pub(crate) fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// Hands Slint a window that renders into memory instead of a screen.
struct Offscreen(Rc<MinimalSoftwareWindow>, Instant);

/// Animation time skipped so far: a snapshot jumps past every running animation so it shows the settled frame.
static SKIPPED_MS: AtomicU64 = AtomicU64::new(0);

impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let adapter: Rc<dyn WindowAdapter> = self.0.clone();
        Ok(adapter)
    }

    fn duration_since_start(&self) -> Duration {
        self.1.elapsed() + Duration::from_millis(SKIPPED_MS.load(Ordering::Relaxed))
    }
}

/// Installs the offscreen platform and returns its window. Call once per process, before any window.
///
/// # Errors
///
/// Returns a message when another Slint platform is already set.
pub(crate) fn install() -> Result<Rc<MinimalSoftwareWindow>, String> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen(window.clone(), Instant::now())))
        .map_err(|_| "slint platform already set".to_owned())?;
    ACTIVE.store(true, Ordering::Relaxed);
    Ok(window)
}

/// Shows `view` on the offscreen `window`, lays it out at `scale` and writes the pixels to `path`.
///
/// # Errors
///
/// Returns a message when the window cannot be shown, drawn, or saved.
#[allow(
    clippy::too_many_arguments,
    reason = "the window, its view, size, scale and output are all needed to render one frame"
)]
pub(crate) fn render_png(
    window: &MinimalSoftwareWindow,
    view: &impl ComponentHandle,
    size_dip: (f32, f32),
    scale: f32,
    path: &Path,
) -> Result<(), String> {
    render_png_with(window, view, size_dip, scale, path, || {})
}

/// [`render_png`], running `before_draw` once the window is shown and sized, just before it is drawn.
///
/// # Errors
///
/// Returns a message when the window cannot be shown, drawn, or saved.
#[allow(
    clippy::too_many_arguments,
    reason = "the window, its view, size, scale, output and hook are all needed to render one frame"
)]
pub(crate) fn render_png_with(
    window: &MinimalSoftwareWindow,
    view: &impl ComponentHandle,
    size_dip: (f32, f32),
    scale: f32,
    path: &Path,
    before_draw: impl FnOnce(),
) -> Result<(), String> {
    let (width, height) = (device_px(size_dip.0, scale), device_px(size_dip.1, scale));
    window.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: scale,
    });
    window.set_size(PhysicalSize::new(width, height));
    view.show().map_err(|e| format!("show: {e}"))?;
    before_draw();
    // Row reveals and digit reels start when their items are created; let them all finish before the frame is drawn.
    SKIPPED_MS.fetch_add(10_000, Ordering::Relaxed);
    slint::platform::update_timers_and_animations();
    window.request_redraw();
    let mut pixels = vec![Rgb8Pixel::default(); width as usize * height as usize];
    let drawn = window.draw_if_needed(|renderer| {
        let _ = renderer.render(&mut pixels, width as usize);
    });
    if !drawn {
        return Err("the window was not drawn".to_owned());
    }
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    image::RgbImage::from_raw(width, height, bytes)
        .ok_or_else(|| "pixel buffer size mismatch".to_owned())?
        .save(path)
        .map_err(|e| format!("png write failed: {e}"))
}

/// A size in DIPs as whole device pixels at `scale`, rounded up.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a positive window size in pixels fits in u32"
)]
fn device_px(dip: f32, scale: f32) -> u32 {
    (dip * scale).ceil() as u32
}
