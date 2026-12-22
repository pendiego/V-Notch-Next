//! Win32 clipboard access for the Clipboard page: reading the current clipboard as a
//! [`ClipboardCapture`], writing a stored entry back, and the history privacy markers.

use std::io::Cursor;
#[cfg(windows)]
use std::path::Path;
use std::ptr::null_mut;
#[cfg(windows)]
use std::sync::LazyLock;
use std::sync::atomic::{AtomicPtr, Ordering};

use image::{ImageFormat, RgbaImage};
use vnotch_core::clipboard::model::ClipboardCapture;
#[cfg(windows)]
use vnotch_core::clipboard::model::UtcTicks;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HWND};
#[cfg(windows)]
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
#[cfg(windows)]
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

#[cfg(windows)]
use crate::clipboard_feed::naming::is_temporary_screenshot;
#[cfg(windows)]
use crate::ticks::now_ticks;
#[cfg(windows)]
use crate::wide::wide;

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;
const GMEM_MOVEABLE: u32 = 0x0002;
const BI_RGB: u32 = 0;
const BI_BITFIELDS: u32 = 3;
const BI_ALPHABITFIELDS: u32 = 6;
/// Longest text captured, in UTF-16 code units (`MaxTextCaptureChars`).
const MAX_TEXT_UNITS: usize = 10 * 1024 * 1024;
/// Longest HTML or RTF captured, in UTF-16 code units (`MaxRichTextCaptureChars`).
const MAX_RICH_UNITS: usize = 2 * 1024 * 1024;
/// Largest bitmap captured, in pixels.
const MAX_IMAGE_PIXELS: u64 = 32_000_000;
const DROPFILES_HEADER: usize = 20;
const CF_HTML_PREFIX: &str = "<html><body>\r\n<!--StartFragment-->";
const CF_HTML_SUFFIX: &str = "<!--EndFragment-->\r\n</body></html>";

/// The notch window, owner of everything this process places on the clipboard.
static OWNER: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

/// Registered clipboard formats used by the history.
#[cfg(windows)]
struct Formats {
    html: u32,
    rtf: u32,
    png: u32,
    exclude_monitor: u32,
    viewer_ignore: u32,
    can_include_history: u32,
    can_upload_cloud: u32,
}

#[cfg(windows)]
static FORMATS: LazyLock<Formats> = LazyLock::new(|| Formats {
    html: register("HTML Format"),
    rtf: register("Rich Text Format"),
    png: register("PNG"),
    exclude_monitor: register("ExcludeClipboardContentFromMonitorProcessing"),
    viewer_ignore: register("Clipboard Viewer Ignore"),
    can_include_history: register("CanIncludeInClipboardHistory"),
    can_upload_cloud: register("CanUploadToCloudClipboard"),
});

/// The id of a registered clipboard format such as `HTML Format`.
#[cfg(windows)]
pub(crate) fn register(name: &str) -> u32 {
    let name = wide(name);
    // SAFETY: `name` is NUL-terminated and outlives the call.
    unsafe { RegisterClipboardFormatW(name.as_ptr()) }
}

/// Records the notch window as the owner of later clipboard writes.
pub(crate) fn set_owner(hwnd: *mut core::ffi::c_void) {
    OWNER.store(hwnd, Ordering::Release);
}

/// The notch window, or null before it registered.
pub(crate) fn owner() -> *mut core::ffi::c_void {
    OWNER.load(Ordering::Acquire)
}

/// Which payload kinds the capture settings allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "mirrors the three independent capture toggles of the settings"
)]
pub struct CaptureKinds {
    /// Plain text, HTML and RTF.
    pub text: bool,
    /// Bitmaps.
    pub images: bool,
    /// File and folder drops.
    pub files: bool,
}

/// The clipboard sequence number; this platform has no clipboard yet.
#[cfg(not(windows))]
#[must_use]
pub fn sequence() -> u32 {
    0
}

/// The clipboard sequence number; it changes whenever the clipboard content changes.
#[cfg(windows)]
#[must_use]
pub fn sequence() -> u32 {
    // SAFETY: plain query with no pointers.
    unsafe { GetClipboardSequenceNumber() }
}

/// An open clipboard, closed on drop.
#[cfg(windows)]
struct Opened;

