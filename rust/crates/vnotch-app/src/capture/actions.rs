//! What a click on a capture card does, and the folder button of the settings page.

use std::fs;
use std::path::Path;
use std::ptr::null;

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::jobs;
use crate::banner::CardAction;
use crate::i18n::tr;
use crate::settings_ui::{ActionCx, Notice, Tone, open_url, pick_gguf_path};
use crate::wide::wide;

/// Performs the click action of a card that was just dismissed.
pub fn run(action: CardAction) {
    match action {
        CardAction::OpenLink(url) => open_url(&url),
        CardAction::OpenFolder(path) => {
            open_folder(Path::new(&path));
        }
    }
}

/// Opens `path` in Explorer; `false` when Windows refuses.
fn open_folder(path: &Path) -> bool {
    let target = wide(&path.display().to_string());
    let verb = wide("open");
    // SAFETY: `verb` and `target` are NUL-terminated and live across the call; a null owner is allowed.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    result as isize > 32
}

/// The settings button: creates the screenshots folder if needed and opens it.
pub fn open_folder_action(cx: &mut ActionCx<'_>) -> Option<Notice> {
    let dir = jobs::screenshot_dir(&cx.draft.capture_screenshot_dir);
    let ready = fs::create_dir_all(&dir).is_ok() && open_folder(&dir);
    (!ready).then(|| Notice::new(tr("capture.folder.failed"), Tone::Error))
}

/// Extensions of the images the OCR can read, as a file dialog pattern.
const IMAGE_PATTERN: &str = "*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.tiff;*.webp";

/// The settings button: asks for an image file and recognises the text in it; `None` when the user cancels.
pub fn ocr_file_action(cx: &mut ActionCx<'_>) -> Option<Notice> {
    match pick_gguf_path(
        cx.hwnd,
        &tr("capture.ocrFile.title"),
        &tr("capture.ocrFile.filter"),
        IMAGE_PATTERN,
    ) {
        Ok(Some(path)) => {
            jobs::ocr_file(path);
            None
        }
        Ok(None) => None,
        Err(reason) => Some(Notice::new(reason, Tone::Error)),
    }
}
