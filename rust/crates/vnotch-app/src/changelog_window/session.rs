//! The What's New window on Slint: the window, its callbacks and the state it shows. Everything here
//! runs on the `vnotch-slint` thread, which owns the window; other threads reach it through
//! `runtime::post`.

use std::cell::RefCell;
use std::time::Duration;

use slint::{
    CloseRequestResponse, ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak,
};
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_RESTORE, SetForegroundWindow, ShowWindow};

use vnotch_core::updater::{NoteBlockKind, NoteTone};

use super::model::Scene;
use super::page::WhatsNew;
use crate::i18n;
use crate::log;
use crate::slint_ui::generated::{NoteBlockItem, WhatsNewBridge, WhatsNewWindow};
use crate::slint_ui::native;
use crate::updates::UpdateService;

const TAG: &str = "WHATSNEW";
/// How often the open window pumps the update service and refreshes what it shows.
const TICK: Duration = Duration::from_millis(100);

thread_local! {
    /// The open window, if any. A closed one stays until [`drop_closed`] runs on a later turn.
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// The open window and what it shows.
struct Open {
    page: WhatsNew,
    view: WhatsNewWindow,
    shown: Scene,
    /// Drives the periodic refresh. Held here: dropping it stops the timer.
    _tick: Timer,
    /// The window was hidden; it is dropped on a later turn.
    closed: bool,
}

/// Shows the What's New window, or brings the open one forward.
pub(super) fn show(service: &'static UpdateService, local_only: bool) {
    let open = OPEN.with(|cell| {
        cell.borrow()
            .as_ref()
            .filter(|o| !o.closed)
            .map(|o| o.view.as_weak())
    });
    match open {
        Some(weak) => bring_forward(weak),
        None => create(service, local_only),
    }
}

/// Shows an open window again and raises its native window.
fn bring_forward(weak: Weak<WhatsNewWindow>) {
    if let Some(view) = weak.upgrade()
        && let Err(e) = view.show()
    {
        log::error(TAG, &format!("show: {e}"));
        return;
    }
    #[cfg(windows)]
    native::when_native(weak, TAG, raise);
    log::info(TAG, "window already open; brought to front");
}

/// Restores and foregrounds the native window of an open What's New window.
#[cfg(windows)]
fn raise(hwnd: HWND) {
    // SAFETY: `hwnd` is the live native handle handed over by `native::when_native`.
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}

/// Creates the window over a new page, shows it and starts its refresh timer.
fn create(service: &'static UpdateService, local_only: bool) {
    let Some(open) = build(service, local_only) else {
        return;
    };
    let weak = open.view.as_weak();
    let replaced = OPEN.with(|cell| cell.replace(Some(open)));
    drop(replaced);
    native::when_native(weak, TAG, native::dress);
    log::info(TAG, "window opened");
}

/// Builds the window over a new page, wires it and shows it; `None` when it cannot open.
fn build(service: &'static UpdateService, local_only: bool) -> Option<Open> {
    let view = match WhatsNewWindow::new() {
        Ok(view) => view,
        Err(e) => {
            log::error(TAG, &format!("window could not open: {e}"));
            return None;
        }
    };
    crate::slint_ui::sync_accent(&view);
    let page = WhatsNew::new(service, local_only);
    let shown = page.scene();
    apply(&view, &shown);
    view.set_window_title(i18n::tr("changelog.windowTitle").into());
    wire(&view);
    if let Err(e) = view.show() {
        log::error(TAG, &format!("window could not show: {e}"));
        return None;
    }
    Some(Open {
        page,
        view,
        shown,
        _tick: refresh_timer(),
        closed: false,
    })
}

/// The timer that pumps the update service and refreshes the open window.
fn refresh_timer() -> Timer {
    let tick = Timer::default();
    tick.start(TimerMode::Repeated, TICK, || {
        act(|o| {
            o.page.tick();
            push(o);
        });
    });
    tick
}

/// Connects the window's callbacks to the open page.
fn wire(view: &WhatsNewWindow) {
    let bridge = view.global::<WhatsNewBridge<'_>>();
    bridge.on_update(|| {
        act(|o| {
            if o.page.install() {
                finish(o);
            } else {
                push(o);
            }
        });
    });
    bridge.on_newer(|| {
        act(|o| {
            o.page.newer();
            push(o);
        });
    });
    bridge.on_older(|| {
        act(|o| {
            o.page.older();
            push(o);
        });
    });
    view.on_close_requested(|| act(finish));
    view.window().on_close_requested(|| {
        act(finish);
        CloseRequestResponse::KeepWindowShown
    });
}

/// Sets every property of the window from `scene`.
pub(super) fn apply(view: &WhatsNewWindow, scene: &Scene) {
    view.set_heading(scene.title.as_str().into());
    view.set_subtitle(scene.subtitle.as_str().into());
    view.set_update_visible(scene.update_visible);
    view.set_update_label(scene.update_label.as_str().into());
    view.set_update_enabled(scene.update_enabled);
    view.set_status(scene.status.as_str().into());
    view.set_message(scene.message.as_str().into());
    view.set_version(scene.version.as_str().into());
    view.set_prerelease(scene.prerelease);
    let badges: Vec<SharedString> = scene.badges.iter().map(|b| b.as_str().into()).collect();
    view.set_badges(ModelRc::new(VecModel::from(badges)));
    view.set_date(scene.date.as_str().into());
    let note_blocks: Vec<NoteBlockItem> = scene
        .note_blocks
        .iter()
        .map(|block| NoteBlockItem {
            kind: match block.kind {
                NoteBlockKind::Heading => 0,
                NoteBlockKind::Bullet => 1,
                NoteBlockKind::Paragraph => 2,
            },
            tone: match block.tone {
                NoteTone::Neutral => 0,
                NoteTone::Accent => 1,
                NoteTone::Ok => 2,
                NoteTone::Warn => 3,
                NoteTone::Danger => 4,
            },
            text: block.text.as_str().into(),
        })
        .collect();
    view.set_note_blocks(ModelRc::new(VecModel::from(note_blocks)));
    view.set_has_list(scene.has_list);
    view.set_counter(scene.counter.as_str().into());
    view.set_newer_enabled(scene.newer_enabled);
    view.set_older_enabled(scene.older_enabled);
    view.set_close_label(i18n::tr("changelog.close").into());
}

/// Pushes the page's scene to the window, only when it changed: an idle tick must not reset what
/// the window shows.
fn push(o: &mut Open) {
    let scene = o.page.scene();
    if scene != o.shown {
        apply(&o.view, &scene);
        o.shown = scene;
    }
}

/// Hides the window, then drops it on a later turn: a callback must not drop the window it runs in.
fn finish(o: &mut Open) {
    if o.closed {
        return;
    }
    o.closed = true;
    if let Err(e) = o.view.hide() {
        log::error(TAG, &format!("hide: {e}"));
    }
    log::info(TAG, "window closed");
    Timer::single_shot(Duration::ZERO, drop_closed);
}

/// Drops the window if it is still closed (a show may have replaced it already).
fn drop_closed() {
    let dropped = OPEN.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_some_and(|o| o.closed) {
            slot.take()
        } else {
            None
        }
    });
    drop(dropped);
}

/// Closes the window at process exit.
pub(crate) fn close_for_shutdown() {
    act(finish);
}

/// Runs `f` on the open window, unless there is none, it is closed, or it is in use by a callback
/// that is still running.
fn act(f: impl FnOnce(&mut Open)) {
    let _ = OPEN.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        slot.as_mut().filter(|o| !o.closed).map(f)
    });
}