#[cfg(windows)]
impl Opened {
    /// Opens the clipboard once for `owner`; `None` while another process holds it.
    fn try_open(owner: HWND) -> Option<Self> {
        // SAFETY: `owner` is null or the live notch window; the clipboard is closed in `Drop`.
        (unsafe { OpenClipboard(owner) } != 0).then_some(Self)
    }
}

#[cfg(windows)]
impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: this value exists only while the clipboard is open on this thread.
        unsafe {
            CloseClipboard();
        }
    }
}

#[cfg(windows)]
fn is_available(format: u32) -> bool {
    // SAFETY: plain query with no pointers.
    unsafe { IsClipboardFormatAvailable(format) != 0 }
}

/// Copies the bytes of a clipboard format; the clipboard must be open.
#[cfg(windows)]
fn read_bytes(format: u32) -> Option<Vec<u8>> {
    if !is_available(format) {
        return None;
    }
    // SAFETY: the clipboard is open on this thread; the handle is owned by the clipboard.
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return None;
    }
    hglobal_bytes(handle)
}

/// Decodes little-endian UTF-16 up to the first NUL.
pub(crate) fn utf16_text(bytes: &[u8]) -> String {
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Decodes UTF-8 up to the first NUL.
pub(crate) fn utf8_text(bytes: &[u8]) -> String {
    let len = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..len]).into_owned()
}

/// Whether the producer asked for the content to stay out of clipboard history.
#[cfg(windows)]
fn is_excluded_from_history() -> bool {
    let f = &*FORMATS;
    if is_available(f.exclude_monitor) || is_available(f.viewer_ignore) {
        return true;
    }
    if !is_available(f.can_include_history) {
        return false;
    }
    // Fail closed: an unreadable marker excludes the content, as the C# monitor does.
    match read_bytes(f.can_include_history) {
        Some(bytes) if bytes.len() >= 4 => {
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 0
        }
        _ => true,
    }
}

/// Copies the bytes of an `HGLOBAL`.
#[cfg(windows)]
pub(crate) fn hglobal_bytes(handle: *mut std::ffi::c_void) -> Option<Vec<u8>> {
    // SAFETY: the caller owns `handle` for the duration of the call; it is only read between
    // `GlobalLock` and `GlobalUnlock`.
    unsafe {
        let ptr = GlobalLock(handle).cast::<u8>();
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr, GlobalSize(handle)).to_vec();
        GlobalUnlock(handle);
        Some(bytes)
    }
}

/// Decodes a `DROPFILES` payload into paths.
pub(crate) fn parse_drop_files(bytes: &[u8]) -> Vec<String> {
    let Some(header) = bytes.get(..DROPFILES_HEADER) else {
        return Vec::new();
    };
    let offset = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
    let wide_names = u32::from_le_bytes([header[16], header[17], header[18], header[19]]) != 0;
    let Some(list) = bytes.get(offset..) else {
        return Vec::new();
    };
    if wide_names {
        let (pairs, _) = list.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        units
            .split(|&unit| unit == 0)
            .take_while(|part| !part.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    } else {
        list.split(|&b| b == 0)
            .take_while(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect()
    }
}

/// Width and height of a PNG from its `IHDR` chunk.
fn png_dimensions(png: &[u8]) -> Option<(u64, u64)> {
    let field = |at: usize| -> Option<u64> {
        Some(u64::from(u32::from_be_bytes(
            png.get(at..at + 4)?.try_into().ok()?,
        )))
    };
    (png.get(12..16)? == b"IHDR").then_some(())?;
    Some((field(16)?, field(20)?))
}

/// Whether `png` is a PNG of at most [`MAX_IMAGE_PIXELS`] pixels.
pub(crate) fn png_within_limit(png: &[u8]) -> bool {
    png.starts_with(b"\x89PNG\r\n\x1a\n")
        && png_dimensions(png).is_some_and(|(w, h)| w > 0 && h > 0 && w * h <= MAX_IMAGE_PIXELS)
}

/// Width and height declared by a DIB header; the height is negative for top-down rows.
fn dib_dimensions(dib: &[u8]) -> Option<(u64, u64)> {
    let width = i32::from_le_bytes(dib.get(4..8)?.try_into().ok()?);
    let height = i32::from_le_bytes(dib.get(8..12)?.try_into().ok()?);
    Some((
        u64::from(width.unsigned_abs()),
        u64::from(height.unsigned_abs()),
    ))
}

/// Wraps a `CF_DIB`/`CF_DIBV5` payload in a BMP file header so the image crate can decode it.
fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?))
    };
    let header_size = u32_at(0)? as usize;
    if header_size < 40 {
        return None;
    }
    let bit_count = usize::from(u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?));
    let compression = u32_at(16)?;
    let colors_used = u32_at(32)? as usize;
    let masks = match (header_size, compression) {
        (40, BI_BITFIELDS) => 12,
        (40, BI_ALPHABITFIELDS) => 16,
        _ => 0,
    };
    let palette = if bit_count <= 8 {
        let entries = if colors_used == 0 {
            1 << bit_count
        } else {
            colors_used
        };
        entries * 4
    } else {
        0
    };
    let pixel_offset = 14 + header_size + masks + palette;
    let file_size = u32::try_from(14 + dib.len()).ok()?;
    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&u32::try_from(pixel_offset).ok()?.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

