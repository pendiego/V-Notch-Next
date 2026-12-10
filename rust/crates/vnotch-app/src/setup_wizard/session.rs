//! The setup wizard on Slint: the window, its callbacks and the state it shows.
//!
//! Everything here runs on the `vnotch-slint` thread, which owns the window. The wizard's logic
//! lives in [`Wizard`]; [`apply`] pushes its [`Scene`] into the window.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use slint::{CloseRequestResponse, Color, ComponentHandle, ModelRc, Timer, TimerMode, VecModel};

use super::model::{self, Scene};
use super::wizard::{Action, Flow, Plan, Wizard};
use crate::i18n;
use crate::log;
use crate::slint_ui::generated::{
    CardItem, FooterItem, LangItem, SetupBridge, SetupWindow, StepItem, TermsBlock,
};
use crate::slint_ui::native;

/// How often the wizard advances its background work and redraws.
const TICK: Duration = Duration::from_millis(100);

/// Whether `$field` differs between `$old` and `$new`; always true without an old scene.
macro_rules! changed {
    ($old:expr, $new:expr, $field:ident) => {
        $old.is_none_or(|o| o.$field != $new.$field)
    };
}

/// The open window and the state it shows.
struct Open {
    wizard: Rc<Wizard>,
    view: SetupWindow,
    shown: Scene,
    /// Advances the wizard and redraws it. Held here: dropping it stops the timer.
    _tick: Timer,
    /// Reports the result to `run`. Taken by the first finish, so it runs once.
    done: Option<Sender<bool>>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Builds the wizard window and shows it, then reports the result on `done` when it closes.
/// Must run on the Slint thread.
pub(super) fn open(plan: Plan, source: PathBuf, language: String, done: Sender<bool>) {
    let view = match SetupWindow::new() {
        Ok(view) => view,
        Err(e) => {
            log::error("SETUP", &format!("window could not open: {e}"));
            let _ = done.send(false);
            return;
        }
    };
    crate::slint_ui::sync_accent(&view);
    let wizard = Rc::new(Wizard::new(plan, source, language));
    let shown = model::scene(&wizard);
    apply(&view, &shown, None);
    view.set_window_title(i18n::tr("setup.assistant").into());
    wire(&view);
    let session = Open {
        wizard: Rc::clone(&wizard),
        view,
        shown,
        _tick: repeating_tick(),
        done: Some(done),
    };
    OPEN.with(|cell| *cell.borrow_mut() = Some(session));
    if show() {
        wizard.start_unattended();
    } else {
        finish();
    }
}

/// Starts the timer that advances the wizard and redraws the window every [`TICK`].
fn repeating_tick() -> Timer {
    let tick = Timer::default();
    tick.start(TimerMode::Repeated, TICK, || {
        with_open(|o| {
            o.wizard.tick();
            push(o);
        });
    });
    tick
}

/// Shows the open window and dresses it once its native handle exists. False when it cannot show.
fn show() -> bool {
    with_open(|o| match o.view.show() {
        Ok(()) => {
            native::when_native(o.view.as_weak(), "SETUP", |hwnd| {
                native::dress(hwnd);
                with_open(|o| o.view.invoke_focus_root());
            });
            true
        }
        Err(e) => {
            log::error("SETUP", &format!("show: {e}"));
            false
        }
    }) == Some(true)
}

/// Runs `f` on the open window, if any. `None` when there is no window, or it is in use: a
/// callback that runs while another one still holds the state is ignored.
fn with_open<R>(f: impl FnOnce(&mut Open) -> R) -> Option<R> {
    OPEN.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        slot.as_mut().map(f)
    })
}

/// Runs `f` on the wizard, then applies the flow it returns.
fn flow(f: impl FnOnce(&Wizard) -> Flow) {
    let Some(wizard) = with_open(|o| Rc::clone(&o.wizard)) else {
        return;
    };
    match f(&wizard) {
        Flow::Close => finish(),
        Flow::Stay => {
            with_open(push);
        }
    }
}

/// Runs `f` on the wizard, then redraws the window.
fn edit(f: impl FnOnce(&Wizard)) {
    flow(|w| {
        f(w);
        Flow::Stay
    });
}

