//! OLE drag and drop of the notch window: content dropped while the Clipboard page is expanded
//! enters the history (C# `ClipboardDropReader` and `ImportCurrentCategoryDropAsync`), and cards
//! dragged out of the page carry their files and text to other apps (`DragManyAsync`).

#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "the #[implement] macro generates COM vtable glue with these shapes"
)]

#[cfg(windows)]
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64};
#[cfg(windows)]
use std::sync::atomic::AtomicU8;
#[cfg(windows)]
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use std::sync::PoisonError;

#[cfg(windows)]
use vnotch_core::clipboard::model::DEFAULT_MAX_IMPORT_ITEMS;
use vnotch_core::pill_status::shelf::Shelf;
#[cfg(windows)]
use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HGLOBAL, HWND, POINTL, S_OK,
};
#[cfg(windows)]
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL, TYMED_ISTREAM,
};
#[cfg(windows)]
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource, IDropSource_Impl,
    IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium,
    RevokeDragDrop,
};
#[cfg(windows)]
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
#[cfg(windows)]
use windows::Win32::UI::Shell::SHCreateDataObject;
#[cfg(windows)]
use windows::core::{BOOL, HRESULT, Ref, Result, implement};

use crate::clipboard_feed::Job;
#[cfg(windows)]
use crate::clipboard_win32::{
    self, cf_html_bytes, dib_to_png, drop_files_bytes, hglobal_bytes, hglobal_from, parse_drop_files,
    png_within_limit, utf8_text, utf16_text,
};
use crate::clipboard_win32::Payload;

/// `CF_TEXT`: 8-bit text in the ANSI code page.
#[cfg(windows)]
const CF_TEXT: u16 = 1;
/// `CF_DIB`: a device-independent bitmap.
#[cfg(windows)]
const CF_DIB: u16 = 8;
/// `CF_UNICODETEXT`: UTF-16 text.
#[cfg(windows)]
const CF_UNICODETEXT: u16 = 13;
/// `CF_HDROP`: the file-drop format of a `DROPFILES` block.
#[cfg(windows)]
const CF_HDROP: u16 = 15;
/// Largest stream read from a dragged format.
#[cfg(windows)]
const MAX_STREAM_BYTES: usize = 64 * 1024 * 1024;

/// Files dropped on the LocalSend page, with the device shown as the recipient when they were dropped; the page takes
/// them on its next tick.
static LOCALSEND_DROPS: Mutex<Option<(u64, Vec<String>)>> = Mutex::new(None);
/// Whether the LocalSend page is the active one: file drops then go to it instead of the tray.
static LOCALSEND_ACCEPTING: AtomicBool = AtomicBool::new(false);
/// Bumped whenever the LocalSend page stops accepting: a drop captured in an earlier session is never queued.
static LOCALSEND_SESSION: AtomicU64 = AtomicU64::new(0);
/// Where a drop on the LocalSend page goes: the live device tile under the release point, nothing over a gone one,
/// else the selected device.
static LOCALSEND_RECIPIENTS: Mutex<Recipients> = Mutex::new(Recipients {
    selected: None,
    tiles: Vec::new(),
});
/// Screen point (physical px) of a file drag over the notch while the LocalSend page accepts.
static LOCALSEND_DRAG: Mutex<Option<(i32, i32)>> = Mutex::new(None);

/// A device tile's content: a device files can go to, or a slot kept during a drag whose device vanished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Live(u64),
    Gone,
}

/// The selected device and the device tiles on screen, as `[left, top, right, bottom]` in physical px.
struct Recipients {
    selected: Option<u64>,
    tiles: Vec<([i32; 4], Slot)>,
}

thread_local! {
    /// Asks the LocalSend page for a frame; OLE calls the drop target on the UI thread, where the page set it.
    static LOCALSEND_WAKE: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) };
    /// Asks the host to open the LocalSend page when a file drag enters the notch where no page takes it.
    static FILE_DRAG_OPEN: std::cell::RefCell<Option<Box<dyn Fn(u64)>>> = const { std::cell::RefCell::new(None) };
    /// Bumped by every drag that enters, leaves or drops on the notch: the token handed to [`FILE_DRAG_OPEN`] is
    /// stale once the drag it came from is gone.
    static FILE_DRAG_TOKEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Finds the category chip under a screen point of the Clipboard page; the page sets it, OLE calls it on the UI thread.
    static CHIP_AT: std::cell::RefCell<Option<Box<dyn Fn((i32, i32)) -> Option<String>>>> = const { std::cell::RefCell::new(None) };
}

