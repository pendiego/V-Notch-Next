//! Message boxes drawn in Slint in place of the native message box. [`model`] holds the buttons and answers (pure,
//! unit-tested); [`session`] is the window on the `vnotch-slint` thread, laid out in `ui/dialog/message_dialog.slint`.

mod model;
#[cfg(windows)]
mod session;

use std::path::Path;

pub use model::{Answer, Buttons};

use crate::i18n;
use crate::settings_ui::live;
use crate::slint_ui::generated::MessageDialogWindow;
use crate::slint_ui::offscreen;

/// What a box says and which buttons it offers.
#[derive(Clone, Debug)]
pub struct Spec {
    pub title: String,
    pub body: String,
    pub buttons: Buttons,
    /// Yes and No captions for a `YesNo` box; the stock ones when `None`.
    pub labels: Option<(String, String)>,
}

impl Spec {
    /// A notice with a single OK button.
    #[must_use]
    pub fn ok(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            buttons: Buttons::Ok,
            labels: None,
        }
    }

    /// A question whose two buttons carry `yes` and `no` captions.
    #[must_use]
    pub fn yes_no(
        title: impl Into<String>,
        body: impl Into<String>,
        yes: impl Into<String>,
        no: impl Into<String>,
    ) -> Self {
        Self {
            buttons: Buttons::YesNo,
            labels: Some((yes.into(), no.into())),
            ..Self::ok(title, body)
        }
    }
}

/// Opens a box for `spec` from any thread; `on_answer` runs once with the answer, on the Slint thread, or with
/// [`Answer::Failed`] when the box could not be shown (on the calling thread if the Slint loop is not running).
#[cfg(windows)]
pub fn show(spec: Spec, on_answer: impl FnOnce(Answer) + Send + 'static) {
    use std::sync::{Arc, Mutex};
    type Callback = Box<dyn FnOnce(Answer) + Send>;
    let slot: Arc<Mutex<Option<Callback>>> = Arc::new(Mutex::new(Some(Box::new(on_answer))));
    let posted = Arc::clone(&slot);
    let result = crate::slint_ui::runtime::try_post(move || {
        let callback = posted.lock().ok().and_then(|mut slot| slot.take());
        if let Some(callback) = callback {
            session::show(spec, callback);
        }
    });
    if let Err(e) = result {
        crate::log::error("DIALOG", &format!("not shown: {e}"));
        let callback = slot.lock().ok().and_then(|mut slot| slot.take());
        if let Some(callback) = callback {
            callback(Answer::Failed);
        }
    }
}

/// Puts `spec`'s texts and buttons into the window.
fn fill(view: &MessageDialogWindow, spec: &Spec) {
    view.set_title_text(spec.title.as_str().into());
    view.set_body_text(spec.body.as_str().into());
    view.set_yes_no(spec.buttons == Buttons::YesNo);
    let (yes, no) = spec
        .labels
        .clone()
        .unwrap_or_else(|| (i18n::tr("dialog.yes"), i18n::tr("dialog.no")));
    view.set_ok_label(i18n::tr("dialog.ok").into());
    view.set_yes_label(yes.into());
    view.set_no_label(no.into());
}

/// Renders a sample box offscreen to a PNG at `scale`, for `--snapshot-window dialog`.
///
/// # Errors
/// Returns a message when the window cannot be created, drawn or saved.
pub fn write_snapshot(path: &Path, scale: f32, buttons: Buttons) -> Result<(), String> {
    i18n::init(&live::current().language);
    let window = offscreen::install()?;
    let view = MessageDialogWindow::new().map_err(|e| format!("window: {e}"))?;
    crate::slint_ui::sync_accent(&view);
    let title = i18n::tr("integrity.warningTitle");
    let body = i18n::tr_with(
        "integrity.untrustedSource",
        &["https://example.com/setup.exe"],
    );
    let spec = match buttons {
        Buttons::Ok => Spec::ok(title, body),
        Buttons::YesNo => Spec::yes_no(
            title,
            body,
            i18n::tr("integrity.openOfficialRepo"),
            i18n::tr("integrity.ignore"),
        ),
    };
    fill(&view, &spec);
    view.set_backdrop(slint::Color::from_rgb_u8(0x55, 0x55, 0x60));
    let size = (model::WIDTH, view.get_panel_height());
    offscreen::render_png(&window, &view, size, scale, path)
}
