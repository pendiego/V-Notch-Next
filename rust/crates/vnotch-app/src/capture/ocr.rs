//! Text recognition with the Windows OCR engine (`Windows.Media.Ocr`). The calls block, so run them on a worker thread.

use std::path::Path;

use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{HSTRING, Interface};

use super::bitmap::Bitmap;
use crate::settings_ui::live;

/// The text of `bitmap`, one line per recognised OCR line. `language` is a BCP-47 tag such as `pt-BR`; empty
/// uses the Windows user profile languages, then any installed OCR language.
///
/// # Errors
/// Returns a message when no OCR language is available, the image cannot be handed to the engine, or the
/// recognition fails.
pub fn recognize(bitmap: &Bitmap, language: &str) -> Result<String, String> {
    let _apartment = Apartment::enter()?;
    let engine = engine(language)?;
    let software = software_bitmap(bitmap)?;
    let result = engine
        .RecognizeAsync(&software)
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|e| e.to_string())?;
    let lines = result.Lines().map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    for line in &lines {
        rows.push(line.Text().map_err(|e| e.to_string())?.to_string());
    }
    Ok(rows.join("\n"))
}

/// The text of the image file at `path`, recognised in the language of the OCR setting.
///
/// # Errors
/// Returns a message when the file cannot be decoded or the recognition fails.
pub fn ocr_file(path: &Path) -> Result<String, String> {
    let image = image::open(path).map_err(|e| e.to_string())?.to_rgba8();
    recognize(
        &Bitmap::from_rgba(&image),
        &live::current().capture_ocr_language,
    )
}

/// COM initialised as multithreaded for one worker thread; uninitialised when dropped.
struct Apartment;

impl Apartment {
    /// Initialises COM on the calling thread.
    ///
    /// # Errors
    /// Returns a message when COM refuses the thread.
    fn enter() -> Result<Self, String> {
        // SAFETY: initialises COM for the calling thread; balanced by `Drop`.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self)
        } else {
            Err(format!("CoInitializeEx failed ({hr:?})"))
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful `CoInitializeEx` on this thread.
        unsafe { CoUninitialize() };
    }
}

/// The OCR engine for `language`, or the profile or installed fallbacks when it is empty.
fn engine(language: &str) -> Result<OcrEngine, String> {
    let tag = language.trim();
    if !tag.is_empty() {
        let lang = Language::CreateLanguage(&HSTRING::from(tag)).map_err(|e| e.to_string())?;
        return engine_for(&lang).ok_or_else(|| format!("OCR language {tag} is not installed"));
    }
    if let Some(engine) = OcrEngine::TryCreateFromUserProfileLanguages()
        .ok()
        .filter(|e| !e.as_raw().is_null())
    {
        return Ok(engine);
    }
    let installed = OcrEngine::AvailableRecognizerLanguages().map_err(|e| e.to_string())?;
    for lang in &installed {
        if let Some(engine) = engine_for(&lang) {
            return Ok(engine);
        }
    }
    Err("no OCR language is installed in Windows".to_owned())
}

/// The engine for one language, when Windows has its recogniser.
fn engine_for(lang: &Language) -> Option<OcrEngine> {
    OcrEngine::TryCreateFromLanguage(lang)
        .ok()
        .filter(|e| !e.as_raw().is_null())
}