/// Sets (or clears) the call that wakes the LocalSend page when a file drag starts over it; UI thread only.
pub fn set_localsend_wake(wake: Option<Box<dyn Fn()>>) {
    LOCALSEND_WAKE.with(|slot| *slot.borrow_mut() = wake);
}

/// Sets (or clears) the call that opens the LocalSend page for a file drag no page takes; it gets the drag's token for
/// [`file_drag_live`]. UI thread only.
pub fn set_file_drag_open(open: Option<Box<dyn Fn(u64)>>) {
    FILE_DRAG_OPEN.with(|slot| *slot.borrow_mut() = open);
}

/// Sets (or clears) the lookup of the category chip under a screen point, for drops on a chip; UI thread only.
pub fn set_chip_resolver(at: Option<Box<dyn Fn((i32, i32)) -> Option<String>>>) {
    CHIP_AT.with(|slot| *slot.borrow_mut() = at);
}

/// Whether chip `key` takes a drag (`ClipboardTray.Category_DragEnter`): files must match the category, other content
/// is judged when it is read.
#[cfg(any(windows, test))]
fn chip_accepts(files: Option<&[String]>, key: &str) -> bool {
    files.is_none_or(|files| {
        vnotch_core::clipboard::classifier::eval_drop_category_entries(key, &[], files)
    })
}

/// Whether the file drag of `token` is still over the notch (not left, dropped or replaced). UI thread only.
pub fn file_drag_live(token: u64) -> bool {
    FILE_DRAG_TOKEN.get() == token
}

/// Invalidates the token of the drag that was over the notch and returns the next one.
fn next_file_drag_token() -> u64 {
    let token = FILE_DRAG_TOKEN.get().wrapping_add(1);
    FILE_DRAG_TOKEN.set(token);
    token
}

/// Publishes the drag point; a drag that just started wakes the page.
fn set_localsend_drag(point: Option<(i32, i32)>) {
    let started = {
        let mut slot = LOCALSEND_DRAG
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let started = slot.is_none() && point.is_some();
        *slot = point;
        started
    };
    if started {
        LOCALSEND_WAKE.with(|slot| {
            if let Some(wake) = slot.borrow().as_ref() {
                wake();
            }
        });
    }
}

