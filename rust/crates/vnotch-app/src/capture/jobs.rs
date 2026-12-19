//! The work a capture does with its pixels, on worker threads: saving and copying screenshots, copying text and
//! colours, recognising text and QR codes. Each job ends with a banner card in [`super::notice`].

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use vnotch_core::settings::model::NotchSettings;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};

use super::bitmap::Bitmap;
use super::color;
use super::naming::{self, Stamp};
use super::notice::{self, Toast, preview};
use super::{ocr, qr, screen};
use crate::banner::CardAction;
use crate::clipboard_win32::{self, Payload, WriteError};
use crate::i18n::tr;
use crate::local_time;
use crate::log;
use crate::settings_ui::live;

/// Folder name under Pictures where screenshots are saved.
const FOLDER: &str = "V-Notch";
/// Clipboard writes tried while another process holds the clipboard.
const CLIPBOARD_TRIES: u32 = 10;
/// Pause between clipboard attempts.
const CLIPBOARD_WAIT_MS: u64 = 40;
/// Characters of a result shown on its card.
const PREVIEW_CHARS: usize = 160;

/// Captures the monitor under the pointer and handles it as a screenshot.
pub fn full_screen() {
    let Some(monitor) = screen::monitor_under_cursor() else {
        return;
    };
    match screen::capture(monitor.rect) {
        Some(bitmap) => screenshot(bitmap),
        None => notice::post(Toast::new(tr("capture.screenshot.failed"), String::new())),
    }
}

/// Saves and/or copies a screenshot, as the settings say.
pub fn screenshot(bitmap: Bitmap) {
    let cfg = live::current();
    spawn(move || notice::post(screenshot_toast(&bitmap, &cfg)));
}

/// Recognises the text of `bitmap`, copies it and shows it.
pub fn ocr(bitmap: Bitmap) {
    let cfg = live::current();
    spawn(move || {
        notice::post(ocr_toast(
            ocr::recognize(&bitmap, &cfg.capture_ocr_language),
            &cfg,
        ));
    });
}

/// Recognises the text of the image file at `path`, copies it and shows it.
pub fn ocr_file(path: PathBuf) {
    let cfg = live::current();
    spawn(move || notice::post(ocr_toast(ocr::ocr_file(&path), &cfg)));
}

/// Reads the QR code of `bitmap`, copies its text and offers a link it holds.
pub fn qr(bitmap: Bitmap) {
    let cfg = live::current();
    spawn(move || notice::post(qr_toast(&bitmap, &cfg)));
}

/// Records and copies a picked colour `rgb`.
pub fn color(rgb: [u8; 3]) {
    let cfg = live::current();
    spawn(move || notice::post(color_toast(rgb, &cfg)));
}

/// Runs `job` on a short-lived worker thread so that the UI thread never waits for encoders or recognisers.
fn spawn(job: impl FnOnce() + Send + 'static) {
    if let Err(e) = thread::Builder::new().name("capture".to_owned()).spawn(job) {
        log::error("CAPTURE", &format!("worker thread: {e}"));
    }
}

/// The folder screenshots go to: the setting when it names one, else `Pictures\V-Notch`.
#[must_use]
pub fn screenshot_dir(setting: &str) -> PathBuf {
    resolve_screenshot_dir(setting, &pictures_dir())
}

/// [`screenshot_dir`] over the Pictures folder `pictures`: a relative setting is taken under it (never under the
/// process's working directory, which is wherever Windows started the app), and the quotes Explorer's "Copy as path"
/// adds are dropped.
fn resolve_screenshot_dir(setting: &str, pictures: &Path) -> PathBuf {
    let typed = setting.trim().trim_matches('"').trim();
    if typed.is_empty() {
        return pictures.join(FOLDER);
    }
    let typed = PathBuf::from(typed);
    if typed.is_absolute() {
        typed
    } else {
        pictures.join(typed)
    }
}

/// The shell's Pictures folder, or `%USERPROFILE%\Pictures` when the shell cannot say.
fn pictures_dir() -> PathBuf {
    // SAFETY: asks the shell for the Pictures folder; the buffer it returns is freed below.
    let shell = unsafe { SHGetKnownFolderPath(&FOLDERID_Pictures, KNOWN_FOLDER_FLAG(0), None) };
    if let Ok(path) = shell {
        // SAFETY: the shell returns a NUL-terminated wide string that stays valid until it is freed.
        let text = unsafe { path.to_string() };
        // SAFETY: frees the buffer the shell allocated for `path`, once.
        unsafe { CoTaskMemFree(Some(path.0.cast())) };
        if let Ok(text) = text {
            return PathBuf::from(text);
        }
    }
    std::env::var_os("USERPROFILE").map_or_else(
        || PathBuf::from("Pictures"),
        |home| PathBuf::from(home).join("Pictures"),
    )
}