/// Decodes a bitmap clipboard payload to PNG bytes; `Err` when it is over [`MAX_IMAGE_PIXELS`].
pub(crate) fn dib_to_png(dib: &[u8]) -> Result<Option<Vec<u8>>, TooLarge> {
    let Some((width, height)) = dib_dimensions(dib) else {
        return Ok(None);
    };
    if width * height > MAX_IMAGE_PIXELS {
        return Err(TooLarge);
    }
    let Some(bmp) = dib_to_bmp(dib) else {
        return Ok(None);
    };
    let reader = image::ImageReader::with_format(Cursor::new(&bmp), ImageFormat::Bmp);
    Ok(reader
        .decode()
        .ok()
        .and_then(|image| encode_png(&image.to_rgba8())))
}

fn encode_png(rgba: &RgbaImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    rgba.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .ok()?;
    Some(out)
}

/// A payload over the capture limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLarge;

/// Leaf name and image path of the process that owns the clipboard (or, without an owner, the
/// foreground window); empty when unknown.
#[cfg(windows)]
fn clipboard_source() -> (String, String) {
    // SAFETY: plain queries; the windows are only inspected for their process, never messaged.
    let mut window: HWND = unsafe { GetClipboardOwner() };
    if window.is_null() {
        // SAFETY: plain query.
        window = unsafe { GetForegroundWindow() };
    }
    if window.is_null() {
        return (String::new(), String::new());
    }
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out-pointer for the call.
    unsafe {
        GetWindowThreadProcessId(window, &raw mut pid);
    }
    let Some(path) = process_image_path(pid) else {
        return (String::new(), String::new());
    };
    let name = Path::new(&path)
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    (name, path)
}

#[cfg(windows)]
fn process_image_path(pid: u32) -> Option<String> {
    // SAFETY: opening a process for limited query; the handle is closed below.
    let handle: HANDLE = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut len = u32::try_from(buf.len()).ok()?;
    // SAFETY: `buf` and `len` describe a writable buffer of `len` UTF-16 units.
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &raw mut len) };
    // SAFETY: `handle` came from `OpenProcess` above and is closed exactly once.
    unsafe {
        CloseHandle(handle);
    }
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

/// The outcome of one attempt to read the clipboard.
#[derive(Debug)]
pub enum Read {
    /// Another process holds the clipboard; try again shortly.
    Busy,
    /// Nothing to store: no allowed payload, or the producer excluded it from history.
    Skip,
    /// A payload is over the capture limits (`clipboard.readError`).
    TooLarge,
    /// The content to store.
    Capture(Box<ClipboardCapture>),
}

/// The clipboard snapshot; this platform has no clipboard yet.
#[cfg(not(windows))]
#[must_use]
pub fn read_capture(_kinds: CaptureKinds) -> Read {
    Read::Skip
}

/// Reads the clipboard once, honouring the kinds the settings allow (`ReadSnapshot`).
#[cfg(windows)]
#[must_use]
pub fn read_capture(kinds: CaptureKinds) -> Read {
    if !(kinds.text || kinds.images || kinds.files) {
        return Read::Skip;
    }
    let Some(_open) = Opened::try_open(null_mut()) else {
        return Read::Busy;
    };
    if is_excluded_from_history() {
        return Read::Skip;
    }
    match read_payload(kinds) {
        Ok(Some(capture)) => Read::Capture(Box::new(capture)),
        Ok(None) => Read::Skip,
        Err(TooLarge) => Read::TooLarge,
    }
}

