//! Caps Lock and keyboard layout changes the folded pill announces. The notch thread polls [`poll`] while the setting
//! is on and reads [`current`].

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

/// How long a notice stays on the pill.
const SHOWN_FOR: Duration = Duration::from_millis(1500);

/// What changed on the keyboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Notice {
    /// Caps Lock is now on or off.
    Caps(bool),
    /// The layout now in use, as its locale tag (`PT-BR`).
    Layout(String),
}

/// The keyboard as last read: Caps Lock, the focused window's thread and its layout.
#[derive(Clone, Copy, Default)]
struct Watch(Option<(bool, u32, usize)>);

impl Watch {
    /// Takes a reading and returns what to announce. The first one is silent, and a layout change only counts within
    /// one thread: otherwise switching windows would announce.
    fn step(&mut self, caps: bool, thread: u32, layout: usize) -> Option<Notice> {
        let (was_caps, was_thread, was_layout) = self.0.replace((caps, thread, layout))?;
        if caps != was_caps {
            Some(Notice::Caps(caps))
        } else if thread == was_thread && layout != was_layout && layout != 0 {
            Some(Notice::Layout(layout_tag(layout)))
        } else {
            None
        }
    }
}

/// The locale tag of a keyboard layout handle, whose low word is the language id.
#[cfg(windows)]
fn layout_tag(layout: usize) -> String {
    use windows_sys::Win32::Globalization::LCIDToLocaleName;

    let mut name = [0_u16; 85];
    // SAFETY: the buffer holds `LOCALE_NAME_MAX_LENGTH` (85) units, the length passed with it.
    let len = unsafe {
        LCIDToLocaleName(
            (layout & 0xFFFF) as u32,
            name.as_mut_ptr(),
            name.len() as i32,
            0,
        )
    };
    let len = usize::try_from(len).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&name[..len]).to_uppercase()
}

#[cfg(not(windows))]
fn layout_tag(layout: usize) -> String {
    format!("{:04X}", layout & 0xFFFF)
}

thread_local! {
    static WATCH: Cell<Watch> = const { Cell::new(Watch(None)) };
    static SHOWN: RefCell<Option<(Notice, Instant)>> = const { RefCell::new(None) };
}

/// Caps Lock, and the thread and layout of the focused window (0 without one).
#[cfg(windows)]
fn read() -> (bool, u32, usize) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, GetKeyboardLayout, VK_CAPITAL,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    // SAFETY: none of these has preconditions; a null or stale window yields thread 0.
    unsafe {
        let caps = GetKeyState(i32::from(VK_CAPITAL)) & 1 != 0;
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
        // Thread 0 would name this thread's own layout.
        let layout = if thread == 0 {
            0
        } else {
            GetKeyboardLayout(thread) as usize
        };
        (caps, thread, layout)
    }
}

#[cfg(not(windows))]
fn read() -> (bool, u32, usize) {
    (false, 0, 0)
}

/// Reads the keyboard; returns whether there is a new notice to draw.
pub(crate) fn poll() -> bool {
    let (caps, thread, layout) = read();
    let mut watch = WATCH.get();
    let notice = watch.step(caps, thread, layout);
    WATCH.set(watch);
    let new = notice.is_some();
    if let Some(notice) = notice {
        SHOWN.set(Some((notice, Instant::now())));
    }
    new
}

/// Forgets the last reading, so the first one after the setting comes back on is silent.
pub(crate) fn reset() {
    WATCH.set(Watch::default());
}

/// The notice on show, if it has not expired.
pub(crate) fn current() -> Option<Notice> {
    SHOWN.with_borrow(|shown| {
        shown
            .as_ref()
            .filter(|(_, since)| since.elapsed() < SHOWN_FOR)
            .map(|(notice, _)| notice.clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changes_the_user_made_are_announced() {
        let mut watch = Watch::default();
        assert_eq!(
            watch.step(true, 1, 0x0409),
            None,
            "the first reading is silent"
        );
        assert_eq!(watch.step(false, 1, 0x0409), Some(Notice::Caps(false)));
        assert_eq!(
            watch.step(false, 1, 0x0416),
            Some(Notice::Layout(layout_tag(0x0416)))
        );
        assert_eq!(
            watch.step(false, 2, 0x0409),
            None,
            "another window's layout"
        );
        assert_eq!(watch.step(false, 2, 0), None, "no layout to name");
    }
}