/// Where a file drag is over the notch while the LocalSend page accepts, in screen pixels.
pub fn localsend_drag() -> Option<(i32, i32)> {
    *LOCALSEND_DRAG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The LocalSend page is the active page with `target` as the recipient a drop goes to, or (`on` false) stopped
/// being it, which also drops what it has not taken yet.
pub fn set_localsend_accepting(on: bool, target: Option<u64>) {
    {
        let mut to = LOCALSEND_RECIPIENTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        to.selected = target.filter(|_| on);
        if !on {
            to.tiles.clear();
        }
    }
    LOCALSEND_ACCEPTING.store(on, std::sync::atomic::Ordering::Release);
    if !on {
        LOCALSEND_SESSION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        set_localsend_drag(None);
        LOCALSEND_DROPS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }
}

/// What the LocalSend page shows, published at once: the selected device and the device tiles in screen pixels.
pub fn set_localsend_recipients(selected: Option<u64>, tiles: Vec<([i32; 4], Slot)>) {
    let mut to = LOCALSEND_RECIPIENTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    to.selected = selected;
    to.tiles = tiles;
}

fn localsend_slot_at((x, y): (i32, i32)) -> Option<Slot> {
    LOCALSEND_RECIPIENTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .tiles
        .iter()
        .find(|([l, t, r, b], _)| (*l..*r).contains(&x) && (*t..*b).contains(&y))
        .map(|(_, slot)| *slot)
}

/// The live device whose tile is under screen point `pt`.
pub fn localsend_tile_at(pt: (i32, i32)) -> Option<u64> {
    match localsend_slot_at(pt)? {
        Slot::Live(id) => Some(id),
        Slot::Gone => None,
    }
}

#[cfg(any(windows, test))]
fn localsend_recipient(pt: (i32, i32)) -> Option<u64> {
    match localsend_slot_at(pt) {
        Some(Slot::Live(id)) => Some(id),
        Some(Slot::Gone) => None,
        None => {
            LOCALSEND_RECIPIENTS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .selected
        }
    }
}

/// The files dropped since the last call and the recipient they were dropped for.
pub fn take_localsend_drops() -> Option<(u64, Vec<String>)> {
    LOCALSEND_DROPS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

fn localsend_session() -> u64 {
    LOCALSEND_SESSION.load(std::sync::atomic::Ordering::Acquire)
}

/// Queues `files` for `target` if the page is still in `session`; a drop for another device replaces what that one
/// has not taken. Returns whether they were queued.
fn queue_localsend(target: u64, session: u64, files: Vec<String>) -> bool {
    if session != localsend_session() {
        return false;
    }
    let mut drops = LOCALSEND_DROPS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match drops.as_mut() {
        Some((id, queued)) if *id == target => queued.extend(files),
        _ => *drops = Some((target, files)),
    }
    true
}

/// State shared between the Clipboard page and its drop target.
#[derive(Debug, Default)]
pub struct DropState {
    /// Drops are taken: the notch is expanded on the Clipboard page.
    pub accepting: AtomicBool,
    /// Cards of this page are being dragged out; the page does not take its own drag.
    pub dragging_out: AtomicBool,
    /// The category the page shows; drops are assigned to it.
    pub category: Mutex<String>,
    /// A drag the history would take is over the notch (`SetClipboardDropHover`): the page lights its outline.
    pub hover: AtomicBool,
    /// The chip a drag is over and whether it takes the drag (`Category_DragOver`): the page dims it or says why not.
    pub chip_over: Mutex<Option<(String, bool)>>,
}

impl DropState {
    /// The category drops are assigned to; `None` for All.
#[cfg(windows)]
    fn target_category(&self) -> Option<String> {
        let category = self
            .category
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        (!category.is_empty() && category != "All").then_some(category)
    }
}

/// Everything a drop carried that the history can store (`ClipboardDropReader.Payload`).
#[derive(Debug, Default, Clone)]
pub struct DropPayload {
    /// Dropped files and folders.
    pub files: Vec<String>,
    /// Plain text.
    pub text: Option<String>,
    /// HTML (`CF_HTML` or `text/html`).
    pub html: Option<String>,
    /// The `DownloadURL` format of browsers.
    pub download_url: Option<String>,
    /// A URL list (`text/uri-list` or an Internet shortcut URL).
    pub uri_list: Option<String>,
    /// PNG bytes of a dragged image.
    pub png: Vec<u8>,
}

impl DropPayload {
    /// Whether the drop carried anything storable (`Payload.HasContent`).
    #[must_use]
    pub fn has_content(&self) -> bool {
        let filled = |s: &Option<String>| s.as_deref().is_some_and(|s| !s.trim().is_empty());
        !self.files.is_empty()
            || filled(&self.text)
            || filled(&self.html)
            || filled(&self.download_url)
            || filled(&self.uri_list)
            || !self.png.is_empty()
    }

    /// Bytes this payload holds while it waits (`Payload.EstimatedBytes`).
    #[must_use]
    pub fn estimated_bytes(&self) -> u64 {
        let chars = |s: &Option<String>| s.as_ref().map_or(0, |s| s.encode_utf16().count() as u64);
        self.png.len() as u64
            + 2 * (chars(&self.text)
                + chars(&self.html)
                + chars(&self.download_url)
                + chars(&self.uri_list))
    }
}

/// Registered formats a drop can carry (`ClipboardDropReader.SupportedFormats`).
#[cfg(windows)]
struct DropFormats {
    download_url: u16,
    uri_list: u16,
    url_w: u16,
    url: u16,
    moz_url: u16,
    html: u16,
    text_html: u16,
    image_png: u16,
    png: u16,
}

#[cfg(windows)]
fn drop_formats() -> DropFormats {
    let reg = |name: &str| u16::try_from(clipboard_win32::register(name)).unwrap_or(0);
    DropFormats {
        download_url: reg("DownloadURL"),
        uri_list: reg("text/uri-list"),
        url_w: reg("UniformResourceLocatorW"),
        url: reg("UniformResourceLocator"),
        moz_url: reg("text/x-moz-url"),
        html: reg("HTML Format"),
        text_html: reg("text/html"),
        image_png: reg("image/png"),
        png: reg("PNG"),
    }
}

#[cfg(windows)]
fn format_of(cf: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: cf,
        ptd: null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: (TYMED_HGLOBAL.0 | TYMED_ISTREAM.0) as u32,
    }
}

#[cfg(windows)]
fn has_format(data: &IDataObject, cf: u16) -> bool {
    let format = format_of(cf);
    // SAFETY: `format` is a complete FORMATETC that outlives the call.
    cf != 0 && unsafe { data.QueryGetData(&raw const format) } == S_OK
}

/// The bytes of format `cf`, from a global block or a stream.
#[cfg(windows)]
fn read_format(data: &IDataObject, cf: u16) -> Option<Vec<u8>> {
    if !has_format(data, cf) {
        return None;
    }
    let format = format_of(cf);
    // SAFETY: `format` is a complete FORMATETC that outlives the call.
    let mut medium = unsafe { data.GetData(&raw const format) }.ok()?;
    let bytes = if medium.tymed == TYMED_HGLOBAL.0 as u32 {
        // SAFETY: the medium is TYMED_HGLOBAL, so its union holds an HGLOBAL.
        hglobal_bytes(unsafe { medium.u.hGlobal }.0)
    } else if medium.tymed == TYMED_ISTREAM.0 as u32 {
        // SAFETY: the medium is TYMED_ISTREAM, so its union holds a stream reference.
        unsafe { medium.u.pstm.as_ref() }.and_then(read_stream)
    } else {
        None
    };
    // SAFETY: `medium` came from GetData and is released exactly once.
    unsafe { ReleaseStgMedium(&raw mut medium) };
    bytes
}

#[cfg(windows)]
fn read_stream(stream: &windows::Win32::System::Com::IStream) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let mut read = 0u32;
        // SAFETY: `chunk` is writable for its length and `read` receives the count.
        let hr = unsafe {
            stream.Read(
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                Some(&raw mut read),
            )
        };
        if hr.is_err() {
            return None;
        }
        if read == 0 {
            return Some(out);
        }
        out.extend_from_slice(&chunk[..read as usize]);
        if out.len() > MAX_STREAM_BYTES {
            return None;
        }
    }
}