/// Files, bitmap and text of the open clipboard, filtered by `kinds`.
#[cfg(windows)]
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
fn read_payload(kinds: CaptureKinds) -> Result<Option<ClipboardCapture>, TooLarge> {
    let has_files = is_available(CF_HDROP);
    if has_files && !kinds.files && !kinds.images {
        return Ok(None);
    }
    let mut paths = read_file_paths();
    let screenshot = paths.len() == 1 && is_temporary_screenshot(&paths[0]);
    let has_image = (paths.is_empty() || screenshot) && is_bitmap_available();
    if has_image && !kinds.images {
        return Ok(None);
    }
    let image_png = if has_image { read_png_or_dib()? } else { None };
    if screenshot && image_png.is_some() {
        paths.clear();
    }
    if !paths.is_empty() && !kinds.files {
        return Ok(None);
    }
    let (text, html, rtf) = read_text_fields(kinds.text)?;
    if paths.is_empty()
        && image_png.is_none()
        && text.is_empty()
        && html.is_empty()
        && rtf.is_empty()
    {
        return Ok(None);
    }
    let (source_app, source_executable) = clipboard_source();
    Ok(Some(ClipboardCapture {
        copied_utc: UtcTicks(now_ticks()),
        text,
        html,
        rtf,
        source_app,
        source_executable,
        file_paths: paths,
        image_png,
        ..ClipboardCapture::default()
    }))
}

/// The file paths on the clipboard; this platform has no clipboard yet.
#[cfg(not(windows))]
#[must_use]
pub fn current_files() -> Option<Vec<String>> {
    None
}

/// The current clipboard file paths, or `None` if the clipboard cannot be opened or its file data read.
#[cfg(windows)]
#[must_use]
pub fn current_files() -> Option<Vec<String>> {
    let _open = Opened::try_open(null_mut())?;
    if !is_available(CF_HDROP) {
        return Some(Vec::new());
    }
    read_bytes(CF_HDROP).map(|bytes| parse_drop_files(&bytes))
}

/// Whether the clipboard holds text, without opening it; this platform has no clipboard yet.
#[cfg(not(windows))]
#[must_use]
pub fn has_text() -> bool {
    false
}

/// Whether the clipboard holds text (`CF_UNICODETEXT`), without opening it.
#[cfg(windows)]
#[must_use]
pub fn has_text() -> bool {
    is_available(CF_UNICODETEXT)
}

/// The clipboard text; this platform has no clipboard yet.
#[cfg(not(windows))]
#[must_use]
pub fn plain_text() -> Option<String> {
    None
}

/// The clipboard's text as `CF_UNICODETEXT` alone, without any other format; `None` when it holds no
/// text or the clipboard is busy.
#[cfg(windows)]
#[must_use]
pub fn plain_text() -> Option<String> {
    let _open = Opened::try_open(null_mut())?;
    let text = read_bytes(CF_UNICODETEXT).map(|bytes| utf16_text(&bytes))?;
    (!text.is_empty()).then_some(text)
}

/// The dropped paths on the clipboard; empty when there are none.
#[cfg(windows)]
fn read_file_paths() -> Vec<String> {
    read_bytes(CF_HDROP).map_or_else(Vec::new, |bytes| parse_drop_files(&bytes))
}

#[cfg(windows)]
fn is_bitmap_available() -> bool {
    let f = &*FORMATS;
    is_available(f.png) || is_available(CF_DIBV5) || is_available(CF_DIB)
}

/// Text, HTML and RTF when text is allowed. HTML and RTF are kept only next to text within the
/// rich-text limit, and each within that limit itself.
#[cfg(windows)]
fn read_text_fields(allowed: bool) -> Result<(String, String, String), TooLarge> {
    if !allowed {
        return Ok((String::new(), String::new(), String::new()));
    }
    let text = read_bytes(CF_UNICODETEXT).map_or_else(String::new, |bytes| utf16_text(&bytes));
    let units = text.encode_utf16().count();
    if units > MAX_TEXT_UNITS {
        return Err(TooLarge);
    }
    if units > MAX_RICH_UNITS {
        return Ok((text, String::new(), String::new()));
    }
    let f = &*FORMATS;
    let rich = |format: u32| {
        read_bytes(format)
            .map(|bytes| utf8_text(&bytes))
            .filter(|s| s.encode_utf16().count() <= MAX_RICH_UNITS)
            .unwrap_or_default()
    };
    Ok((text, rich(f.html), rich(f.rtf)))
}

