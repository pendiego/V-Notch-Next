//! Side-specific modifier keys alone as voice-typing shortcuts (for example Right Ctrl).
//!
//! `RegisterHotKey` takes only the generic modifier keys, so a lone Left/Right Shift, Ctrl or Alt is
//! watched with a low-level keyboard hook.

/// A lone key that toggles or holds push-to-talk: what the hook reports to the notch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fire {
    /// The toggle shortcut was tapped.
    Toggle,
    /// The push-to-talk shortcut went down.
    PttPress,
    /// Another key went down during a push-to-talk hold; cancel the dictation.
    PttChord,
}

/// Recognises a single-key tap and a push-to-talk hold with a chorded-key cancel, from key events.
#[derive(Default)]
pub(crate) struct LoneKeys {
    toggle_vk: u32,
    ptt_vk: u32,
    toggle_down: bool,
    armed: bool,
    ptt_down: bool,
    chorded: bool,
}

impl LoneKeys {
    /// Sets the watched keys. A changed target drops any half-seen gesture so it cannot fire.
    pub(crate) fn retarget(&mut self, toggle_vk: u32, ptt_vk: u32) {
        if self.toggle_vk != toggle_vk || self.ptt_vk != ptt_vk {
            self.toggle_vk = toggle_vk;
            self.ptt_vk = ptt_vk;
            self.toggle_down = false;
            self.armed = false;
            self.ptt_down = false;
            self.chorded = false;
        }
    }

    /// Feeds one key event. Returns `Some` only when it completes a gesture.
    pub(crate) fn on_key(&mut self, vk: u32, down: bool) -> Option<Fire> {
        if down {
            if vk == self.ptt_vk && !self.ptt_down {
                self.ptt_down = true;
                self.chorded = false;
                return Some(Fire::PttPress);
            }
            if self.ptt_down && !self.chorded && vk != self.ptt_vk {
                self.chorded = true;
                return Some(Fire::PttChord);
            }
            if vk == self.toggle_vk && !self.toggle_down {
                self.toggle_down = true;
                self.armed = true;
            } else if vk != self.toggle_vk {
                self.armed = false;
            }
            return None;
        }
        if vk == self.toggle_vk {
            let fire = self.toggle_down && self.armed;
            self.toggle_down = false;
            self.armed = false;
            if fire {
                return Some(Fire::Toggle);
            }
        }
        if vk == self.ptt_vk {
            self.ptt_down = false;
        }
        None
    }
}