#[cfg(windows)]
fn read_utf8(data: &IDataObject, cf: u16) -> Option<String> {
    read_format(data, cf).map(|bytes| utf8_text(&bytes))
}

#[cfg(windows)]
fn read_utf16(data: &IDataObject, cf: u16) -> Option<String> {
    read_format(data, cf).map(|bytes| utf16_text(&bytes))
}

/// Whether `data` carries any format the history can read (`ClipboardDropReader.Supports`).
#[cfg(windows)]
fn supports(data: &IDataObject) -> bool {
    let f = drop_formats();
    [
        CF_HDROP,
        f.download_url,
        f.uri_list,
        f.url_w,
        f.url,
        f.moz_url,
        f.html,
        f.text_html,
        f.image_png,
        f.png,
        CF_DIB,
        CF_UNICODETEXT,
        CF_TEXT,
    ]
    .into_iter()
    .any(|cf| has_format(data, cf))
}

/// The file paths of the drop, blank ones removed.
#[cfg(windows)]
fn read_files(data: &IDataObject) -> Vec<String> {
    read_format(data, CF_HDROP).map_or_else(Vec::new, |bytes| {
        parse_drop_files(&bytes)
            .into_iter()
            .filter(|p| !p.trim().is_empty())
            .collect()
    })
}

