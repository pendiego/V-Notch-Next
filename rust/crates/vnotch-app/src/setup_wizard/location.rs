//! The install-location page: the editable path, the Browse button and the validation message.

use std::sync::mpsc::{Receiver, TryRecvError};

use windows::core::Result;

use crate::draw::{Color, DrawCx, LocalTime};
use crate::i18n;

use super::geom::{ACCENT, COL_W, COL_X, INK, LINE, RED, Rect, SURFACE, View};
use super::input::{VK_BACK, typed_text};
use super::pages;
use super::paint;
use super::system;
use super::text::{self, Face, Style};
use super::wizard::Wizard;

/// The path field.
const FIELD: Rect = Rect::new(COL_X, 104.0, COL_W, 40.0);
/// The Browse button, under the field on the right.
const BROWSE: Rect = Rect::new(COL_X + COL_W - 112.0, 152.0, 112.0, 30.0);
/// Top of the validation message.
const ERROR_Y: f32 = 192.0;
/// Width of the caret.
const CARET_W: f32 = 1.5;
/// Width given to the path text so that it never wraps.
const UNWRAPPED: f32 = COL_W * 4.0;
/// Ink of the Browse label.
const ON_ACCENT: Color = Color(255, 255, 255, 255);

/// The location page's state: the path, the message, and a folder picker in progress.
pub struct Location {
    /// The install directory as typed or picked.
    pub path: String,
    /// The validation message, when the last check failed.
    pub error: Option<String>,
    browse: Option<Receiver<Option<String>>>,
}

impl Location {
    /// The page with `path` as its directory.
    #[must_use]
    pub fn new(path: String) -> Self {
        Self {
            path,
            error: None,
            browse: None,
        }
    }

    fn start_browse(&mut self) {
        if self.browse.is_none() {
            self.browse = Some(system::browse_folder(&i18n::tr("setup.directory.headline")));
        }
    }
}

impl Wizard {
    /// Takes the folder the picker returned, once it has returned.
    pub(super) fn poll_browse(&self) {
        let mut location = self.location.borrow_mut();
        let picked = match location.browse.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(picked)) => picked,
            Some(Err(TryRecvError::Disconnected)) => None,
        };
        location.browse = None;
        if let Some(folder) = picked {
            location.path = system::installation_folder(&folder);
            location.error = None;
        }
    }
}

/// Draws the location page: its header, the path field, the Browse button and any message.
pub(super) fn draw(wiz: &Wizard, cx: &DrawCx<'_>, view: View, time: &LocalTime) -> Result<()> {
    pages::header(
        cx,
        view,
        "setup.directory.headline",
        Some("setup.directory.description"),
    )?;
    let (path, error) = {
        let location = wiz.location.borrow();
        (location.path.clone(), location.error.clone())
    };
    draw_field(cx, view, &path, time)?;
    draw_browse(cx, view)?;
    match error {
        Some(message) => {
            let style = Style::new(12.5, 17.0, Face::Semibold, RED);
            text::draw(cx, view, &message, style, (COL_X, ERROR_Y), COL_W).map(|_| ())
        }
        None => Ok(()),
    }
}

/// Draws the path field: the text, aligned to its end when too long, and a blinking caret.
fn draw_field(cx: &DrawCx<'_>, view: View, path: &str, time: &LocalTime) -> Result<()> {
    paint::outlined(cx, view, FIELD, 10.0, (LINE, SURFACE))?;
    let inner = Rect::new(
        FIELD.x + 14.0,
        FIELD.y + 8.0,
        FIELD.w - 28.0,
        FIELD.h - 16.0,
    );
    let style = Style::new(13.0, 17.0, Face::Bold, INK);
    let width = text::line_width(cx, view, path, style)?;
    let left = if width > inner.w {
        inner.right() - width
    } else {
        inner.x
    };
    paint::clipped(cx, view, inner, || {
        text::draw(cx, view, path, style, (left, inner.y), UNWRAPPED).map(|_| ())
    })?;
    if time.millisecond < 500 {
        let caret_x = (left + width).min(inner.right());
        let caret = Rect::new(caret_x, inner.y + 2.0, CARET_W, inner.h - 4.0);
        paint::fill(cx, view, caret, 0.5, INK)?;
    }
    Ok(())
}

/// Draws the Browse button with its translated label.
fn draw_browse(cx: &DrawCx<'_>, view: View) -> Result<()> {
    paint::fill(cx, view, BROWSE, 8.0, ACCENT)?;
    let label = i18n::tr("setup.directory.browse");
    let style = Style::new(13.0, 16.0, Face::Bold, ON_ACCENT).centered();
    let height = text::measure(cx, view, &label, style, BROWSE.w)?;
    let top = BROWSE.y + (BROWSE.h - height) / 2.0;
    text::draw(cx, view, &label, style, (BROWSE.x, top), BROWSE.w).map(|_| ())
}

/// Opens the folder picker when the Browse button is clicked.
pub(super) fn click(wiz: &Wizard, x: f32, y: f32) {
    if BROWSE.contains(x, y) {
        wiz.location.borrow_mut().start_browse();
    }
}

/// Edits the path: Backspace deletes, typed characters are appended.
pub(super) fn key(wiz: &Wizard, vk: u32) {
    let mut location = wiz.location.borrow_mut();
    if vk == VK_BACK {
        location.path.pop();
        location.error = None;
        return;
    }
    let typed = typed_text(vk);
    if !typed.is_empty() {
        location.path.push_str(&typed);
        location.error = None;
    }
}