/// Redraws the window with the wizard's current scene, changing only what differs.
fn push(o: &mut Open) {
    let scene = model::scene(&o.wizard);
    if scene != o.shown {
        apply(&o.view, &scene, Some(&o.shown));
        o.shown = scene;
    }
}

/// Sets the window's properties from `new`. With `old`, only the fields that differ are set and
/// a list is replaced only when it changed, so a focused field and a scroll position survive.
pub(super) fn apply(view: &SetupWindow, new: &Scene, old: Option<&Scene>) {
    apply_frame(view, new, old);
    apply_page(view, new, old);
    apply_terms(view, new, old);
    apply_location(view, new, old);
    apply_finish(view, new, old);
}

/// The sidebar, the page number and the footer buttons.
fn apply_frame(view: &SetupWindow, new: &Scene, old: Option<&Scene>) {
    if changed!(old, new, page) {
        view.set_page(new.page);
    }
    if changed!(old, new, cancelling) {
        view.set_cancelling(new.cancelling);
    }
    if changed!(old, new, notice) {
        view.set_notice(new.notice.as_str().into());
    }
    if changed!(old, new, brand) {
        view.set_brand(new.brand.as_str().into());
    }
    if changed!(old, new, tagline) {
        view.set_tagline(new.tagline.as_str().into());
    }
    apply_steps(view, new, old);
}

/// The sidebar steps and the footer buttons.
fn apply_steps(view: &SetupWindow, new: &Scene, old: Option<&Scene>) {
    if changed!(old, new, steps) {
        let steps = new
            .steps
            .iter()
            .map(|(label, c)| StepItem {
                label: label.as_str().into(),
                color: argb(*c),
            })
            .collect();
        view.set_steps(model_of(steps));
    }
    if changed!(old, new, footer) {
        let footer = new
            .footer
            .iter()
            .map(|(label, primary, enabled, action)| FooterItem {
                label: label.as_str().into(),
                primary: *primary,
                enabled: *enabled,
                action: *action,
            })
            .collect();
        view.set_footer(model_of(footer));
    }
}

/// The page heading, body, About content, cancel warning and language list.
fn apply_page(view: &SetupWindow, new: &Scene, old: Option<&Scene>) {
    if changed!(old, new, heading) {
        view.set_heading(new.heading.as_str().into());
    }
    if changed!(old, new, body) {
        view.set_body(new.body.as_str().into());
    }
    if changed!(old, new, eyebrow) {
        view.set_eyebrow(new.eyebrow.as_str().into());
    }
    if changed!(old, new, cards) {
        let cards = new
            .cards
            .iter()
            .map(|(title, body)| CardItem {
                title: title.as_str().into(),
                body: body.as_str().into(),
            })
            .collect();
        view.set_cards(model_of(cards));
    }
    if changed!(old, new, warning_title) {
        view.set_warning_title(new.warning_title.as_str().into());
    }
    if changed!(old, new, warning_body) {
        view.set_warning_body(new.warning_body.as_str().into());
    }
    apply_languages(view, new, old);
}

/// The language list on the language page.
fn apply_languages(view: &SetupWindow, new: &Scene, old: Option<&Scene>) {
    if changed!(old, new, languages) {
        let languages = new
            .languages
            .iter()
            .map(|(native, english, selected)| LangItem {
                native: native.as_str().into(),
                english: english.as_str().into(),
                selected: *selected,
            })
            .collect();
        view.set_languages(model_of(languages));
    }
}

/// The terms document, its status and the agreement checkbox.
fn apply_terms(view: &SetupWindow, new: &Scene, old: Option<&Scene>) {
    if changed!(old, new, terms_blocks) {
        let blocks = new
            .terms_blocks
            .iter()
            .map(|(kind, text)| TermsBlock {
                kind: *kind,
                text: text.as_str().into(),
            })
            .collect();
        view.set_terms_blocks(model_of(blocks));
    }
    if changed!(old, new, terms_status) {
        view.set_terms_status(new.terms_status.as_str().into());
    }
    if changed!(old, new, terms_read) {
        view.set_terms_read(new.terms_read);
    }
    if changed!(old, new, terms_agree) {
        view.set_terms_agree(new.terms_agree);
    }
    if changed!(old, new, terms_agree_label) {
        view.set_terms_agree_label(new.terms_agree_label.as_str().into());
    }
}

