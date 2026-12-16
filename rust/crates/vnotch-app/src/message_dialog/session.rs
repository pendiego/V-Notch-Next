//! The message box's window on Slint: created on first use and kept hidden between uses. Everything here runs on the
//! `vnotch-slint` thread; `show` reaches it through `runtime::post`.

use std::cell::RefCell;
#[cfg(windows)]
use std::ffi::c_void;
use std::rc::Rc;

use slint::{CloseRequestResponse, ComponentHandle, LogicalSize};
#[cfg(windows)]
use slint::{PhysicalPosition, WindowPosition};

use super::model::{self, Answer, Buttons};
use super::{Spec, fill};
use crate::log;
use crate::slint_ui::generated::{MessageDialogBridge, MessageDialogWindow};
use crate::slint_ui::open_fade::OpenFade;
#[cfg(windows)]
use crate::slint_ui::native;
#[cfg(windows)]
use crate::spotlight_ui::place::{self, Target};

const TAG: &str = "DIALOG";
/// Duration of the box's enter motion.
const OPEN_MS: f64 = 180.0;

thread_local! {
    /// The box, created on the first use and kept until the Slint loop ends.
    static DIALOG: RefCell<Option<Rc<Dialog>>> = const { RefCell::new(None) };
}

struct Dialog {
    view: MessageDialogWindow,
    /// The open box's buttons and the callback waiting for its answer; `None` while the box is hidden.
    pending: RefCell<Option<(Buttons, Box<dyn FnOnce(Answer)>)>>,
    fade: OpenFade,
}

/// Opens a box for `spec`; `on_answer` runs with the answer when the user chooses one.
pub(super) fn show(spec: Spec, on_answer: Box<dyn FnOnce(Answer)>) {
    let Some(dialog) = ensure() else {
        on_answer(Answer::Failed);
        return;
    };
    let replaced = dialog.pending.borrow_mut().take();
    if let Some((_, old)) = replaced {
        old(Answer::Dismissed);
    }
    crate::slint_ui::sync_theme(&dialog.view);
    fill(&dialog.view, &spec);
    let height = dialog.view.get_panel_height();
    dialog
        .view
        .window()
        .set_size(LogicalSize::new(model::WIDTH, height));
    *dialog.pending.borrow_mut() = Some((spec.buttons, on_answer));
    #[cfg(windows)]
    {
        let target = Target::under_pointer();
        let work = &target.work;
        let (x, y) = model::centre(
            (work.left, work.top, work.right, work.bottom),
            (
                (model::WIDTH * target.scale).round() as i32,
                (height * target.scale).round() as i32,
            ),
        );
        dialog
            .view
            .window()
            .set_position(WindowPosition::Physical(PhysicalPosition::new(x, y)));
    }
    let weak = dialog.view.as_weak();
    dialog.fade.play(OPEN_MS, move |p| {
        if let Some(view) = weak.upgrade() {
            view.set_open_progress(p);
        }
    });
    if let Err(e) = dialog.view.show() {
        log::error(TAG, &format!("show: {e}"));
        let failed = dialog.pending.borrow_mut().take();
        if let Some((_, on_answer)) = failed {
            on_answer(Answer::Failed);
        }
        return;
    }
    #[cfg(windows)]
    {
        let hwnd = native::native_handle(dialog.view.window());
        if hwnd.is_null() {
            native::when_native(dialog.view.as_weak(), TAG, |hwnd| {
                if let Some(dialog) = DIALOG.with(|cell| cell.borrow().clone()) {
                    front(&dialog.view, hwnd);
                }
            });
        } else {
            front(&dialog.view, hwnd);
        }
    }
    dialog.view.invoke_focus_dialog();
}

/// The box, creating it on first use; `None` when it cannot be created.
fn ensure() -> Option<Rc<Dialog>> {
    if let Some(dialog) = DIALOG.with(|cell| cell.borrow().clone()) {
        return Some(dialog);
    }
    match create() {
        Ok(dialog) => {
            DIALOG.with(|cell| *cell.borrow_mut() = Some(Rc::clone(&dialog)));
            Some(dialog)
        }
        Err(e) => {
            log::error(TAG, &e);
            None
        }
    }
}

fn create() -> Result<Rc<Dialog>, String> {
    let view = MessageDialogWindow::new().map_err(|e| format!("dialog could not open: {e}"))?;
    crate::slint_ui::sync_theme(&view);
    let dialog = Rc::new(Dialog {
        view,
        pending: RefCell::new(None),
        fade: OpenFade::default(),
    });
    wire(&dialog);
    Ok(dialog)
}

/// Connects the box's buttons and keys to its answer.
fn wire(dialog: &Rc<Dialog>) {
    let bridge = dialog.view.global::<MessageDialogBridge<'_>>();
    let weak = Rc::downgrade(dialog);
    bridge.on_answer({
        let weak = weak.clone();
        move |code| {
            if let Some(dialog) = weak.upgrade() {
                finish(&dialog, Answer::from_button(code));
            }
        }
    });
    dialog.view.window().on_close_requested({
        let weak = weak.clone();
        move || {
            if let Some(dialog) = weak.upgrade() {
                finish(&dialog, Answer::from_close());
            }
            CloseRequestResponse::KeepWindowShown
        }
    });
    bridge.on_key(move |code| {
        let Some(dialog) = weak.upgrade() else {
            return false;
        };
        let buttons = dialog
            .pending
            .borrow()
            .as_ref()
            .map(|(buttons, _)| *buttons);
        let Some(answer) = buttons.and_then(|buttons| model::key_answer(buttons, code)) else {
            return false;
        };
        finish(&dialog, answer);
        true
    });
}

/// Hides the box and hands `answer` to the waiting callback.
fn finish(dialog: &Dialog, answer: Answer) {
    let pending = dialog.pending.borrow_mut().take();
    if let Err(e) = dialog.view.hide() {
        log::error(TAG, &format!("hide: {e}"));
    }
    if let Some((_, on_answer)) = pending {
        on_answer(answer);
    }
}

/// Dresses the native window as a tool window kept on top and gives it the foreground.
#[cfg(windows)]
fn front(view: &MessageDialogWindow, hwnd: *mut c_void) {
    place::apply_styles(hwnd);
    place::bring_to_front(hwnd);
    view.invoke_focus_dialog();
}
