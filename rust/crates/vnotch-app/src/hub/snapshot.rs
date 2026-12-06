//! Offscreen render of a secondary window, so its layout can be checked without showing it.
//!
//! The model is built and attached to no window (engines then post no wakeups), its
//! `prepare_snapshot` loads what the window would show, and the popup paints into a PNG.

use std::path::Path;

use vnotch_core::settings::model::NotchSettings;

use super::Window;
use crate::translation::Translation;
use crate::window_kit::offscreen;
use crate::window_kit::popup::{Handler, Host, Spec};

/// Renders `window` at `scale` pixels per DIP into `path`. `text` feeds the window's input.
///
/// # Errors
/// Returns a message when the model cannot be built or the image cannot be written.
/// What to render: the window, its settings, the output file, the pixels per DIP and the input text.
pub struct Snapshot<'a> {
    /// The window.
    pub window: Window,
    /// Settings the model is built from.
    pub settings: &'a NotchSettings,
    /// Output PNG path.
    pub path: &'a Path,
    /// Pixels per DIP.
    pub scale: f32,
    /// Input text for the window, if any.
    pub text: Option<&'a str>,
}

/// Renders `shot` to its PNG path.
///
/// # Errors
/// Returns a message when the model cannot be built or the image cannot be written.
pub fn render(shot: &Snapshot<'_>) -> Result<(), String> {
    let Snapshot {
        window,
        settings,
        path,
        scale,
        text,
    } = *shot;
    match window {
        Window::Translation => {
            let mut model = Translation::new(settings)?;
            model.attach(std::ptr::null_mut())?;
            model.prepare_snapshot(text);
            paint(model, crate::translation::SPEC, path, scale)
        }
    }
}

fn paint<M: Handler>(mut model: M, spec: Spec, path: &Path, scale: f32) -> Result<(), String> {
    offscreen::write_png(spec.size, scale, path, |cx| {
        model.paint(cx, spec.size, Host::detached())
    })
}
