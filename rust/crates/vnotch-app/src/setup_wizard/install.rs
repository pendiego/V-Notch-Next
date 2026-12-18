//! The installation: the core engine runs as an install job of an `AppSession`. This module
//! starts the job, polls its events into the progress, and stops it when the window closes.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[cfg(not(windows))]
use app_session::{AppSession, AppSessionEvent};
use vnotch_core::setup::install::SetupInstallOptions;
#[cfg(windows)]
use vnotch_rust::sys::app_session::{AppSession, AppSessionEvent};

use crate::i18n;
use crate::log;

use super::system;
use super::wizard::{FINISH, INSTALL, Wizard};

/// Events drained per poll.
const EVENT_BATCH: usize = 64;
/// How long the window waits for a cancelled install to report before it closes.
const STOP_WAIT: Duration = Duration::from_secs(120);
/// Pause between polls while waiting for a cancelled install.
const STOP_POLL: Duration = Duration::from_millis(50);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bar {
    Indeterminate,
    Percent(u16),
    Failed,
}

#[derive(Debug, Clone)]
struct Progress {
    text: String,
    bar: Bar,
}

impl Progress {
    fn preparing() -> Self {
        Self {
            text: i18n::tr("setup.install.preparing"),
            bar: Bar::Indeterminate,
        }
    }
}

/// The installation state of the wizard.
pub struct Install {
    phase: Phase,
    session: Option<(i64, Arc<AppSession>)>,
    job: Option<u64>,
    progress: Progress,
    last_stage: Option<u8>,
}

impl Default for Install {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            session: None,
            job: None,
            progress: Progress::preparing(),
            last_stage: None,
        }
    }
}

impl Install {
    /// Whether the job is running.
    #[must_use]
    pub fn running(&self) -> bool {
        self.phase == Phase::Running
    }

    /// Whether the job finished successfully.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        self.phase == Phase::Done
    }

    /// Whether the job failed and the page offers Back and Cancel.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.phase == Phase::Failed
    }

    /// Forgets a failure before the installation is entered again.
    pub fn clear_failure(&mut self) {
        if self.phase == Phase::Failed {
            self.phase = Phase::Idle;
            self.progress = Progress::preparing();
        }
    }
}

impl Wizard {
    /// Puts the install page in a state for snapshots: running (indeterminate) or failed.
    pub(super) fn fixture_install(&self, failed: bool) {
        if failed {
            self.fail("Access is denied.");
            return;
        }
        let mut install = self.install.borrow_mut();
        install.phase = Phase::Running;
        install.progress = Progress {
            text: i18n::tr("setup.install.copying"),
            bar: Bar::Indeterminate,
        };
    }

    /// Starts the install job unless one is running or already succeeded.
    pub(super) fn begin_install(&self) {
        if self.install.borrow().running() || self.install.borrow().succeeded() {
            return;
        }
        let options = SetupInstallOptions {
            source_directory: self.source.to_string_lossy().into_owned(),
            install_directory: self.location.borrow().path.clone(),
            start_with_windows: self.startup.get(),
            language: self.language.borrow().clone(),
        };
        log::info(
            "SETUP",
            &format!(
                "install start: source={} dir={} startup={} language={}",
                options.source_directory,
                options.install_directory,
                options.start_with_windows,
                options.language
            ),
        );
        match self.start_job(options) {
            Ok(job) => {
                let mut install = self.install.borrow_mut();
                install.phase = Phase::Running;
                install.job = Some(job);
                install.progress = Progress::preparing();
            }
            Err(reason) => self.fail(&reason),
        }
    }

    fn start_job(&self, options: SetupInstallOptions) -> std::result::Result<u64, String> {
        let session = self.session()?;
        session
            .start_install_job(options)
            .map_err(|error| system::message(&error))
    }

    /// The session that runs the job, created on first use.
    fn session(&self) -> std::result::Result<Arc<AppSession>, String> {
        if let Some((_, session)) = self.install.borrow().session.as_ref() {
            return Ok(Arc::clone(session));
        }
        let init = serde_json::json!({ "appVersion": crate::updates::CURRENT_VERSION }).to_string();
        let handle =
            AppSession::create(0, 0, Some(&init)).map_err(|error| system::message(&error))?;
        let session = AppSession::acquire(handle)
            .ok_or_else(|| "installer session unavailable".to_owned())?;
        self.install.borrow_mut().session = Some((handle, Arc::clone(&session)));
        Ok(session)
    }

    /// Applies the job's pending events to the progress.
    pub(super) fn poll_install(&self) {
        let Some(session) = self
            .install
            .borrow()
            .session
            .as_ref()
            .map(|(_, session)| Arc::clone(session))
        else {
            return;
        };
        let mut events = Vec::new();
        session.drain_events(&mut events, EVENT_BATCH);
        for event in events {
            self.apply(event);
        }
    }

    fn apply(&self, event: AppSessionEvent) {
        let job = self.install.borrow().job;
        match event {
            AppSessionEvent::InstallProgress {
                job_id,
                stage_code,
                status_key,
                detail,
                current_step,
                total_steps,
                is_indeterminate,
            } if Some(job_id) == job => {
                self.log_stage(stage_code, status_key);
                let text = i18n::tr(status_key).replace("{0}", detail.as_deref().unwrap_or(""));
                let bar = if is_indeterminate {
                    Bar::Indeterminate
                } else {
                    Bar::Percent(percent(current_step, total_steps))
                };
                self.install.borrow_mut().progress = Progress { text, bar };
            }
            AppSessionEvent::InstallFinished {
                job_id,
                succeeded,
                outcome,
                error,
            } if Some(job_id) == job => {
                let files = outcome.map(|done| done.installed_file_count);
                self.finish_job(succeeded, files, error);
            }
            _ => {}
        }
    }

