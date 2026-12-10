//! The capture overlay: a borderless topmost window over one monitor that shows the screen as it was when the
//! shortcut fired. The user drags an area (dimmed backdrop, live size label) or picks a colour (magnifier and a
//! strip of recent colours). Esc or a right click cancels; the result goes to [`super::jobs`].
//!
//! The monitor is frozen here, on the caller's thread, before anything is drawn. The window itself lives on the
//! shared Slint thread ([`window`]); its geometry is in [`model`].

mod model;
mod window;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

use super::color;
use super::geometry::Rect;
use super::screen;
use super::session::Pick;
use crate::i18n;
use crate::settings_ui;
use crate::slint_ui::{offscreen, runtime};
use model::Shot;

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
        log_error(&reason);
        mark_idle();
    }
}

/// Freezes the monitor under the cursor and hands it to the Slint thread to show.
fn open(purpose: Purpose) -> Result<(), String> {
    let shot = live_shot(purpose)?;
    runtime::try_post(move || window::show(shot)).map_err(|e| format!("window not started: {e}"))
}

/// The monitor under the cursor, copied, with the purpose's extras.
fn live_shot(purpose: Purpose) -> Result<Shot, String> {
    let monitor = screen::monitor_under_cursor().ok_or("no monitor under the cursor")?;
    let frozen = screen::capture(monitor.rect).ok_or("the screen could not be copied")?;
    let swatches = if purpose == Purpose::Color {
        color::load().colors().to_vec()
    } else {
        Vec::new()
    };
    Ok(Shot {
        purpose,
        monitor: monitor.rect,
        dpi: monitor.dpi,
        frozen,
        swatches,
        pointer: pointer_on(monitor.rect),
    })
}

/// The pointer position in the monitor's pixels, or the top-left corner when it cannot be read.
fn pointer_on(monitor: Rect) -> (i32, i32) {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: `point` is a writable POINT for the call.
    unsafe { GetCursorPos(&raw mut point) };
    (point.x - monitor.x, point.y - monitor.y)
}

/// Marks the overlay closed, so that a shortcut can open the next one.
fn mark_idle() {
    ACTIVE.store(false, Ordering::Release);
}

/// Writes the overlay's frame to `path` without a screen: the fixture's gradient with an area drag under way, or
/// with `fixture` unset the monitor under the cursor with nothing selected.
///
/// # Errors
/// Returns a message when the frame cannot be built, drawn or written.
pub fn write_snapshot(path: &Path, factor: f32, fixture: bool) -> Result<(), String> {
    i18n::init(&settings_ui::live::current().language);
    let platform = offscreen::install()?;
    let (shot, session) = if fixture {
        model::fixture(factor).ok_or("the fixture screen could not be built")?
    } else {
        let shot = live_shot(Purpose::Screenshot)?;
        let session = shot.session();
        (shot, session)
    };
    let view = crate::slint_ui::generated::CaptureWindow::new().map_err(|e| e.to_string())?;
    crate::slint_ui::sync_accent(&view);
    window::frame(&view, &shot);
    let scene = model::scene(&shot, &session);
    window::apply(&view, &scene);
    let (width, height) = shot.surface();
    let size = (
        model::dip(width, shot.factor()),
        model::dip(height, shot.factor()),
    );
    offscreen::render_png(&platform, &view, size, shot.factor(), path)
}

/// Logs why the overlay did not open.
fn log_error(reason: &str) {
    crate::log::error("CAPTURE", &format!("capture overlay: {reason}"));
}

/// Closes the overlay at process exit.
pub(crate) fn close_for_shutdown() {
    window::close_for_shutdown();
}
