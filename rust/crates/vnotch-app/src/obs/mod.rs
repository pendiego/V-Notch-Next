//! The OBS Studio hub: one worker keeps the connection to OBS's WebSocket server open while the pill's OBS source or
//! the OBS tab is on, and owns the session, its commands and the phase the notch shows.

use std::sync::{Condvar, Mutex, MutexGuard, Once, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::pill_status::obs::{self, Command, Recording};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::settings::model::NotchSettings;

use crate::log;

pub mod install;
mod session;

const CONNECTING_GRACE: Duration = Duration::from_secs(20);
/// Retry after OBS refused authentication.
const REFUSED_WAIT: Duration = Duration::from_secs(30);
/// Wait between checks with the OBS page open.
const SHOWN_WAIT: Duration = Duration::from_secs(1);
/// Wait between checks without the OBS page.
const HIDDEN_WAIT: Duration = Duration::from_secs(4);

/// What a connected OBS is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    /// Recording timer state.
    pub recording: Recording,
    /// Whether streaming is running.
    pub streaming: bool,
    /// Scene names in UI order.
    pub scenes: Vec<String>,
    /// Current program scene; empty when unknown.
    pub scene: String,
}

/// The hub's state, as the notch draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Looking for OBS or connecting; neutral initial state.
    Connecting,
    /// OBS Studio was not found.
    Missing,
    /// OBS is closed. `ready` is whether its config already enables the WebSocket server.
    Closed {
        /// Whether the server is already enabled in OBS's config file.
        ready: bool,
        /// Whether the last attempt to open OBS or enable its server failed.
        failed: bool,
    },
    /// OBS is open, but its WebSocket server is not answering.
    ServerOff,
    /// OBS requires a password that was not usable, or closed before identifying.
    Refused,
    /// Connected to OBS's WebSocket server.
    Connected(Live),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Glance {
    /// Elapsed recording seconds, frozen when paused; `None` when not recording.
    pub elapsed: Option<u64>,
    /// Whether recording is running (the clock must redraw).
    pub counting: bool,
    /// Whether streaming is running.
    pub streaming: bool,
}

/// Why a session ended with an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Fault {
    /// OBS requires a password and none was usable, or closed before identifying.
    Refused,
    /// Any other connection or protocol error.
    Broken(String),
}

struct State {
    enabled: bool,
    port: u16,
    password: String,
    shown: bool,
    want_open: bool,
    phase: Phase,
    commands: Vec<Command>,
    changed: bool,
}

impl State {
    const fn new() -> Self {
        Self {
            enabled: false,
            port: 4455,
            password: String::new(),
            shown: false,
            want_open: false,
            phase: Phase::Connecting,
            commands: Vec::new(),
            changed: false,
        }
    }
}

pub(crate) struct Hub {
    state: Mutex<State>,
    wake: Condvar,
}

