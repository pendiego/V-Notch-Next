//! Where the notch body is on screen, for other windows to grow out of it or shrink back into it (the Spotlight bar's
//! morph). The notch host publishes the rectangle it draws every frame; readers only look.

use std::sync::{Mutex, PoisonError};

/// The notch body in physical screen pixels, with its corner radii in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// Radius of the top corners; 0 when the notch hangs from the screen edge.
    pub top_radius: f32,
    /// Radius of the bottom corners.
    pub bottom_radius: f32,
    /// Device pixels per DIP on the notch's monitor.
    pub scale: f32,
}

static CURRENT: Mutex<Option<ScreenRect>> = Mutex::new(None);

/// Stores the notch body as drawn now, or `None` while the notch is hidden.
pub(crate) fn publish(rect: Option<ScreenRect>) {
    let mut cur = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
    if *cur != rect {
        *cur = rect;
    }
}

/// The notch body as last published; `None` while it is hidden or has no size.
pub(crate) fn current() -> Option<ScreenRect> {
    (*CURRENT.lock().unwrap_or_else(PoisonError::into_inner)).filter(|r| r.width > 0 && r.height > 0)
}