/// The install path field, its message and the start-with-Windows checkbox.
fn apply_location(view: &SetupWindow, new: &Scene, old: Option<&Scene>) {
    if changed!(old, new, path) {
        view.set_path(new.path.as_str().into());
    }
    if changed!(old, new, path_error) {
        view.set_path_error(new.path_error.as_str().into());
    }
    if changed!(old, new, browse_label) {
        view.set_browse_label(new.browse_label.as_str().into());
    }
    if changed!(old, new, startup) {
        view.set_startup(new.startup);
    }
    if changed!(old, new, startup_label) {
        view.set_startup_label(new.startup_label.as_str().into());
    }
}

/// The install progress, the launch checkbox and the success flag.
fn apply_finish(view: &SetupWindow, new: &Scene, old: Option<&Scene>) {
    if changed!(old, new, install_status) {
        view.set_install_status(new.install_status.as_str().into());
    }
    if changed!(old, new, bar_kind) {
        view.set_bar_kind(new.bar_kind);
    }
    if changed!(old, new, bar_percent) {
        view.set_bar_percent(new.bar_percent);
    }
    if changed!(old, new, launch) {
        view.set_launch(new.launch);
    }
    if changed!(old, new, launch_label) {
        view.set_launch_label(new.launch_label.as_str().into());
    }
    if changed!(old, new, succeeded) {
        view.set_succeeded(new.succeeded);
    }
}

/// Connects the window's callbacks to the wizard. Each one ends by applying the flow it returns.
fn wire(view: &SetupWindow) {
    let bridge = view.global::<SetupBridge<'_>>();
    bridge.on_footer(|i| {
        if let Some(action) = footer_action(i) {
            flow(|w| w.act(action));
        }
    });
    bridge.on_choose_language(|i| edit(|w| w.choose_language(index(i))));
    bridge.on_language_key(|vk| edit(|w| w.language_key(u32::try_from(vk).unwrap_or(0))));
    bridge.on_space(|| edit(Wizard::space));
    bridge.on_enter(|| flow(Wizard::enter));
    bridge.on_escape(|| flow(Wizard::request_close));
    bridge.on_toggle_agree(|| edit(Wizard::toggle_agree));
    bridge.on_terms_read(|| edit(Wizard::terms_read));
    bridge.on_path_edited(|t| edit(|w| w.set_path(&t)));
    bridge.on_browse(|| edit(Wizard::browse));
    bridge.on_toggle_startup(|| edit(Wizard::toggle_startup));
    bridge.on_toggle_launch(|| edit(Wizard::toggle_launch));
    view.window().on_close_requested(|| {
        flow(Wizard::request_close);
        CloseRequestResponse::KeepWindowShown
    });
}

/// The wizard action of a footer button, as `SetupWindow` numbers them.
fn footer_action(i: i32) -> Option<Action> {
    match i {
        0 => Some(Action::Cancel),
        1 => Some(Action::Back),
        2 => Some(Action::Next),
        _ => None,
    }
}

/// A Slint index as a Rust index; a negative value cannot come from the window.
fn index(i: i32) -> usize {
    usize::try_from(i).unwrap_or(usize::MAX)
}

/// Hides the window, stops the wizard and reports the result. Runs once; the event loop ends
/// after it, so the process can exit.
fn finish() {
    let Some((wizard, done)) = with_open(|o| {
        if let Err(e) = o.view.hide() {
            log::error("SETUP", &format!("hide: {e}"));
        }
        (Rc::clone(&o.wizard), o.done.take())
    }) else {
        return;
    };
    let Some(done) = done else {
        return;
    };
    // May block while an install cancels; the window is already hidden.
    wizard.shutdown();
    let _ = done.send(wizard.succeeded());
    let _ = slint::quit_event_loop();
}

/// A list model over `items`.
fn model_of<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// A colour from the `(r, g, b, a)` tuple the scene carries.
fn argb(c: (u8, u8, u8, u8)) -> Color {
    Color::from_argb_u8(c.3, c.0, c.1, c.2)
}
