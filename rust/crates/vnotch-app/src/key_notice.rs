use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

const SHOWN_FOR: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Notice {
    Caps(bool),
    Layout(String),
}

#[derive(Clone, Copy)]
struct Reading {
    caps: bool,
    /// Thread of the focused window, 0 without one.
    thread: u32,
    layout: usize,
}

#[derive(Clone, Copy, Default)]
struct Watch(Option<Reading>);

impl Watch {
    fn step(&mut self, now: Reading) -> Option<Notice> {
        let was = self.0.replace(now)?;
        if now.caps != was.caps {
            Some(Notice::Caps(now.caps))
        } else if now.thread == was.thread && now.layout != was.layout && now.layout != 0 {
            Some(Notice::Layout(layout_tag(now.layout)))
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

#[cfg(windows)]
fn read() -> Reading {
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
        Reading {
            caps,
            thread,
            layout,
        }
    }
}

#[cfg(not(windows))]
fn read() -> Reading {
    Reading {
        caps: false,
        thread: 0,
        layout: 0,
    }
}

pub(crate) fn poll() -> bool {
    let mut watch = WATCH.get();
    let notice = watch.step(read());
    WATCH.set(watch);
    let new = notice.is_some();
    if let Some(notice) = notice {
        SHOWN.set(Some((notice, Instant::now())));
    }
    new
}

pub(crate) fn reset() {
    WATCH.set(Watch::default());
}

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
        let mut step = |caps, thread, layout| {
            watch.step(Reading {
                caps,
                thread,
                layout,
            })
        };
        assert_eq!(step(true, 1, 0x0409), None, "the first reading is silent");
        assert_eq!(step(false, 1, 0x0409), Some(Notice::Caps(false)));
        assert_eq!(
            step(false, 1, 0x0416),
            Some(Notice::Layout(layout_tag(0x0416)))
        );
        assert_eq!(step(false, 2, 0x0409), None, "another window's layout");
        assert_eq!(step(false, 2, 0), None, "no layout to name");
    }
}
