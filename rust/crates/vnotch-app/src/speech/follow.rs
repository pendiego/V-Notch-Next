use vnotch_core::settings::model::NotchSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowState {
    Off,
    Starting,
    Listening,
    Unavailable(&'static str),
}

#[cfg(windows)]
pub use imp::{follow_heard, follow_start, follow_state, follow_stop};

#[cfg(not(windows))]
pub const fn follow_start(_settings: &NotchSettings) {}

#[cfg(not(windows))]
pub const fn follow_stop() {}

#[cfg(not(windows))]
#[must_use]
pub const fn follow_state() -> FollowState {
    FollowState::Off
}

#[cfg(not(windows))]
#[must_use]
pub const fn follow_heard() -> (u64, String) {
    (0, String::new())
}

#[cfg(windows)]
mod imp {
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use vnotch_core::speech::Layout;

    use super::{FollowState, NotchSettings};
    use crate::log;
    use crate::speech::transcribe::LivePartials;
    use crate::speech::{
        Control, Input, InstallState, PHASE, Phase, install_state, layout, lock, mic, options,
        transcribe,
    };

    const RECORD_SECS: u32 = 60;

    struct Shared {
        state: FollowState,
        generation: u64,
        heard: String,
    }

    static SHARED: Mutex<Shared> = Mutex::new(Shared {
        state: FollowState::Off,
        generation: 0,
        heard: String::new(),
    });

    pub fn follow_start(settings: &NotchSettings) {
        let mut phase = lock(&PHASE);
        match &*phase {
            Phase::Following { .. } => return,
            Phase::Idle => {}
            Phase::Listening { .. } | Phase::Transcribing => {
                lock(&SHARED).state = FollowState::Unavailable("speech.install.busy");
                return;
            }
        }
        let ready =
            settings.speech_to_text_enabled && install_state(settings) == InstallState::Installed;
        let Some(layout) = layout().filter(|_| ready) else {
            lock(&SHARED).state = FollowState::Unavailable("prompter.voiceOff");
            return;
        };
        let options = options(&layout, settings);
        let input = Input {
            device_id: settings.speech_to_text_microphone.clone(),
            gain: settings.speech_to_text_input_gain as f32,
        };
        let control = Arc::new(Control::default());
        let worker = Arc::clone(&control);
        lock(&SHARED).state = FollowState::Starting;
        match thread::Builder::new()
            .name("speech-follow".to_owned())
            .spawn(move || run(&layout, &options, &input, &worker))
        {
            Ok(_) => *phase = Phase::Following { control },
            Err(e) => {
                log::error("SPEECH", &format!("follow thread: {e}"));
                lock(&SHARED).state = FollowState::Unavailable("speech.error.mic");
            }
        }
    }

    pub fn follow_stop() {
        let mut phase = lock(&PHASE);
        if let Phase::Following { control } = &*phase {
            control.stop.store(true, Ordering::Release);
            *phase = Phase::Idle;
        }
        let mut shared = lock(&SHARED);
        shared.state = FollowState::Off;
        shared.heard.clear();
    }

    #[must_use]
    pub fn follow_state() -> FollowState {
        lock(&SHARED).state
    }

    #[must_use]
    pub fn follow_heard() -> (u64, String) {
        let shared = lock(&SHARED);
        (shared.generation, shared.heard.clone())
    }

    fn publish_if_active(control: &Control, change: impl FnOnce(&mut Shared)) {
        {
            let mut shared = lock(&SHARED);
            if control.stop.load(Ordering::Acquire) {
                return;
            }
            change(&mut shared);
        }
        crate::notch::wake();
    }

    fn unavailable(control: &Control, reason: &'static str) {
        publish_if_active(control, |s| s.state = FollowState::Unavailable(reason));
        control.stop.store(true, Ordering::Release);
    }

    fn run(layout: &Layout, options: &transcribe::Options, input: &Input, control: &Arc<Control>) {
        let mut pending = transcribe::prepare(layout, options);
        let mut listening = false;
        while !control.stop.load(Ordering::Acquire) {
            let capture = match mic::Capture::open(&input.device_id, input.gain) {
                Ok(capture) => capture,
                Err(e) => {
                    log::error("SPEECH", &format!("microphone not started: {e}"));
                    unavailable(control, "speech.error.mic");
                    break;
                }
            };
            let rate = capture.rate();
            let recorded = capture.record(&control.stop, RECORD_SECS, |samples, _| {
                if let Some(text) = pending.partial(samples, rate) {
                    publish_if_active(control, |s| {
                        s.generation += 1;
                        s.heard = text;
                    });
                }
                match pending.live_partials() {
                    LivePartials::Unavailable => unavailable(control, "prompter.voiceSlow"),
                    LivePartials::Available if !listening => {
                        listening = true;
                        publish_if_active(control, |s| s.state = FollowState::Listening);
                    }
                    LivePartials::Available | LivePartials::Loading => {}
                }
            });
            if let Err(e) = recorded {
                log::error("SPEECH", &format!("recording failed: {e}"));
                unavailable(control, "speech.error.mic");
            }
        }
        let mut phase = lock(&PHASE);
        if matches!(&*phase, Phase::Following { control: current } if Arc::ptr_eq(current, control))
        {
            *phase = Phase::Idle;
        }
    }
}
