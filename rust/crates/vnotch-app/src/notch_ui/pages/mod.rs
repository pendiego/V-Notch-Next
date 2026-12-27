//! The notch pages ported to Slint, behind the [`NotchPage`] contract (documented in `notch_ui/mod.rs`).

use std::cell::Cell;
use std::time::Instant;

use slint::{Model, ModelRc, VecModel};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::settings::model::NotchSettings;

use super::bridge::{FrameRequest, Wake};
use crate::slint_ui::generated::NotchWindow;
use crate::widgets::notch_chrome::MAX_PAGE_SIZE;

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
pub(crate) mod obs;
pub(crate) mod prompter;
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

    /// The page box in DIPs. Defaults to the page's first height.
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

/// The height of a page that follows its content. Data that arrives while the page is open may grow it but never
/// shrink it, except that the first reading replaces the placeholder. [`release`](Self::release) lets it follow
/// again: a new visit, or something the user did.
pub(crate) struct FitHeight {
    wanted: Cell<f64>,
    held: Cell<f64>,
    placeholder: Cell<bool>,
}

impl FitHeight {
    pub(crate) const fn new(first: f64) -> Self {
        Self {
            wanted: Cell::new(first),
            held: Cell::new(0.0),
            placeholder: Cell::new(true),
        }
    }

    pub(crate) fn want(&self, height: f64) {
        if self.placeholder.replace(false) {
            self.held.set(0.0);
        }
        self.wanted.set(height.min(MAX_PAGE_SIZE.1));
    }

    /// The height the page takes now: a height read while open is held until [`release`](Self::release).
    pub(crate) fn get(&self) -> f64 {
        let held = self.held.get().max(self.wanted.get());
        self.held.set(held);
        held
    }

    pub(crate) fn release(&self) {
        self.held.set(0.0);
    }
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
        Box::new(obs::ObsPage::default()),
        Box::new(prompter::PrompterPage::default()),
    ]
}

#[cfg(test)]
pub(crate) mod test {
    use std::any::Any;
    use std::sync::{LazyLock, Mutex, mpsc};

    use crate::slint_ui::generated::NotchWindow;

    type Outcome = Result<(), Box<dyn Any + Send>>;
    type Job = Box<dyn FnOnce(&NotchWindow) + Send + 'static>;
    type Queue = Mutex<mpsc::Sender<(Job, mpsc::Sender<Outcome>)>>;

    /// Runs `job` on the one test thread that owns Slint's platform: Slint allows a window on one thread only.
    pub(crate) fn with_window(job: impl FnOnce(&NotchWindow) + Send + 'static) {
        static QUEUE: LazyLock<Queue> = LazyLock::new(|| {
            let (tx, rx) = mpsc::channel::<(Job, mpsc::Sender<Outcome>)>();
            std::thread::spawn(move || {
                let ui = NotchWindow::new().expect("notch window");
                while let Ok((job, back)) = rx.recv() {
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&ui)));
                    let _ = back.send(outcome);
                }
            });
            Mutex::new(tx)
        });
        let (back, wait) = mpsc::channel();
        QUEUE
            .lock()
            .expect("slint test queue")
            .send((Box::new(job), back))
            .expect("slint test thread");
        if let Err(payload) = wait.recv().expect("slint test result") {
            std::panic::resume_unwind(payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use slint::{Model, VecModel};

    use super::{FitHeight, set_rows};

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

    #[test]
    fn fit_height_grows_holds_follows_after_release_and_caps() {
        let fit = FitHeight::new(154.0);
        assert!((fit.get() - 154.0).abs() < f64::EPSILON);
        fit.want(214.0);
        assert!((fit.get() - 214.0).abs() < f64::EPSILON);
        fit.want(126.0);
        assert!((fit.get() - 214.0).abs() < f64::EPSILON);
        fit.release();
        assert!((fit.get() - 126.0).abs() < f64::EPSILON);
        fit.want(900.0);
        assert!((fit.get() - 378.0).abs() < f64::EPSILON);
        fit.release();
        assert!((fit.get() - 378.0).abs() < f64::EPSILON);
    }

    #[test]
    fn fit_height_does_not_hold_the_placeholder_over_the_first_reading() {
        let fit = FitHeight::new(344.0);
        assert!((fit.get() - 344.0).abs() < f64::EPSILON);
        fit.want(278.0);
        assert!((fit.get() - 278.0).abs() < f64::EPSILON);
        fit.want(260.0);
        assert!((fit.get() - 278.0).abs() < f64::EPSILON);
    }
}