#[cfg(windows)]
mod platform {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Mutex, PoisonError};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PM_NOREMOVE, PeekMessageW,
        PostMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
        WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    use super::{Fire, LoneKeys};
    use crate::notch::hotkey::{SPEECH_ID, SPEECH_PTT_ID};

    static TOGGLE_VK: AtomicU32 = AtomicU32::new(0);
    static PTT_VK: AtomicU32 = AtomicU32::new(0);
    static HWND_VALUE: AtomicIsize = AtomicIsize::new(0);
    /// The hook thread's OS id and handle while it runs.
    static THREAD: Mutex<Option<(u32, JoinHandle<()>)>> = Mutex::new(None);

    thread_local! {
        static STATE: RefCell<LoneKeys> = RefCell::new(LoneKeys::default());
    }

    /// Watches lone-modifier shortcut `id` for virtual key `vk`; zero clears it.
    pub(crate) fn set(hwnd: HWND, id: i32, vk: u32) {
        match id {
            SPEECH_ID => TOGGLE_VK.store(vk, Ordering::Release),
            SPEECH_PTT_ID => PTT_VK.store(vk, Ordering::Release),
            _ => return,
        }
        HWND_VALUE.store(hwnd as isize, Ordering::Release);
        let needed =
            TOGGLE_VK.load(Ordering::Acquire) != 0 || PTT_VK.load(Ordering::Acquire) != 0;
        if !needed {
            stop();
            return;
        }
        let mut slot = THREAD.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let Ok(handle) = thread::Builder::new()
            .name("vnotch-lone-key".to_owned())
            .spawn(move || hook_thread(tx))
        else {
            return;
        };
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(tid) => *slot = Some((tid, handle)),
            Err(_) => {
                drop(slot);
                let _ = handle.join();
            }
        }
    }

    pub(crate) fn stop() {
        let entry = THREAD.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some((tid, handle)) = entry {
            // SAFETY: `tid` is our hook thread's live message-loop thread.
            unsafe { PostThreadMessageW(tid, WM_QUIT, 0, 0) };
            let _ = handle.join();
        }
    }

    fn hook_thread(tx: Sender<u32>) {
        // SAFETY: installs a global low-level keyboard hook owned by this message-pump thread.
        let hook = unsafe {
            SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(proc),
                GetModuleHandleW(std::ptr::null()),
                0,
            )
        };
        if hook.is_null() {
            crate::log::error(
                "HOTKEY",
                "could not install the hook for a single-key shortcut",
            );
            return;
        }
        let mut msg = MSG::default();
        // SAFETY: forces the thread's message queue to exist before another thread posts to it.
        unsafe {
            let _ = PeekMessageW(&raw mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        }
        // SAFETY: returns the calling OS thread ID.
        let tid = unsafe { GetCurrentThreadId() };
        let _ = tx.send(tid);
        // SAFETY: message loop of the hook thread; `WM_QUIT` ends it.
        unsafe {
            while GetMessageW(&raw mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
        }
        // SAFETY: unhooks the hook installed on this exact thread.
        unsafe {
            let _ = UnhookWindowsHookEx(hook);
        }
    }

    unsafe extern "system" fn proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && lparam != 0 {
            // SAFETY: when `code >= 0`, Win32 passes a valid `KBDLLHOOKSTRUCT` in `lparam`.
            let kb = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            if kb.flags & LLKHF_INJECTED == 0 {
                let down = matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let up = matches!(wparam as u32, WM_KEYUP | WM_SYSKEYUP);
                if down || up {
                    let toggle = TOGGLE_VK.load(Ordering::Acquire);
                    let ptt = PTT_VK.load(Ordering::Acquire);
                    let fire = STATE.with(|cell| {
                        let mut keys = cell.borrow_mut();
                        keys.retarget(toggle, ptt);
                        keys.on_key(kb.vkCode, down)
                    });
                    if let Some(fire) = fire {
                        let hwnd = HWND_VALUE.load(Ordering::Acquire) as HWND;
                        if !hwnd.is_null() {
                            match fire {
                                Fire::Toggle => {
                                    // SAFETY: posts the shortcut to the live notch window.
                                    unsafe {
                                        PostMessageW(hwnd, WM_HOTKEY, SPEECH_ID as usize, 0);
                                    }
                                }
                                Fire::PttPress => {
                                    // SAFETY: posts the shortcut to the live notch window.
                                    unsafe {
                                        PostMessageW(hwnd, WM_HOTKEY, SPEECH_PTT_ID as usize, 0);
                                    }
                                }
                                Fire::PttChord => crate::speech::cancel(),
                            }
                        } else if fire == Fire::PttChord {
                            crate::speech::cancel();
                        }
                    }
                }
            }
        }
        // SAFETY: forwarding completes the low-level keyboard hook chain contract.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
    }
}

#[cfg(windows)]
pub(crate) use platform::{set, stop};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_right_ctrl_tap_toggles_on_key_up() {
        let mut keys = LoneKeys::default();
        keys.retarget(0xA3, 0);
        assert_eq!(keys.on_key(0xA3, true), None);
        assert_eq!(keys.on_key(0xA3, false), Some(Fire::Toggle));
    }

    #[test]
    fn another_key_while_the_toggle_is_held_disarms_it() {
        let mut keys = LoneKeys::default();
        keys.retarget(0xA3, 0);
        assert_eq!(keys.on_key(0xA3, true), None);
        assert_eq!(keys.on_key(0x43, true), None);
        assert_eq!(keys.on_key(0xA3, false), None);
    }

    #[test]
    fn push_to_talk_fires_once_despite_key_repeat() {
        let mut keys = LoneKeys::default();
        keys.retarget(0, 0xA3);
        assert_eq!(keys.on_key(0xA3, true), Some(Fire::PttPress));
        assert_eq!(keys.on_key(0xA3, true), None);
        assert_eq!(keys.on_key(0xA3, false), None);
    }

    #[test]
    fn another_key_during_push_to_talk_cancels_once() {
        let mut keys = LoneKeys::default();
        keys.retarget(0, 0xA3);
        assert_eq!(keys.on_key(0xA3, true), Some(Fire::PttPress));
        assert_eq!(keys.on_key(0x43, true), Some(Fire::PttChord));
        assert_eq!(keys.on_key(0x43, true), None);
        assert_eq!(keys.on_key(0xA3, false), None);
    }
}