impl Hub {
    pub(crate) const fn new() -> Self {
        Self {
            state: Mutex::new(State::new()),
            wake: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_phase(&self, phase: Phase) {
        let changed = {
            let mut state = self.lock();
            if state.phase == phase {
                false
            } else {
                if !matches!(phase, Phase::Connected(_)) {
                    state.commands.clear();
                }
                state.phase = phase;
                state.changed = true;
                true
            }
        };
        if changed {
            crate::notch::wake();
        }
    }

    pub(crate) fn configure(&self, cfg: &NotchSettings) {
        let enabled = cfg.pill_status_obs
            || crate::widgets::notch_chrome::initial_tabs(cfg).contains(&NotchView::Obs);
        let port = u16::try_from(cfg.obs_websocket_port).unwrap_or(4455);
        let password = cfg.obs_websocket_password.clone().unwrap_or_default();
        let mut phase_changed = false;
        {
            let mut state = self.lock();
            if state.enabled == enabled && state.port == port && state.password == password {
                return;
            }
            state.enabled = enabled;
            state.port = port;
            state.password = password;
            if !enabled {
                state.want_open = false;
                state.commands.clear();
                if state.phase != Phase::Connecting {
                    state.phase = Phase::Connecting;
                    state.changed = true;
                    phase_changed = true;
                }
            }
        }
        self.wake.notify_all();
        if phase_changed {
            crate::notch::wake();
        }
    }

    pub(crate) fn watch(&self, shown: bool) {
        let mut state = self.lock();
        if state.shown == shown {
            return;
        }
        state.shown = shown;
        drop(state);
        self.wake.notify_all();
    }

    pub(crate) fn request_open(&self) {
        {
            let mut state = self.lock();
            if state.want_open || !matches!(state.phase, Phase::Closed { .. }) {
                return;
            }
            state.want_open = true;
        }
        self.wake.notify_all();
    }

    pub(crate) fn send(&self, command: Command) {
        {
            let mut state = self.lock();
            if !matches!(state.phase, Phase::Connected(_)) {
                return;
            }
            state.commands.push(command);
        }
        self.wake.notify_all();
    }

    fn enabled(&self) -> bool {
        self.lock().enabled
    }

    fn shown(&self) -> bool {
        self.lock().shown
    }

    fn take_commands(&self) -> Vec<Command> {
        std::mem::take(&mut self.lock().commands)
    }

    fn take_open_request(&self) -> bool {
        let mut state = self.lock();
        let requested = std::mem::replace(&mut state.want_open, false);
        requested && matches!(state.phase, Phase::Closed { .. })
    }

    fn typed(&self) -> (u16, String) {
        let state = self.lock();
        (state.port, state.password.clone())
    }

    fn publish(&self, live: &Live) {
        self.set_phase(Phase::Connected(live.clone()));
    }

    pub(crate) fn phase(&self) -> Phase {
        self.lock().phase.clone()
    }

    pub(crate) fn glance(&self) -> Glance {
        let state = self.lock();
        match &state.phase {
            Phase::Connected(live) => Glance {
                elapsed: live.recording.elapsed_secs(Instant::now()),
                counting: matches!(live.recording, Recording::Running { .. }),
                streaming: live.streaming,
            },
            _ => Glance::default(),
        }
    }

    pub(crate) fn take_changed(&self) -> bool {
        std::mem::take(&mut self.lock().changed)
    }

    fn server_ready() -> bool {
        install::config_path()
            .and_then(|path| obs::server_config(&path))
            .is_some_and(|config| config.enabled)
    }

    fn server_disabled_in_file() -> bool {
        install::config_path()
            .and_then(|path| obs::server_config(&path))
            .is_some_and(|config| !config.enabled)
    }

    fn wait_worker(&self) {
        let wait = match self.phase() {
            Phase::Refused => REFUSED_WAIT,
            _ if self.shown() => SHOWN_WAIT,
            _ => HIDDEN_WAIT,
        };
        let state = self.lock();
        let _ = self.wake.wait_timeout(state, wait);
    }

    fn run(&self) {
        let mut running_since: Option<Instant> = None;
        let mut dropped_at: Option<Instant> = None;
        let mut last_error = String::new();
        loop {
            {
                let mut state = self.lock();
                while !state.enabled {
                    state = self.wake.wait(state).unwrap_or_else(PoisonError::into_inner);
                }
            }
            if !self.enabled() {
                continue;
            }
            let open_requested = self.take_open_request();
            if !install::running() {
                running_since = None;
                dropped_at = None;
                let Some(exe) = install::executable() else {
                    self.set_phase(Phase::Missing);
                    self.wait_worker();
                    continue;
                };
                if open_requested {
                    self.set_phase(Phase::Connecting);
                    let ready = Self::server_ready();
                    let outcome = if ready {
                        Ok(())
                    } else {
                        install::enable()
                    }
                    .and_then(|()| install::launch(&exe));
                    match outcome {
                        Ok(()) => self.set_phase(Phase::Connecting),
                        Err(reason) => {
                            if reason != last_error {
                                log::error("OBS", &reason);
                                last_error = reason;
                            }
                            let ready = Self::server_ready();
                            self.set_phase(Phase::Closed {
                                ready,
                                failed: true,
                            });
                        }
                    }
                } else {
                    let failed = matches!(self.phase(), Phase::Closed { failed: true, .. });
                    self.set_phase(Phase::Closed {
                        ready: Self::server_ready(),
                        failed,
                    });
                }
                self.wait_worker();
                continue;
            }
            running_since.get_or_insert_with(Instant::now);
            let (typed_port, typed_password) = self.typed();
            let own = install::config_path().and_then(|path| obs::server_config(&path));
            let (port, password) = obs::endpoint((typed_port, &typed_password), own.as_ref());
            let outcome = session::session(self, port, password);
            let was_connected = matches!(self.phase(), Phase::Connected(_));
            match outcome {
                Ok(()) => self.set_phase(Phase::Connecting),
                Err(Fault::Refused) => self.set_phase(Phase::Refused),
                Err(Fault::Broken(reason)) => {
                    if reason != last_error {
                        log::error("OBS", &reason);
                        last_error = reason;
                    }
                    if was_connected {
                        dropped_at = Some(Instant::now());
                    }
                    let now = Instant::now();
                    let recent = running_since
                        .is_some_and(|at| now.duration_since(at) < CONNECTING_GRACE)
                        || dropped_at.is_some_and(|at| now.duration_since(at) < CONNECTING_GRACE);
                    if !Self::server_disabled_in_file() && recent {
                        self.set_phase(Phase::Connecting);
                    } else {
                        self.set_phase(Phase::ServerOff);
                    }
                }
            }
            self.wait_worker();
        }
    }
}

static HUB: Hub = Hub::new();
static START: Once = Once::new();

fn ensure_started() {
    if std::env::var_os("VNOTCH_OBS_SAMPLE").is_some() {
        return;
    }
    START.call_once(|| {
        if let Err(err) = thread::Builder::new()
            .name("obs-hub".to_owned())
            .spawn(|| HUB.run())
        {
            log::error("OBS", &format!("OBS hub thread not started: {err}"));
        }
    });
}

/// Applies the settings: the session runs while the pill's OBS source or the OBS tab is on.
pub fn configure(cfg: &NotchSettings) {
    if std::env::var_os("VNOTCH_OBS_SAMPLE").is_some() {
        return;
    }
    HUB.configure(cfg);
    ensure_started();
}

/// Tells the hub whether the OBS page is open, so it polls and reads faster while it is.
pub fn watch(shown: bool) {
    HUB.watch(shown);
    ensure_started();
}

/// Asks the worker to enable OBS's WebSocket server if needed and open OBS.
pub fn open() {
    HUB.request_open();
    ensure_started();
}

/// Sends a command to OBS; discarded unless the hub is connected.
pub fn send(command: Command) {
    HUB.send(command);
}

/// The current phase.
#[must_use]
pub fn phase() -> Phase {
    HUB.phase()
}

/// The pill's view of the connected OBS.
#[must_use]
pub fn glance() -> Glance {
    HUB.glance()
}

/// Whether the phase changed since the last call; the notch repaints when it did.
#[must_use]
pub fn take_changed() -> bool {
    HUB.take_changed()
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    fn wait_for(timeout: Duration, mut check: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if check() {
                return true;
            }
            thread::sleep(Duration::from_millis(100));
        }
        check()
    }

    struct Disable;

    impl Drop for Disable {
        fn drop(&mut self) {
            configure(&NotchSettings::default());
            watch(false);
        }
    }

    struct StopRecording<'a> {
        hub: &'a Hub,
        armed: bool,
    }