/// PNG from the `PNG` format when the producer supplied a valid one, otherwise from the DIB.
#[cfg(windows)]
fn read_png_or_dib() -> Result<Option<Vec<u8>>, TooLarge> {
    if let Some(png) = read_bytes(FORMATS.png)
        && png.starts_with(b"\x89PNG\r\n\x1a\n")
    {
        if !png_within_limit(&png) {
            return Err(TooLarge);
        }
        if image::load_from_memory_with_format(&png, ImageFormat::Png).is_ok() {
            return Ok(Some(png));
        }
    }
    match read_bytes(CF_DIBV5).or_else(|| read_bytes(CF_DIB)) {
        Some(dib) => dib_to_png(&dib),
        None => Ok(None),
    }
}

/// What to place on the clipboard for one copy-back.
#[derive(Debug, Default, Clone)]
pub struct Payload {
    /// Plain text.
    pub text: Option<String>,
    /// HTML, either as a full `CF_HTML` document or as a bare fragment.
    pub html: Option<String>,
    /// RTF document bytes.
    pub rtf: Option<Vec<u8>>,
    /// Absolute file paths.
    pub files: Vec<String>,
    /// PNG-encoded bitmap.
    pub png: Option<Vec<u8>>,
    /// Keep the content out of clipboard history and cloud sync (Private or sensitive entries).
    pub private: bool,
    /// Keep the content out of the Windows clipboard history and cloud sync only; clipboard tools still see it.
    pub no_history: bool,
}

/// Why a clipboard write did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    /// Another process holds the clipboard; try again shortly.
    Busy,
    /// A payload could not be encoded or Windows refused it.
    Failed(String),
}

/// Clipboard writes are unavailable on this platform.
#[cfg(not(windows))]
pub fn write(_payload: &Payload) -> Result<u32, WriteError> {
    Err(WriteError::Failed("unsupported on this platform".to_owned()))
}

/// Replaces the clipboard content with `payload` in one attempt and returns the sequence number it
/// produced. The notch window owns the new content.
///
/// # Errors
/// Returns [`WriteError::Busy`] when another process holds the clipboard.
#[cfg(windows)]
pub fn write(payload: &Payload) -> Result<u32, WriteError> {
    let dib = match &payload.png {
        Some(png) => Some(rgba_to_dib(
            &image::load_from_memory_with_format(png, ImageFormat::Png)
                .map_err(|e| WriteError::Failed(format!("png decode: {e}")))?
                .to_rgba8(),
        )),
        None => None,
    };
    let _open = Opened::try_open(owner()).ok_or(WriteError::Busy)?;
    // SAFETY: the clipboard is open on this thread; EmptyClipboard releases the previous content.
    if unsafe { EmptyClipboard() } == 0 {
        return Err(WriteError::Failed("EmptyClipboard failed".to_owned()));
    }
    set_payload(payload, dib.as_deref()).map_err(WriteError::Failed)?;
    Ok(sequence())
}

#[cfg(windows)]
fn set_payload(payload: &Payload, dib: Option<&[u8]>) -> Result<(), String> {
    let f = &*FORMATS;
    if let Some(text) = &payload.text {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        units.push(0);
        set_bytes(CF_UNICODETEXT, &units_to_bytes(&units))?;
    }
    if !payload.files.is_empty() {
        set_bytes(CF_HDROP, &drop_files_bytes(&payload.files))?;
    }
    if let (Some(png), Some(dib)) = (&payload.png, dib) {
        set_bytes(f.png, png)?;
        set_bytes(CF_DIB, dib)?;
    }
    if let Some(html) = &payload.html {
        set_bytes(f.html, &cf_html_bytes(html))?;
    }
    if let Some(rtf) = &payload.rtf {
        let mut bytes = rtf.clone();
        bytes.push(0);
        set_bytes(f.rtf, &bytes)?;
    }
    if payload.private {
        set_bytes(f.exclude_monitor, &1u32.to_le_bytes())?;
    }
    if payload.private || payload.no_history {
        set_bytes(f.can_include_history, &0u32.to_le_bytes())?;
        set_bytes(f.can_upload_cloud, &0u32.to_le_bytes())?;
    }
    Ok(())
}