/// The card for a screenshot: saved to disk, copied, both, or neither.
fn screenshot_toast(bitmap: &Bitmap, cfg: &NotchSettings) -> Toast {
    let png = match bitmap.to_png() {
        Ok(png) => png,
        Err(e) => return failed(&e),
    };
    let dir = screenshot_dir(&cfg.capture_screenshot_dir);
    let saved = cfg
        .capture_save_to_disk
        .then(|| save_png(&png, &dir))
        .transpose();
    let copied = cfg
        .capture_copy_to_clipboard
        .then(|| {
            copy_payload(&Payload {
                png: Some(png),
                private: true,
                ..Payload::default()
            })
        })
        .transpose();
    match (saved, copied) {
        (Ok(Some(path)), _) => {
            Toast::new(tr("capture.screenshot.saved"), path.display().to_string())
                .with_action(CardAction::OpenFolder(dir.display().to_string()))
        }
        (Ok(None), Ok(Some(()))) => Toast::new(tr("capture.screenshot.copied"), String::new()),
        (Err(e), _) | (_, Err(e)) => failed(&e),
        (Ok(None), Ok(None)) => Toast::new(tr("capture.nothingSaved"), String::new()),
    }
}

/// The card for a screenshot that could not be made.
fn failed(reason: &str) -> Toast {
    log::error("CAPTURE", &format!("screenshot: {reason}"));
    Toast::new(tr("capture.screenshot.failed"), reason.to_owned())
}

/// Writes `png` to a new timestamped file in `dir`, creating the folder when needed.
fn save_png(png: &[u8], dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stamp = now().ok_or("the local time is unavailable")?;
    let name = naming::unique_file_name(&naming::stem(stamp), "png", |n| dir.join(n).exists());
    let path = dir.join(name);
    fs::write(&path, png).map_err(|e| e.to_string())?;
    Ok(path)
}

/// The local wall-clock time now.
fn now() -> Option<Stamp> {
    let parts = local_time::local_parts(local_time::now_unix_sec())?;
    Some(Stamp {
        year: parts.wYear,
        month: parts.wMonth,
        day: parts.wDay,
        hour: parts.wHour,
        minute: parts.wMinute,
        second: parts.wSecond,
    })
}

/// The card for recognised text: the text is copied and its first line shown.
fn ocr_toast(result: Result<String, String>, cfg: &NotchSettings) -> Toast {
    match result {
        Ok(text) if text.trim().is_empty() => Toast::new(tr("capture.ocr.empty"), String::new()),
        Ok(text) => {
            copy_text_if(cfg, &text);
            Toast::new(tr("capture.ocr.found"), preview(&text, PREVIEW_CHARS))
        }
        Err(reason) => {
            log::error("CAPTURE", &format!("ocr: {reason}"));
            Toast::new(tr("capture.ocr.failed"), reason)
        }
    }
}

/// The card for a QR code: its text is copied; a web link is offered to open on click.
fn qr_toast(bitmap: &Bitmap, cfg: &NotchSettings) -> Toast {
    let Some(text) = qr::decode(bitmap) else {
        return Toast::new(tr("capture.qr.empty"), String::new());
    };
    copy_text_if(cfg, &text);
    let shown = preview(&text, PREVIEW_CHARS);
    if qr::is_web_link(&text) {
        return Toast::new(tr("capture.qr.link"), shown)
            .with_action(CardAction::OpenLink(text.trim().to_owned()));
    }
    Toast::new(tr("capture.qr.found"), shown)
}

/// The card for a picked colour: it is kept in the history and copied as `#RRGGBB`.
fn color_toast(rgb: [u8; 3], cfg: &NotchSettings) -> Toast {
    let mut history = color::load();
    history.push(rgb);
    if let Err(reason) = color::save(&history) {
        log::error("CAPTURE", &format!("colour history: {reason}"));
    }
    let hex = color::hex(rgb);
    copy_text_if(cfg, &hex);
    Toast::new(tr("capture.color.picked"), hex)
}

/// Copies `text` to the clipboard when the settings allow it; a failure is logged, the result still shows.
fn copy_text_if(cfg: &NotchSettings, text: &str) {
    if !cfg.capture_copy_to_clipboard {
        return;
    }
    let payload = Payload {
        text: Some(text.to_owned()),
        private: true,
        ..Payload::default()
    };
    if let Err(reason) = copy_payload(&payload) {
        log::error("CAPTURE", &format!("clipboard: {reason}"));
    }
}

/// Places `payload` on the clipboard, waiting out another process that holds it for a moment.
///
/// # Errors
/// Returns a message when the clipboard refuses the payload or stays busy.
fn copy_payload(payload: &Payload) -> Result<(), String> {
    for _ in 0..CLIPBOARD_TRIES {
        match clipboard_win32::write(payload) {
            Ok(_) => return Ok(()),
            Err(WriteError::Busy) => thread::sleep(Duration::from_millis(CLIPBOARD_WAIT_MS)),
            Err(WriteError::Failed(reason)) => return Err(reason),
        }
    }
    Err("the clipboard is busy".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_folder_is_resolved_under_pictures_unless_absolute() {
        let pictures = Path::new(r"C:\Users\me\Pictures");
        assert_eq!(
            resolve_screenshot_dir("", pictures),
            PathBuf::from(r"C:\Users\me\Pictures\V-Notch")
        );
        assert_eq!(
            resolve_screenshot_dir("Shots", pictures),
            PathBuf::from(r"C:\Users\me\Pictures\Shots")
        );
        assert_eq!(
            resolve_screenshot_dir("\"D:\\Shots\" ", pictures),
            PathBuf::from(r"D:\Shots")
        );
    }
}
