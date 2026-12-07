//! What keeps the Clipboard history alive around the page: a message-only window on the UI thread that follows the
//! system clipboard (`AddClipboardFormatListener`, so copies are captured while the page is hidden), and the OLE drop
//! target the host registers on the notch window.

use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use vnotch_core::pill_status::shelf::Shelf;
use windows_sys::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM,
};
use windows_sys::Win32::System::DataExchange::AddClipboardFormatListener;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Ole::RevokeDragDrop;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, HWND_MESSAGE, RegisterClassExW, WM_CLIPBOARDUPDATE,
    WNDCLASSEXW,
};

use crate::widgets::clipboard_page::ClipboardPage;
use crate::{clipboard_drop, clipboard_win32, log};

const CLASS: &str = "VNotchClipboardListener";

thread_local! {
    /// The page whose history the listener and the drop target feed (the UI thread's only one).
    static TARGET: RefCell<Weak<ClipboardPage>> = const { RefCell::new(Weak::new()) };
}

/// Makes `page` the history that follows the system clipboard and takes drops, and opens the listener window.
pub(super) fn install(page: &Rc<ClipboardPage>) {
    TARGET.with(|t| *t.borrow_mut() = Rc::downgrade(page));
    if let Err(e) = open_listener() {
        log::error(
            "CLIPBOARD",
            &format!("{e}; the history will not follow copies"),
        );
    }
}

/// Wave-N1 hook (clipboard), called by the host once the notch window exists: registers the OLE drop target that feeds
/// dropped files and text to the history while the Clipboard page is shown. winit registered its own file drop target
/// on the window; it is replaced. The compact pill's file shelf is not ported yet, so its shelf stays closed.
pub(crate) fn attach_drop(hwnd: *mut core::ffi::c_void) {
    let Some(page) = TARGET.with(|t| t.borrow().upgrade()) else {
        log::error(
            "CLIPBOARD",
            "no history to take drops: the page is not built",
        );
        return;
    };
    // SAFETY: `hwnd` is the live notch window, on its UI thread; a missing registration is not an error here.
    unsafe { RevokeDragDrop(hwnd) };
    let sink = page.feed().drop_sink(Arc::new(Shelf::default()));
    if clipboard_drop::register(hwnd, sink).is_err() {
        log::error(
            "CLIPBOARD",
            "drop target not registered; files cannot be dropped",
        );
    }
}

/// Wave-N1 hook (clipboard), called by the host before the notch window closes: removes the drop target.
pub(crate) fn detach_drop(hwnd: *mut core::ffi::c_void) {
    clipboard_drop::revoke(hwnd);
}

/// Creates the message-only window, listens for clipboard changes with it and makes it the owner of clipboard writes.
#[allow(
    clippy::too_many_lines,
    reason = "one Win32 sequence: register, create, own, listen"
)]
fn open_listener() -> Result<(), String> {
    let class: Vec<u16> = CLASS.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `GetModuleHandleW(null)` returns this executable's module handle.
    let hinst = unsafe { GetModuleHandleW(null()) };
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(listener_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: null_mut(),
        hCursor: null_mut(),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: class.as_ptr(),
        hIconSm: null_mut(),
    };
    // SAFETY: `wc` and the class name it points to are valid for the call.
    let registered = unsafe { RegisterClassExW(&raw const wc) } != 0;
    // SAFETY: reads the calling thread's last error immediately after the failed call.
    if !registered && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS {
        return Err("RegisterClassExW failed for the clipboard listener".to_owned());
    }
    // SAFETY: a message-only window has no parent or menu; all pointers are null or NUL-terminated.
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            hinst,
            null(),
        )
    };
    if hwnd.is_null() {
        return Err("CreateWindowExW failed for the clipboard listener".to_owned());
    }
    clipboard_win32::set_owner(hwnd.cast());
    // SAFETY: `hwnd` is the live window just created on this thread.
    if unsafe { AddClipboardFormatListener(hwnd) } == 0 {
        return Err("AddClipboardFormatListener failed".to_owned());
    }
    Ok(())
}

/// # Safety
/// Called by Win32 on the listener window's UI thread.
unsafe extern "system" fn listener_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        let page = TARGET.with(|t| t.try_borrow().ok().and_then(|t| t.upgrade()));
        if let Some(page) = page {
            page.feed().clipboard_changed();
        }
        return 0;
    }
    // SAFETY: forwards the arguments Win32 gave this window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
