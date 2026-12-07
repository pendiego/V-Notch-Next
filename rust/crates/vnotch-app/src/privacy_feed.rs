//! Background reader of microphone, camera, screen-recording and location use, shown as the collapsed notch dot.
//!
//! The monitor host polls on its own actor (1 s while something is in use, 2 s otherwise) and queues a
//! `PrivacyChanged` event per change; the worker only drains those events, like C# `PrivacyModule_StateChanged`.

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use std::thread;
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;

use vnotch_core::privacy::PrivacyIndicatorState;
#[cfg(windows)]
use vnotch_rust::sys::m05::M05Event;
#[cfg(windows)]
use vnotch_rust::sys::m05::privacy::{PrivacyMonitorHost, PrivacyStateSnapshot};

#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::media_feed::Doorbell;

/// Events drained per pass.
#[cfg(windows)]
const EVENT_BATCH: usize = 256;
/// `active_poll_ms` of the monitor host.
#[cfg(windows)]
const ACTIVE_POLL_MS: u32 = 1_000;

#[cfg(windows)]
struct Shared {
    latest: Mutex<Option<PrivacyIndicatorState>>,
    enabled: AtomicBool,
    /// Rung when `enabled` changes, so the worker leaves its wait at once.
    bell: Doorbell,
}

/// Latest privacy state, read on a worker thread while `EnablePrivacyIndicators` is on.
#[cfg(windows)]
pub struct PrivacyFeed {
    shared: Arc<Shared>,
}

#[cfg(windows)]
impl PrivacyFeed {
    /// Starts the worker; with `enabled` false it reports an empty state and leaves the monitor off.
    #[must_use]
    pub fn start(enabled: bool) -> Self {
        let shared = Arc::new(Shared {
            latest: Mutex::new(None),
            enabled: AtomicBool::new(enabled),
            bell: Doorbell::new(),
        });
        let worker_shared = Arc::clone(&shared);
        thread::spawn(move || run(&worker_shared));
        Self { shared }
    }

    /// Turns the monitor on or off (`ApplyPrivacyIndicatorSettings`); off reports an empty state.
    pub fn set_enabled(&self, enabled: bool) {
        if self.shared.enabled.swap(enabled, Ordering::AcqRel) != enabled {
            self.shared.bell.ring();
        }
    }

    /// The newest state, or `None` before the first report.
    #[must_use]
    pub fn latest(&self) -> Option<PrivacyIndicatorState> {
        self.shared.latest.lock().ok()?.clone()
    }

    /// Waits up to `timeout` for the first report; used by the offscreen snapshot.
    #[must_use]
    pub fn wait_first(&self, timeout: Duration) -> Option<PrivacyIndicatorState> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(state) = self.latest() {
                return Some(state);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(windows)]
fn run(shared: &Shared) {
    let mut host: Option<PrivacyMonitorHost> = None;
    let mut events = Vec::new();
    loop {
        if !shared.enabled.load(Ordering::Acquire) {
            if host.take().is_some() {
                log::info("PRIVACY", "monitor stopped");
            }
            publish(shared, PrivacyIndicatorState::default());
            // `set_enabled` rings the bell when the setting changes.
            shared.bell.wait(None);
            continue;
        }
        let monitor = host.get_or_insert_with(|| {
            log::info("PRIVACY", "monitor started");
            let monitor = PrivacyMonitorHost::for_session(0, ACTIVE_POLL_MS);
            monitor.set_enabled(true);
            monitor
        });
        events.clear();
        monitor.events().drain_into(&mut events, EVENT_BATCH);
        let newest = events.iter().rev().find_map(|event| match event {
            M05Event::PrivacyChanged(snapshot) => Some(to_indicator_state(snapshot)),
            _ => None,
        });
        if let Some(state) = newest {
            log_state(&state);
            publish(shared, state);
        }
        // The monitor queues an event per change; `set_enabled` rings the bell.
        shared.bell.wait_with(monitor.events(), None);
    }
}

#[cfg(windows)]
fn publish(shared: &Shared, state: PrivacyIndicatorState) {
    if let Ok(mut slot) = shared.latest.lock() {
        *slot = Some(state);
    }
}

#[cfg(windows)]
/// Maps the monitor snapshot to the indicator state the way C# `PrivacyIndicatorService.ToState` does.
fn to_indicator_state(snapshot: &PrivacyStateSnapshot) -> PrivacyIndicatorState {
    if !snapshot.is_enabled {
        return PrivacyIndicatorState::default();
    }
    let mic_active = snapshot.mic_signal_active;
    PrivacyIndicatorState {
        microphone_in_use: mic_active,
        camera_in_use: !snapshot.camera_apps.is_empty(),
        screen_recording_active: snapshot.screen_recording_active,
        location_in_use: snapshot.location_in_use,
        microphone_consumers: if mic_active {
            snapshot.mic_apps.clone()
        } else {
            Vec::new()
        },
        camera_consumers: snapshot.camera_apps.clone(),
        location_consumers: snapshot.location_apps.clone(),
    }
}

#[cfg(windows)]
fn log_state(state: &PrivacyIndicatorState) {
    log::info(
        "PRIVACY",
        &format!(
            "mic={} camera={} screen={} location={}",
            state.microphone_in_use,
            state.camera_in_use,
            state.screen_recording_active,
            state.location_in_use
        ),
    );
}

/// Privacy monitoring needs the Windows m05 privacy monitor; on this platform it never reports.
#[cfg(not(windows))]
pub struct PrivacyFeed;

#[cfg(not(windows))]
impl PrivacyFeed {
    /// Inert: the monitor is unavailable here, so no state is ever reported.
    #[must_use]
    pub fn start(_enabled: bool) -> Self {
        Self
    }

    /// No monitor on this platform; nothing to switch.
    pub fn set_enabled(&self, _enabled: bool) {}

    /// Always `None`: no monitor on this platform.
    #[must_use]
    pub fn latest(&self) -> Option<PrivacyIndicatorState> {
        None
    }

    /// Always `None` at once: no monitor on this platform.
    #[must_use]
    pub fn wait_first(&self, _timeout: Duration) -> Option<PrivacyIndicatorState> {
        None
    }
}
