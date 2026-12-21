//! The notch pages ported to Slint, behind the [`NotchPage`] contract (documented in `notch_ui/mod.rs`).

use std::time::Instant;

use slint::{Model, ModelRc, VecModel};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::settings::model::NotchSettings;

use super::bridge::{FrameRequest, Wake};
use crate::slint_ui::generated::NotchWindow;

mod agent_sessions;
mod agents;
pub(crate) mod ai_usage;
mod audio;
mod battery;
mod calendar;
pub(crate) mod clipboard;
mod controls;
mod localsend;
pub(crate) mod localsend_incoming;
pub(crate) mod media;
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

    /// The page box in DIPs. Defaults to the size the former shell gives the view.
    fn size(&self, island: bool) -> (f64, f64) {
        crate::widgets::notch_chrome::page_size(self.view(), island)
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

    /// Saved or previewed settings changed. The shell calls it on every page at once, shown or not, so a page's
    /// feeds follow the settings without waiting for [`sync`](Self::sync).
    fn apply_settings(&mut self, _cfg: &NotchSettings) {}
}

/// Replaces `model`'s rows with `rows`, touching only what changed: a changed row is set, extra rows are appended or
/// removed. A model reset (`set_vec`, or a new `ModelRc`) makes Slint destroy and rebuild every repeated item, so a list
/// that changes every frame (the greeting's strokes, a moving card) must not take that path.
pub(crate) fn set_rows<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if rows.is_empty() {
        if model.row_count() > 0 {
            model.set_vec(rows);
        }
        return;
    }
    while model.row_count() > rows.len() {
        model.remove(model.row_count() - 1);
    }
    let kept = model.row_count();
    let mut rows = rows.into_iter();
    for (i, row) in rows.by_ref().take(kept).enumerate() {
        if model.row_data(i).as_ref() != Some(&row) {
            model.set_row_data(i, row);
        }
    }
    model.extend(rows);
}

/// [`set_rows`] on the `VecModel` already behind a bridge property, so a repeated item that did not change keeps its
/// element (and its running animations) instead of being rebuilt. Returns a fresh model to set when `current` is not
/// a `VecModel` yet (the property's initial value), and `None` once the rows are in.
pub(crate) fn put_rows<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    rows: Vec<T>,
) -> Option<ModelRc<T>> {
    if let Some(model) = current.as_any().downcast_ref::<VecModel<T>>() {
        set_rows(model, rows);
        None
    } else {
        Some(ModelRc::new(VecModel::from(rows)))
    }
}

/// Every page ported to Slint. A wave-N1 page adds its constructor here.
pub(crate) fn all() -> Vec<Box<dyn NotchPage>> {
    vec![
        Box::new(media::Media::default()),
        Box::new(timer::Timer::default()),
        Box::new(controls::Controls::default()),
        Box::new(battery::Battery::default()),
        Box::new(calendar::Calendar::default()),
        Box::new(localsend::LocalSend::default()),
        Box::new(ai_usage::AiUsage::default()),
        Box::new(audio::Audio::default()),
        Box::new(notes::Notes::default()),
        Box::new(clipboard::Clipboard::default()),
        Box::new(agent_sessions::AgentSessions::default()),
    ]
}

#[cfg(test)]
mod tests {
    use slint::{Model, VecModel};

    use super::set_rows;

    #[test]
    fn set_rows_grows_shrinks_and_changes_rows_to_match() {
        let model = VecModel::from(vec![1, 2, 3]);
        let rows = |m: &VecModel<i32>| m.iter().collect::<Vec<_>>();
        set_rows(&model, vec![1, 5, 3, 4, 6]);
        assert_eq!(rows(&model), [1, 5, 3, 4, 6]);
        set_rows(&model, vec![7, 5]);
        assert_eq!(rows(&model), [7, 5]);
        set_rows(&model, Vec::new());
        assert_eq!(model.row_count(), 0);
        set_rows(&model, vec![9]);
        assert_eq!(rows(&model), [9]);
    }
}