    impl StopRecording<'_> {
        fn disarm(&mut self) {
            self.armed = false;
        }
    }

    impl Drop for StopRecording<'_> {
        fn drop(&mut self) {
            if !self.armed || !matches!(self.hub.phase(), Phase::Connected(_)) {
                return;
            }
            self.hub.send(Command::StopRecord);
            let _ = wait_for(Duration::from_secs(5), || {
                matches!(
                    self.hub.phase(),
                    Phase::Connected(Live {
                        recording: Recording::Off,
                        ..
                    })
                )
            });
        }
    }

    #[test]
    fn open_request_is_ignored_outside_closed_and_consumed_once() {
        let hub = Hub::new();
        let cfg = NotchSettings {
            pill_status_obs: true,
            ..NotchSettings::default()
        };
        hub.configure(&cfg);
        hub.request_open();
        assert!(!hub.take_open_request());
        hub.set_phase(Phase::Closed {
            ready: true,
            failed: false,
        });
        hub.request_open();
        hub.request_open();
        hub.set_phase(Phase::Connecting);
        assert!(!hub.take_open_request());
        hub.set_phase(Phase::Closed {
            ready: true,
            failed: false,
        });
        hub.request_open();
        assert!(hub.take_open_request());
        assert!(!hub.take_open_request());
    }

    #[test]
    fn a_busy_abort_guard_sends_nothing() {
        let hub = Hub::new();
        let cfg = NotchSettings {
            pill_status_obs: true,
            ..NotchSettings::default()
        };
        hub.configure(&cfg);
        hub.set_phase(Phase::Connected(Live {
            recording: Recording::Running {
                base_secs: 1,
                since: Instant::now(),
            },
            streaming: false,
            scenes: Vec::new(),
            scene: "Main".to_owned(),
        }));
        let guard = StopRecording {
            hub: &hub,
            armed: false,
        };
        drop(guard);
        assert!(hub.take_commands().is_empty());
    }

    #[test]
    fn an_armed_guard_stops_even_before_running_is_reported() {
        let hub = Hub::new();
        let cfg = NotchSettings {
            pill_status_obs: true,
            ..NotchSettings::default()
        };
        hub.configure(&cfg);
        hub.set_phase(Phase::Connected(Live {
            recording: Recording::Off,
            streaming: false,
            scenes: Vec::new(),
            scene: "Main".to_owned(),
        }));
        let guard = StopRecording {
            hub: &hub,
            armed: true,
        };
        drop(guard);
        assert_eq!(hub.take_commands(), [Command::StopRecord]);
    }

    #[test]
    #[ignore = "uses the real OBS Studio and leaves a short recording in the recordings folder"]
    fn live_smoke() {
        let cfg = NotchSettings {
            pill_status_obs: true,
            obs_websocket_password: Some(String::new()),
            ..NotchSettings::default()
        };
        configure(&cfg);
        watch(true);
        let _disable = Disable;
        assert!(
            wait_for(Duration::from_secs(15), || matches!(phase(), Phase::Connected(_))),
            "OBS did not connect: {:?}",
            phase()
        );
        let live = match phase() {
            Phase::Connected(live) => live,
            other => panic!("expected Connected, got {other:?}"),
        };
        assert!(
            live.recording == Recording::Off && !live.streaming,
            "OBS is already recording or streaming; aborting live_smoke"
        );
        let mut stop_guard = StopRecording {
            hub: &HUB,
            armed: true,
        };
        send(Command::StartRecord);
        assert!(
            wait_for(Duration::from_secs(8), || {
                matches!(
                    phase(),
                    Phase::Connected(Live {
                        recording: Recording::Running { .. },
                        ..
                    })
                )
            }),
            "recording did not start: {:?}",
            phase()
        );
        thread::sleep(Duration::from_secs(3));
        send(Command::PauseRecord);
        assert!(
            wait_for(Duration::from_secs(8), || {
                matches!(
                    phase(),
                    Phase::Connected(Live {
                        recording: Recording::Paused { .. },
                        ..
                    })
                )
            }),
            "recording did not pause: {:?}",
            phase()
        );
        assert!(!glance().counting, "a paused recording must not count");
        send(Command::ResumeRecord);
        assert!(
            wait_for(Duration::from_secs(8), || {
                matches!(
                    phase(),
                    Phase::Connected(Live {
                        recording: Recording::Running { .. },
                        ..
                    })
                )
            }),
            "recording did not resume: {:?}",
            phase()
        );
        send(Command::StopRecord);
        assert!(
            wait_for(Duration::from_secs(8), || {
                matches!(
                    phase(),
                    Phase::Connected(Live {
                        recording: Recording::Off,
                        ..
                    })
                )
            }),
            "recording did not stop: {:?}",
            phase()
        );
        stop_guard.disarm();
        if let Phase::Connected(live) = phase()
            && let Some(other) = live.scenes.iter().find(|name| *name != &live.scene).cloned()
        {
            let original = live.scene.clone();
            send(Command::SetScene(other.clone()));
            assert!(
                wait_for(Duration::from_secs(5), || {
                    matches!(phase(), Phase::Connected(Live { ref scene, .. }) if *scene == other)
                }),
                "scene did not change: {:?}",
                phase()
            );
            send(Command::SetScene(original.clone()));
            assert!(
                wait_for(Duration::from_secs(5), || {
                    matches!(phase(), Phase::Connected(Live { ref scene, .. }) if *scene == original)
                }),
                "scene did not change back: {:?}",
                phase()
            );
        }
    }
}