/// Whether the drag can be taken: files must be local and within the import limit
/// (`NotchWrapper_DragEnter`); other content only needs a supported format.
#[cfg(windows)]
fn can_take(data: &IDataObject) -> bool {
    if has_format(data, CF_HDROP) {
        let files = read_files(data);
        let limit = usize::try_from(DEFAULT_MAX_IMPORT_ITEMS).unwrap_or(512);
        return !files.is_empty()
            && files.len() <= limit
            && files.iter().all(|p| !p.starts_with(r"\\"));
    }
    supports(data)
}

/// Reads everything storable from `data` (`ClipboardDropReader.Read`).
#[cfg(windows)]
fn read_payload(data: &IDataObject) -> Option<DropPayload> {
    let f = drop_formats();
    let uri_list = read_utf8(data, f.uri_list)
        .or_else(|| read_utf16(data, f.url_w))
        .or_else(|| read_utf8(data, f.url))
        .or_else(|| {
            read_utf16(data, f.moz_url).map(|raw| raw.lines().next().unwrap_or_default().to_owned())
        })
        .filter(|s| !s.trim().is_empty());
    let png = read_format(data, f.image_png)
        .or_else(|| read_format(data, f.png))
        .filter(|png| png_within_limit(png))
        .or_else(|| read_format(data, CF_DIB).and_then(|dib| dib_to_png(&dib).ok().flatten()))
        .unwrap_or_default();
    let payload = DropPayload {
        files: read_files(data),
        download_url: read_utf8(data, f.download_url),
        uri_list,
        html: read_utf8(data, f.html).or_else(|| read_utf8(data, f.text_html)),
        text: read_utf16(data, CF_UNICODETEXT).or_else(|| read_utf8(data, CF_TEXT)),
        png,
    };
    payload.has_content().then_some(payload)
}

#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum DragKind {
    None,
    Storable,
    Files,
}

#[cfg(windows)]
impl DragKind {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Storable,
            2 => Self::Files,
            _ => Self::None,
        }
    }
}

#[cfg(windows)]
fn kind_of(data: &IDataObject) -> DragKind {
    if !can_take(data) {
        DragKind::None
    } else if has_format(data, CF_HDROP) {
        DragKind::Files
    } else {
        DragKind::Storable
    }
}

/// Where one drop goes, decided once before its data is read.
#[cfg(windows)]
enum Route {
    /// The files go to this LocalSend device, if the page is still in the session they were captured in.
    LocalSend { target: u64, session: u64 },
    /// The content is imported into the history under this category (`None` for All).
    History(Option<String>),
    Shelf,
}

/// Accepts drops while the page takes them and hands the payload to the store worker. While the notch is folded, file
/// drops go to the shelf instead.
#[cfg(windows)]
#[implement(IDropTarget)]
pub struct DropSink {
    jobs: Sender<Job>,
    state: Arc<DropState>,
    shelf: Arc<Shelf>,
    kind: AtomicU8,
    /// The files of the drag in flight, read when it entered.
    files: Mutex<Vec<String>>,
}

#[cfg(windows)]
impl DropSink {
    /// A sink that sends drops to `jobs` while `state` accepts them, and files to `shelf` while it is open.
    #[must_use]
    pub fn new(jobs: Sender<Job>, state: Arc<DropState>, shelf: Arc<Shelf>) -> Self {
        Self {
            jobs,
            state,
            shelf,
            kind: AtomicU8::new(DragKind::None as u8),
            files: Mutex::new(Vec::new()),
        }
    }

    fn open(&self) -> bool {
        self.state.accepting.load(Ordering::Acquire)
            && !self.state.dragging_out.load(Ordering::Acquire)
    }

    /// Where a drag of `kind` released at `pt` goes now: the device under it or selected on the LocalSend page (which
    /// never lets a drag fall through to the history or shelf), any storable content on the history page, or files on
    /// the shelf.
    fn route(&self, kind: DragKind, pt: (i32, i32)) -> Option<Route> {
        if LOCALSEND_ACCEPTING.load(Ordering::Acquire) {
            let session = localsend_session();
            return (kind == DragKind::Files)
                .then(|| localsend_recipient(pt))
                .flatten()
                .map(|target| Route::LocalSend { target, session });
        }
        if self.open() && kind != DragKind::None {
            let Some(key) = chip_at(pt) else {
                return Some(Route::History(self.state.target_category()));
            };
            let files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
            let ok = chip_accepts((kind == DragKind::Files).then_some(files.as_slice()), &key);
            return ok.then(|| Route::History((key != "All").then_some(key)));
        }
        (self.shelf.is_open() && kind == DragKind::Files).then_some(Route::Shelf)
    }

