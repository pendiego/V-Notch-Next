//! Push-to-talk: dictation runs while the shortcut is held. `RegisterHotKey` reports no key-up, so a small thread polls
//! the key state until the shortcut is let go, then stops (types) or cancels the dictation.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::settings::model::NotchSettings;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};

use super::{Control, InstallState, Phase, PHASE, install_state, listen, lock};
use crate::log;

/// How often the shortcut's keys are sampled.
const POLL: Duration = Duration::from_millis(20);
/// A hold shorter than this is an accidental tap: the dictation is thrown away instead of typing nothing.
const MIN_HOLD: Duration = Duration::from_millis(250);

/// What a press of the shortcut does.
#[derive(Debug, PartialEq, Eq)]
enum Press {
    /// Start recording and watch for the release.
    Start,
    /// A dictation already records (toggle or an earlier press): end it like the normal shortcut.
    Stop,
    /// The previous dictation is still being transcribed.
    Ignore,
}

/// What the release of the shortcut does.
#[derive(Debug, PartialEq, Eq)]
enum Release {
    Stop,
    Cancel,
}

fn on_press(phase_listening: bool, phase_transcribing: bool) -> Press {
    if phase_listening {
        Press::Stop
    } else if phase_transcribing {
        Press::Ignore
    } else {
        Press::Start
    }
}

fn on_release(held: Duration) -> Release {
    if held < MIN_HOLD { Release::Cancel } else { Release::Stop }
}

/// The push-to-talk shortcut text to register: the settings' one when voice typing is on and its model installed,
/// else empty.
#[must_use]
pub fn hotkey_gesture(settings: &NotchSettings) -> String {
    if settings.speech_to_text_enabled && install_state(settings) == InstallState::Installed {
        settings.speech_to_text_ptt_hotkey.clone()
    } else {
        String::new()
    }
}

/// The push-to-talk shortcut was pressed (`WM_HOTKEY`). Never waits for the release.
pub fn press(settings: &NotchSettings) {
    let begun = Instant::now();
    let mut phase = lock(&PHASE);
    match on_press(matches!(*phase, Phase::Listening { .. }), matches!(*phase, Phase::Transcribing)) {
        Press::Ignore => {}
        Press::Stop => {
            if let Phase::Listening { control, .. } = &*phase {
                control.stop.store(true, Ordering::Release);
            }
        }
        Press::Start => {
            let Ok((mods, vk)) = crate::notch::hotkey::parse(&settings.speech_to_text_ptt_hotkey) else {
                return;
            };
            // The watcher starts before the microphone opens, so a release during start-up is timed when it happens.
            let (session, sessions) = mpsc::channel();
            let spawned = thread::Builder::new()
                .name("speech-ptt".to_owned())
                .spawn(move || watch(&sessions, mods, vk, begun));
            if let Err(e) = spawned {
                log::error("SPEECH", &format!("push-to-talk watcher not started: {e}"));
                return;
            }
            let Some(control) = listen(settings) else { return };
            *phase = Phase::Listening {
                control: Arc::clone(&control),
                gesture: settings.speech_to_text_hotkey.clone(),
            };
            drop(phase);
            let _ = session.send(control);
        }
    }
}

/// Polls the shortcut from the press until it is released or the dictation ends by other means, then ends the
/// dictation. The session arrives on `sessions` once the microphone is open; none arrives if it did not start.
fn watch(sessions: &Receiver<Arc<Control>>, mods: u32, vk: u32, begun: Instant) {
    let mut control = None;
    while shortcut_down(mods, vk) {
        if control.is_none() {
            match sessions.try_recv() {
                Ok(c) => control = Some(c),
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            }
        }
        if control.as_ref().is_some_and(|c| c.stop.load(Ordering::Acquire)) {
            return;
        }
        thread::sleep(POLL);
    }
    let held = begun.elapsed();
    let Some(control) = control.or_else(|| sessions.recv().ok()) else {
        return;
    };
    // A newer dictation must not be ended by an old watcher.
    let current = matches!(&*lock(&PHASE), Phase::Listening { control: c, .. } if Arc::ptr_eq(c, &control));
    if !current {
        return;
    }
    match on_release(held) {
        Release::Stop => control.stop.store(true, Ordering::Release),
        Release::Cancel => super::cancel(),
    }
}

/// Whether the main key and every modifier of the shortcut are down.
fn shortcut_down(mods: u32, vk: u32) -> bool {
    let down = |key: u32| {
        // SAFETY: reads the asynchronous key state; no pointers.
        let state = unsafe { GetAsyncKeyState(key as i32) };
        state < 0
    };
    down(vk)
        && (mods & MOD_CONTROL == 0 || down(u32::from(VK_CONTROL)))
        && (mods & MOD_ALT == 0 || down(u32::from(VK_MENU)))
        && (mods & MOD_SHIFT == 0 || down(u32::from(VK_SHIFT)))
        && (mods & MOD_WIN == 0 || down(u32::from(VK_LWIN)) || down(u32::from(VK_RWIN)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn press_starts_only_when_idle() {
        assert_eq!(on_press(false, false), Press::Start);
        assert_eq!(on_press(true, false), Press::Stop);
        assert_eq!(on_press(false, true), Press::Ignore);
    }

    #[test]
    fn release_types_after_a_hold_and_cancels_a_tap() {
        assert_eq!(on_release(Duration::from_millis(900)), Release::Stop);
        assert_eq!(on_release(MIN_HOLD), Release::Stop);
        assert_eq!(on_release(Duration::from_millis(80)), Release::Cancel);
    }
}