/// Clearing a Private copy is unavailable on this platform; reports the clipboard as unreachable.
#[cfg(not(windows))]
pub fn clear_if_current(_sequence_number: u32) -> bool {
    false
}

/// Empties the clipboard when it still holds the content of `sequence`, so a Private copy does not
/// outlive the unlocked vault. Returns whether the clipboard was reachable.
#[cfg(windows)]
pub fn clear_if_current(sequence_number: u32) -> bool {
    let Some(_open) = Opened::try_open(owner()) else {
        return false;
    };
    if sequence() == sequence_number {
        // SAFETY: the clipboard is open on this thread.
        unsafe {
            EmptyClipboard();
        }
    }
    true
}

fn units_to_bytes(units: &[u16]) -> Vec<u8> {
    units.iter().flat_map(|u| u.to_le_bytes()).collect()
}

/// A `DROPFILES` block listing `paths` as wide strings.
pub(crate) fn drop_files_bytes(paths: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(DROPFILES_HEADER);
    out.extend_from_slice(&(DROPFILES_HEADER as u32).to_le_bytes());
    out.extend_from_slice(&[0; 12]);
    out.extend_from_slice(&1u32.to_le_bytes());
    let mut units: Vec<u16> = Vec::new();
    for path in paths {
        units.extend(path.encode_utf16());
        units.push(0);
    }
    units.push(0);
    out.extend(units_to_bytes(&units));
    out
}

/// A `CF_HTML` document. Stored HTML that already carries the header is written unchanged.
pub(crate) fn cf_html_bytes(html: &str) -> Vec<u8> {
    let document = if html.starts_with("Version:") {
        html.to_owned()
    } else {
        cf_html_document(html)
    };
    let mut bytes = document.into_bytes();
    bytes.push(0);
    bytes
}

fn cf_html_document(fragment: &str) -> String {
    let header = |start_html: usize, end_html: usize, start_frag: usize, end_frag: usize| {
        format!(
            "Version:0.9\r\nStartHTML:{start_html:08}\r\nEndHTML:{end_html:08}\r\nStartFragment:{start_frag:08}\r\nEndFragment:{end_frag:08}\r\n"
        )
    };
    let header_len = header(0, 0, 0, 0).len();
    let start_frag = header_len + CF_HTML_PREFIX.len();
    let end_frag = start_frag + fragment.len();
    let end_html = end_frag + CF_HTML_SUFFIX.len();
    format!(
        "{}{CF_HTML_PREFIX}{fragment}{CF_HTML_SUFFIX}",
        header(header_len, end_html, start_frag, end_frag)
    )
}

/// `CF_DIB` layout: a top-down 32-bit `BITMAPINFOHEADER` followed by BGRA pixels.
pub(crate) fn rgba_to_dib(rgba: &RgbaImage) -> Vec<u8> {
    let (width, height) = rgba.dimensions();
    let pixel_bytes = (width as usize) * (height as usize) * 4;
    let mut out = Vec::with_capacity(40 + pixel_bytes);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(-(height as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&BI_RGB.to_le_bytes());
    out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for px in rgba.pixels() {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    out
}

/// A movable global block holding `bytes`, or null when it cannot be allocated.
#[cfg(windows)]
pub(crate) fn hglobal_from(bytes: &[u8]) -> *mut core::ffi::c_void {
    // SAFETY: the block is allocated, locked, filled within its length and unlocked before it is
    // returned; a block that cannot be locked is freed here.
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
        if handle.is_null() {
            return null_mut();
        }
        let dst = GlobalLock(handle).cast::<u8>();
        if dst.is_null() {
            GlobalFree(handle);
            return null_mut();
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        GlobalUnlock(handle);
        handle
    }
}

/// Hands a global block holding `bytes` to the open clipboard.
#[cfg(windows)]
fn set_bytes(format: u32, bytes: &[u8]) -> Result<(), String> {
    let handle = hglobal_from(bytes);
    if handle.is_null() {
        return Err("GlobalAlloc failed".to_owned());
    }
    // SAFETY: the clipboard is open on this thread and takes ownership of `handle` on success; it is
    // freed here only when `SetClipboardData` refuses it.
    unsafe {
        if SetClipboardData(format, handle).is_null() {
            GlobalFree(handle);
            return Err(format!("SetClipboardData({format}) failed"));
        }
    }
    Ok(())
}
