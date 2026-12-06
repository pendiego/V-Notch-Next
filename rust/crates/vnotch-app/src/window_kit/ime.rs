//! Input method editor support for popup windows: the composition string an IME is building, the
//! text it commits, and where its candidate list opens.
//!
//! The popup draws the composition inline at the caret (the IME's own composition window is
//! suppressed) and places the candidate list just below the caret.

use std::mem::size_of;

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, GCS_COMPSTR, GCS_CURSORPOS,
    GCS_RESULTSTR, HIMC, IME_COMPOSITION_STRING, ImmGetCompositionStringW, ImmGetContext,
    ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow,
};

/// The text an IME is composing, shown inline at the caret until it is committed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Composition {
    /// The composition string.
    pub text: String,
    /// Caret position inside `text`, in UTF-16 units.
    pub cursor: usize,
}

/// A caret rectangle in DIPs from the window's top-left: `(x, top, height)`.
pub type CaretRect = (f32, f32, f32);

/// How the in-progress IME composition changed on a `WM_IME_COMPOSITION`.
#[derive(Debug, Default)]
pub enum CompositionChange {
    #[default]
    Unchanged,
    Active(Composition),
    Cleared,
}

/// What one `WM_IME_COMPOSITION` carried.
#[derive(Debug, Default)]
pub struct Update {
    /// Text the IME committed, to insert at the caret.
    pub committed: Option<String>,
    /// Change to the composition in progress.
    pub composing: CompositionChange,
}

/// The input context of a window, released on drop.
struct Context {
    hwnd: HWND,
    himc: HIMC,
}

impl Context {
    fn open(hwnd: HWND) -> Option<Self> {
        // SAFETY: a plain query on a live window of this thread.
        let himc = unsafe { ImmGetContext(hwnd) };
        (!himc.is_null()).then_some(Self { hwnd, himc })
    }

    /// The string of kind `which` (`GCS_COMPSTR` or `GCS_RESULTSTR`).
    fn string(&self, which: IME_COMPOSITION_STRING) -> String {
        // SAFETY: a size query (null buffer, zero length) on the live context.
        let bytes = unsafe { ImmGetCompositionStringW(self.himc, which, std::ptr::null_mut(), 0) };
        let Ok(bytes) = usize::try_from(bytes) else {
            return String::new();
        };
        let mut units = vec![0_u16; bytes / size_of::<u16>()];
        // SAFETY: the buffer holds exactly `bytes` bytes, the size the IME reported.
        let written = unsafe {
            ImmGetCompositionStringW(
                self.himc,
                which,
                units.as_mut_ptr().cast(),
                u32::try_from(bytes).unwrap_or(0),
            )
        };
        let len = usize::try_from(written).unwrap_or(0) / size_of::<u16>();
        String::from_utf16_lossy(&units[..len.min(units.len())])
    }

    fn cursor(&self) -> usize {
        // SAFETY: GCS_CURSORPOS returns the position directly; no buffer is written.
        let pos =
            unsafe { ImmGetCompositionStringW(self.himc, GCS_CURSORPOS, std::ptr::null_mut(), 0) };
        usize::try_from(pos).unwrap_or(0)
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: releases the context obtained from ImmGetContext for the same window.
        unsafe {
            ImmReleaseContext(self.hwnd, self.himc);
        }
    }
}

/// Reads what a `WM_IME_COMPOSITION` with flags `lp` reports for `hwnd`.
#[must_use]
pub fn read_update(hwnd: HWND, lp: isize) -> Update {
    let Some(context) = Context::open(hwnd) else {
        return Update::default();
    };
    let flags = lp as u32;
    let committed = (flags & GCS_RESULTSTR != 0)
        .then(|| context.string(GCS_RESULTSTR))
        .filter(|text| !text.is_empty());
    let composing = if flags & GCS_COMPSTR != 0 {
        let text = context.string(GCS_COMPSTR);
        let units = text.encode_utf16().count();
        if text.is_empty() {
            CompositionChange::Cleared
        } else {
            CompositionChange::Active(Composition {
                cursor: context.cursor().min(units),
                text,
            })
        }
    } else {
        CompositionChange::Unchanged
    };
    Update {
        committed,
        composing,
    }
}

/// Places the IME's composition anchor at the caret and its candidate list just below it, keeping
/// the caret line uncovered. `caret` is in DIPs; `scale` is pixels per DIP.
pub fn place_windows(hwnd: HWND, caret: CaretRect, scale: f32) {
    let Some(context) = Context::open(hwnd) else {
        return;
    };
    let (x, top, height) = caret;
    let left = (x * scale).round() as i32;
    let top_px = (top * scale).round() as i32;
    let bottom = ((top + height) * scale).round() as i32;
    let composition = COMPOSITIONFORM {
        dwStyle: CFS_POINT,
        ptCurrentPos: POINT { x: left, y: top_px },
        rcArea: RECT::default(),
    };
    let candidate = CANDIDATEFORM {
        dwIndex: 0,
        dwStyle: CFS_EXCLUDE,
        ptCurrentPos: POINT { x: left, y: bottom },
        rcArea: RECT {
            left,
            top: top_px,
            right: left + 1,
            bottom,
        },
    };
    // SAFETY: both forms are fully initialized and outlive the calls on the live context.
    unsafe {
        ImmSetCompositionWindow(context.himc, &raw const composition);
        ImmSetCandidateWindow(context.himc, &raw const candidate);
    }
}