    /// Publishes the pointer of a file drag over the LocalSend page and returns whether the drag would be taken there.
    fn track(&self, kind: DragKind, pt: &POINTL) -> bool {
        let over = LOCALSEND_ACCEPTING.load(Ordering::Acquire) && kind == DragKind::Files;
        set_localsend_drag(over.then_some((pt.x, pt.y)));
        let route = self.route(kind, (pt.x, pt.y));
        self.state
            .hover
            .store(matches!(route, Some(Route::History(_))), Ordering::Release);
        let chip = (self.open() && kind != DragKind::None)
            .then(|| chip_at((pt.x, pt.y)))
            .flatten()
            .map(|key| (key, route.is_some()));
        *self.state.chip_over.lock().unwrap_or_else(PoisonError::into_inner) = chip;
        route.is_some()
    }

    /// The drag is gone: nothing is lit or dimmed any more.
    fn clear(&self) {
        self.state.hover.store(false, Ordering::Release);
        *self.state.chip_over.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.files.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

/// The chip under screen point `pt`, if the page set a lookup.
#[cfg(windows)]
fn chip_at(pt: (i32, i32)) -> Option<String> {
    CHIP_AT.with(|slot| slot.borrow().as_ref().and_then(|at| at(pt)))
}

/// Writes `effect` through the caller's out-pointer when it is present.
#[cfg(windows)]
fn set_effect(out: *mut DROPEFFECT, copy: bool) {
    let effect = if copy {
        DROPEFFECT_COPY
    } else {
        DROPEFFECT_NONE
    };
    // SAFETY: OLE passes either null or a valid pointer to a DROPEFFECT for the duration of the call.
    if let Some(slot) = unsafe { out.as_mut() } {
        *slot = effect;
    }
}

#[cfg(windows)]
impl IDropTarget_Impl for DropSink_Impl {
    fn DragEnter(
        &self,
        pdataobj: Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let kind = pdataobj.ok().map_or(DragKind::None, kind_of);
        self.kind.store(kind as u8, Ordering::Release);
        *self.files.lock().unwrap_or_else(PoisonError::into_inner) = match pdataobj.ok() {
            Ok(data) if kind == DragKind::Files => read_files(data),
            _ => Vec::new(),
        };
        let token = next_file_drag_token();
        // The Clipboard page (including its own cards dragged out) keeps file drags for the history.
        if kind == DragKind::Files
            && !LOCALSEND_ACCEPTING.load(Ordering::Acquire)
            && !self.state.accepting.load(Ordering::Acquire)
        {
            FILE_DRAG_OPEN.with(|slot| {
                if let Some(open) = slot.borrow().as_ref() {
                    open(token);
                }
            });
        }
        set_effect(pdweffect, self.track(kind, pt));
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let kind = DragKind::from_u8(self.kind.load(Ordering::Acquire));
        set_effect(pdweffect, self.track(kind, pt));
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.kind.store(DragKind::None as u8, Ordering::Release);
        next_file_drag_token();
        set_localsend_drag(None);
        self.clear();
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let kind = DragKind::from_u8(self.kind.swap(DragKind::None as u8, Ordering::AcqRel));
        next_file_drag_token();
        set_localsend_drag(None);
        let pt = (pt.x, pt.y);
        let route = self.route(kind, pt);
        self.clear();
        let payload = match (&route, pdataobj.ok()) {
            (Some(_), Ok(data)) => read_payload(data),
            _ => None,
        };
        let copy = match (route, payload) {
            (Some(Route::LocalSend { target, session }), Some(payload)) => {
                queue_localsend(target, session, payload.files)
            }
            (Some(Route::History(category)), Some(payload)) => {
                let _ = self.jobs.send(Job::ImportDrop {
                    payload: Box::new(payload),
                    category,
                });
                true
            }
            (Some(Route::Shelf), Some(payload)) => {
                self.shelf.add(&payload.files);
                true
            }
            _ => false,
        };
        set_effect(pdweffect, copy);
        Ok(())
    }
}

/// Registers `sink` as the OLE drop target of `hwnd`, which also becomes the owner of clipboard
/// content written by the history.
///
/// # Errors
/// Returns the failing OLE call. Must run on the window's UI thread.
#[cfg(windows)]
pub fn register(hwnd: *mut std::ffi::c_void, sink: DropSink) -> Result<()> {
    clipboard_win32::set_owner(hwnd);
    // SAFETY: called once on the UI thread before the window takes drops; S_FALSE (already
    // initialized) is a success.
    unsafe { OleInitialize(None)? };
    let target: IDropTarget = sink.into();
    // SAFETY: `hwnd` is the live notch window; the registration keeps its own reference to `target`.
    unsafe { RegisterDragDrop(HWND(hwnd), &target) }
}

/// Removes the drop target of `hwnd` before the window is destroyed.
#[cfg(windows)]
pub fn revoke(hwnd: *mut std::ffi::c_void) {
    clipboard_win32::set_owner(null_mut());
    // SAFETY: called on the UI thread from WM_DESTROY, while the window still exists.
    let _ = unsafe { RevokeDragDrop(HWND(hwnd)) };
}

/// The drag source of cards dragged out of the page: drops on release, cancels on Escape.
#[cfg(windows)]
#[implement(IDropSource)]
struct CardSource;

#[cfg(windows)]
impl IDropSource_Impl for CardSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() {
            DRAGDROP_S_CANCEL
        } else if grfkeystate.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Attaches `bytes` to `data` as format `cf`; the data object owns the block afterwards.
#[cfg(windows)]
fn attach(data: &IDataObject, cf: u32, bytes: &[u8]) -> Result<()> {
    let handle = hglobal_from(bytes);
    if handle.is_null() {
        return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
    }
    let format = FORMATETC {
        cfFormat: cf as u16,
        ptd: null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let medium = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 {
            hGlobal: HGLOBAL(handle),
        },
        pUnkForRelease: std::mem::ManuallyDrop::new(None),
    };
    // SAFETY: `format` and `medium` outlive the call; with fRelease the data object takes the block.
    let result = unsafe { data.SetData(&raw const format, &raw const medium, true) };
    if result.is_err() {
        // SAFETY: the data object refused the block, so it is still ours to free.
        unsafe { windows::Win32::Foundation::GlobalFree(Some(HGLOBAL(handle))).ok() };
    }
    result
}

/// A shell data object carrying the files, text formats and privacy markers of `payload`.
#[cfg(windows)]
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
fn data_object(payload: &Payload) -> Result<IDataObject> {
    // SAFETY: an empty shell data object; the formats are attached below.
    let data: IDataObject = unsafe { SHCreateDataObject(None, None, None)? };
    if !payload.files.is_empty() {
        attach(
            &data,
            u32::from(CF_HDROP),
            &drop_files_bytes(&payload.files),
        )?;
    }
    if let Some(text) = &payload.text {
        let mut bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes.extend_from_slice(&[0, 0]);
        attach(&data, u32::from(CF_UNICODETEXT), &bytes)?;
    }
    if let Some(html) = &payload.html {
        attach(
            &data,
            clipboard_win32::register("HTML Format"),
            &cf_html_bytes(html),
        )?;
    }
    if let Some(rtf) = &payload.rtf {
        let mut bytes = rtf.clone();
        bytes.push(0);
        attach(&data, clipboard_win32::register("Rich Text Format"), &bytes)?;
    }
    if payload.private {
        let markers = [
            ("ExcludeClipboardContentFromMonitorProcessing", 1u32),
            ("CanIncludeInClipboardHistory", 0),
            ("CanUploadToCloudClipboard", 0),
        ];
        for (name, value) in markers {
            attach(&data, clipboard_win32::register(name), &value.to_le_bytes())?;
        }
    }
    Ok(data)
}

/// Runs a modal OLE drag of `payload` from the notch; returns once the drop or cancel completes.
///
/// # Errors
/// Returns the failing shell or OLE call. Must run on the UI thread outside of drawing.
#[cfg(windows)]
pub fn drag_out(payload: &Payload) -> Result<()> {
    let data = data_object(payload)?;
    let source: IDropSource = CardSource.into();
    let mut effect = DROPEFFECT_NONE;
    // SAFETY: both COM objects are live for the modal call and `effect` receives the result.
    let hr = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &raw mut effect) };
    hr.ok()
}

