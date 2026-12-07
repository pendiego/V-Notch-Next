//! The notch pages ported to Slint, behind the [`NotchPage`] contract (documented in `notch_ui/mod.rs`).

use std::time::Instant;

use vnotch_core::platform::shell_state::NotchView;

use super::bridge::{FrameRequest, Wake};
use crate::slint_ui::generated::NotchWindow;

mod agents;
pub(crate) mod ai_usage;
mod audio;
mod battery;
mod camera;
pub(crate) mod clipboard;
mod controls;
mod media;
mod notes;
pub(crate) mod svg;
pub(crate) mod timer;

/// What a page gets from the shell: the window (to reach its `<Name>Bridge` global), the frame request and the look.
pub(crate) struct PageCx<'a> {
    /// The notch window; a page reads and writes only its own `<Name>Bridge` global through it.
    pub ui: &'a NotchWindow,
    /// Asks the shell for a tick, e.g. from a callback after input or from a feed.
    pub frames: &'a FrameRequest,
}

/// One notch page on Slint: a pure model in Rust plus one `.slint` component. The shell owns the window, the shape,
/// the region, frame pacing, the navigation row and keyboard focus; a page only pushes its own properties.
pub(crate) trait NotchPage {
    /// The id the page's `if` line in `ui/notch/pages/pages.slint` matches, e.g. `"timer"`.
    fn id(&self) -> &'static str;

    /// The navigation tab this page serves.
    fn view(&self) -> NotchView;

    /// The page box in DIPs. Defaults to the size the Direct2D shell gives the view.
    fn size(&self, island: bool) -> (f64, f64) {
        crate::widgets::page_size(self.view(), island)
    }

    /// Wires the page's `<Name>Bridge` callbacks once, after the window exists. Callbacks that change the model keep
    /// a clone of `cx.frames` and call `request()`, so the next tick pushes the change.
    fn bind(&mut self, cx: &PageCx<'_>) {
        let _ = cx;
    }

    /// Pushes the model to the page's properties. The shell calls it on the active page only, from its tick, while the
    /// page content is visible. Returns when the page wants its next tick ([`Wake::Idle`] while nothing changes).
    fn sync(&mut self, cx: &PageCx<'_>, now: Instant) -> Wake;

    /// Whether the page holds the keyboard now (a focused text field). The shell then lets the window activate and
    /// focuses it, and gives the no-activate style back when this turns false or the notch collapses.
    fn wants_keys(&self) -> bool {
        false
    }

    /// The page became the active one (`true`) or stopped being it (`false`), e.g. to stop a feed.
    fn shown(&mut self, cx: &PageCx<'_>, shown: bool) {
        let _ = (cx, shown);
    }
}

/// Every page ported to Slint. A wave-N1 page adds its constructor here.
pub(crate) fn all() -> Vec<Box<dyn NotchPage>> {
    vec![
        Box::new(media::Media::default()),
        Box::new(timer::Timer::default()),
        Box::new(controls::Controls::default()),
        Box::new(battery::Battery::default()),
        Box::new(ai_usage::AiUsage::default()),
        Box::new(audio::Audio::default()),
        Box::new(camera::Camera::default()),
        Box::new(notes::Notes::default()),
        Box::new(clipboard::Clipboard::default()),
    ]
}