    fn log_stage(&self, stage: u8, key: &str) {
        let changed = self.install.borrow().last_stage != Some(stage);
        if changed {
            self.install.borrow_mut().last_stage = Some(stage);
            log::info("SETUP", &format!("stage {stage} {key}"));
        }
    }

    fn finish_job(&self, succeeded: bool, files: Option<usize>, error: Option<String>) {
        if !succeeded {
            self.fail(&error.unwrap_or_else(|| "unknown error".to_owned()));
            return;
        }
        log::info(
            "SETUP",
            &format!("install succeeded: {} files", files.unwrap_or(0)),
        );
        {
            let mut install = self.install.borrow_mut();
            install.phase = Phase::Done;
            install.progress = Progress {
                text: i18n::tr("setup.install.complete"),
                bar: Bar::Percent(100),
            };
        }
        if self.current() == INSTALL {
            self.show(FINISH);
        }
    }

    fn fail(&self, reason: &str) {
        log::error("SETUP", &format!("install failed: {reason}"));
        let mut install = self.install.borrow_mut();
        install.phase = Phase::Failed;
        install.progress = Progress {
            text: i18n::tr("setup.install.failed").replace("{0}", reason),
            bar: Bar::Failed,
        };
    }

    /// Stops a running install and releases its session; called after the window closed.
    pub(super) fn shutdown(&self) {
        let job = self.install.borrow().job;
        let running = self.install.borrow().running();
        let session = self.install.borrow_mut().session.take();
        let Some((handle, session)) = session else {
            return;
        };
        if let (true, Some(job)) = (running, job) {
            if !session.cancel_install_job(job) {
                log::error("SETUP", "install job was already finished");
            }
            log::info("SETUP", "install cancelled: the window closed");
            await_stop(&session, job);
        }
        if !AppSession::destroy(handle) {
            log::error("SETUP", "installer session was already gone");
        }
    }
}

/// Waits for a cancelled install to report, so its rollback completes before the process exits.
fn await_stop(session: &AppSession, job: u64) {
    let deadline = Instant::now() + STOP_WAIT;
    let mut events = Vec::new();
    while Instant::now() < deadline {
        events.clear();
        session.drain_events(&mut events, EVENT_BATCH);
        let finished = events.iter().any(
            |event| matches!(event, AppSessionEvent::InstallFinished { job_id, .. } if *job_id == job),
        );
        if finished {
            return;
        }
        thread::sleep(STOP_POLL);
    }
    log::error("SETUP", "install did not report before the window closed");
}

/// Completed share of an install step, in whole percent.
fn percent(current: u32, total: u32) -> u16 {
    let value = current
        .min(total)
        .saturating_mul(100)
        .checked_div(total)
        .unwrap_or(0);
    u16::try_from(value).unwrap_or(100)
}

impl Install {
    /// The progress as the window shows it: the status text, the bar kind (0 indeterminate,
    /// 1 percent, 2 failed) and the percent when the bar is a percent bar.
    pub(super) fn progress_view(&self) -> (String, i32, u16) {
        let (kind, percent) = match self.progress.bar {
            Bar::Indeterminate => (0, 0),
            Bar::Percent(value) => (1, value),
            Bar::Failed => (2, 0),
        };
        (self.progress.text.clone(), kind, percent)
    }
}

/// Linux stand-in for the Windows installer session. The session cannot be created here, so the
/// install job fails at its first step and no method below is reached.
#[cfg(not(windows))]
mod app_session {
    use std::sync::Arc;

    use vnotch_core::VnCoreError;
    use vnotch_core::setup::install::SetupInstallOptions;

    pub enum AppSession {}

    impl AppSession {
        pub fn create(_width: u32, _height: u32, _owner: Option<()>) -> Result<i64, VnCoreError> {
            Err(VnCoreError::Failure(
                "the installer is unavailable on this platform".to_owned(),
            ))
        }

        pub fn acquire(_handle: i64) -> Option<Arc<Self>> {
            None
        }

        pub fn start_install_job(&self, _options: SetupInstallOptions) -> Result<u64, VnCoreError> {
            match *self {}
        }

        pub fn drain_events(&self, _events: &mut Vec<AppSessionEvent>, _max: usize) {
            match *self {}
        }

        pub fn cancel_install_job(&self, _job: u64) -> bool {
            match *self {}
        }

        pub fn destroy(_handle: i64) -> bool {
            false
        }
    }

    pub enum AppSessionEvent {
        InstallProgress {
            job_id: u64,
            stage_code: u8,
            status_key: &'static str,
            detail: Option<String>,
            current_step: u32,
            total_steps: u32,
            is_indeterminate: bool,
        },
        InstallFinished {
            job_id: u64,
            succeeded: bool,
            outcome: Option<InstallOutcome>,
            error: Option<String>,
        },
    }

    pub struct InstallOutcome {
        pub installed_file_count: usize,
    }
}