/// Drop target of the notch window; OLE drops exist only on Windows, so this platform takes none.
#[cfg(not(windows))]
pub struct DropSink;

#[cfg(not(windows))]
impl DropSink {
    /// Takes no drops on this platform.
    #[must_use]
    pub fn new(_jobs: Sender<Job>, _state: Arc<DropState>, _shelf: Arc<Shelf>) -> Self {
        Self
    }
}

/// Drop targets are not registered on this platform.
#[cfg(not(windows))]
pub fn register(_hwnd: *mut std::ffi::c_void, _sink: DropSink) -> Result<(), String> {
    Err("unsupported on this platform".to_owned())
}

/// Nothing is registered on this platform, so there is nothing to remove.
#[cfg(not(windows))]
pub fn revoke(_hwnd: *mut std::ffi::c_void) {}

/// Cards cannot be dragged out on this platform.
#[cfg(not(windows))]
pub fn drag_out(_payload: &Payload) -> Result<(), String> {
    Err("unsupported on this platform".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: the LocalSend drop slots are process-wide statics.
    #[test]
    fn localsend_drops_stay_bound_to_their_recipient_and_die_with_the_page() {
        set_localsend_accepting(true, Some(7));
        let s = localsend_session();
        assert!(queue_localsend(7, s, vec!["a".into()]));
        assert!(queue_localsend(7, s, vec!["b".into()]));
        set_localsend_accepting(true, Some(9));
        assert_eq!(take_localsend_drops(), Some((7, vec!["a".into(), "b".into()])));

        assert!(queue_localsend(9, s, vec!["c".into()]));
        set_localsend_accepting(false, Some(9));
        assert_eq!(take_localsend_drops(), None);
        assert_eq!(localsend_recipient((0, 0)), None);

        set_localsend_accepting(true, Some(9));
        let captured = localsend_session();
        set_localsend_accepting(false, None);
        set_localsend_accepting(true, Some(9));
        assert!(!queue_localsend(9, captured, vec!["late".into()]));
        assert_eq!(take_localsend_drops(), None);

        set_localsend_accepting(true, None);
        assert_eq!(localsend_recipient((0, 0)), None);

        set_localsend_accepting(true, None);
        set_localsend_recipients(Some(1), vec![([0, 0, 100, 80], Slot::Live(1)), ([110, 0, 210, 80], Slot::Live(2))]);
        assert_eq!(localsend_recipient((150, 40)), Some(2));
        assert_eq!(localsend_recipient((105, 40)), Some(1));
        set_localsend_recipients(Some(2), vec![([0, 0, 100, 80], Slot::Live(2)), ([110, 0, 210, 80], Slot::Live(1))]);
        assert_eq!(localsend_recipient((50, 40)), Some(2));
        assert_eq!(localsend_recipient((150, 40)), Some(1));
        assert_eq!(localsend_tile_at((105, 40)), None);
        set_localsend_recipients(Some(2), vec![([0, 0, 100, 80], Slot::Live(2)), ([110, 0, 210, 80], Slot::Gone)]);
        assert_eq!(localsend_recipient((150, 40)), None);
        assert_eq!(localsend_tile_at((150, 40)), None);

        set_localsend_drag(Some((10, 20)));
        assert_eq!(localsend_drag(), Some((10, 20)));
        set_localsend_accepting(false, None);
        assert_eq!(localsend_drag(), None);
        assert_eq!(localsend_tile_at((150, 40)), None);
    }

    #[test]
    fn a_chip_takes_files_of_its_kind_and_any_unread_content() {
        let png = vec![r"C:\pics\a.png".to_owned()];
        assert!(chip_accepts(Some(&png), "Images"));
        assert!(chip_accepts(Some(&png), "All"));
        assert!(!chip_accepts(Some(&png), "Links"));
        assert!(chip_accepts(None, "Links"));
    }
}