/// `bitmap` as a `SoftwareBitmap` in BGRA8 for the engine.
fn software_bitmap(bitmap: &Bitmap) -> Result<SoftwareBitmap, String> {
    let writer = DataWriter::new().map_err(|e| e.to_string())?;
    writer
        .WriteBytes(bitmap.bgra())
        .map_err(|e| e.to_string())?;
    let buffer = writer.DetachBuffer().map_err(|e| e.to_string())?;
    let width = i32::try_from(bitmap.width()).map_err(|e| e.to_string())?;
    let height = i32::try_from(bitmap.height()).map_err(|e| e.to_string())?;
    SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, width, height)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        CLEARTYPE_QUALITY, CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET,
        DEFAULT_PITCH, DIB_RGB_COLORS, DT_LEFT, DT_NOCLIP, DT_NOPREFIX, DT_SINGLELINE, DeleteDC,
        DeleteObject, DrawTextW, FW_NORMAL, HDC, HFONT, OUT_DEFAULT_PRECIS, PatBlt, SelectObject,
        SetBkMode, SetTextColor, TRANSPARENT, WHITENESS,
    };

    use super::{Bitmap, recognize};
    use crate::capture::screen::bgra_info;
    use crate::wide::wide;

    /// A GDI font of `px` pixels high in Arial; the caller deletes it.
    fn test_font(px: i32) -> HFONT {
        // SAFETY: the face name is NUL-terminated and lives for the call.
        unsafe {
            CreateFontW(
                -px,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                u32::from(DEFAULT_CHARSET),
                u32::from(OUT_DEFAULT_PRECIS),
                0,
                u32::from(CLEARTYPE_QUALITY),
                u32::from(DEFAULT_PITCH),
                wide("Arial").as_ptr(),
            )
        }
    }

    /// Draws `text` in black over a white canvas of `size` pixels, in the font of `px` pixels.
    fn draw_text(dc: HDC, text: &str, px: i32, size: (i32, i32)) {
        let font = test_font(px);
        let units = wide(text);
        let mut rect = RECT {
            left: 20,
            top: 10,
            right: size.0 - 20,
            bottom: size.1 - 10,
        };
        // SAFETY: draws onto the DIB selected in `dc`; the font and `units` live for the calls.
        unsafe {
            PatBlt(dc, 0, 0, size.0, size.1, WHITENESS);
            let old_font = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0);
            DrawTextW(
                dc,
                units.as_ptr(),
                -1,
                &raw mut rect,
                DT_LEFT | DT_SINGLELINE | DT_NOCLIP | DT_NOPREFIX,
            );
            SelectObject(dc, old_font);
            DeleteObject(font);
        }
    }

    /// Renders `text` as black type on a white canvas of `width` x `height` pixels, with GDI.
    fn render_text(text: &str, px: i32, width: i32, height: i32) -> Option<Bitmap> {
        let info = bgra_info(width, height);
        let mut bits: *mut c_void = null_mut();
        // SAFETY: a memory DC for the test canvas; deleted below.
        let dc = unsafe { CreateCompatibleDC(null_mut()) };
        // SAFETY: a top-down 32-bit DIB section; `bits` addresses its pixels until it is deleted below.
        let dib = unsafe {
            CreateDIBSection(
                dc,
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut bits,
                null_mut(),
                0,
            )
        };
        if dib.is_null() || bits.is_null() {
            // SAFETY: the DC was created above and is not used again.
            unsafe { DeleteDC(dc) };
            return None;
        }
        // SAFETY: selects the DIB into our DC; the previous object is restored before deletion.
        let old = unsafe { SelectObject(dc, dib) };
        draw_text(dc, text, px, (width, height));
        let len = usize::try_from(width * height * 4).ok()?;
        // SAFETY: `bits` addresses width*height*4 bytes of the DIB, alive until deleted below; copied out first.
        let pixels = unsafe { std::slice::from_raw_parts(bits.cast::<u8>(), len) }.to_vec();
        // SAFETY: the DIB is no longer selected or used.
        unsafe {
            SelectObject(dc, old);
            DeleteObject(dib);
            DeleteDC(dc);
        }
        let mut bitmap = Bitmap::from_bgra(
            u32::try_from(width).ok()?,
            u32::try_from(height).ok()?,
            pixels,
        )?;
        bitmap.make_opaque();
        Some(bitmap)
    }

    #[test]
    #[ignore = "needs an installed Windows OCR language; run with --ignored"]
    fn recognises_text_rendered_with_gdi() {
        let bitmap = render_text("HELLO WORLD 2026", 48, 900, 120).expect("GDI canvas");
        let text = recognize(&bitmap, "").expect("OCR runs");
        assert_eq!(text, "HELLO WORLD 2026");
    }

    #[test]
    #[ignore = "needs an installed Windows OCR language; run with --ignored"]
    fn reads_an_image_file() {
        let png = render_text("HELLO WORLD 2026", 48, 900, 120)
            .expect("GDI canvas")
            .to_png()
            .expect("encodes");
        let path = std::env::temp_dir().join("vnotch-ocr-test.png");
        std::fs::write(&path, png).expect("writes the test image");
        let text = super::ocr_file(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(text, Ok("HELLO WORLD 2026".to_owned()));
    }
}
