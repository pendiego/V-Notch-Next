//! Update checks, changelog pages and verified installer downloads, driven through the core
//! `UpdaterHost`. One process-wide service: windows read [`UpdateState`] snapshots, and an event
//! thread applies the updater's events as they arrive and wakes the notch and the settings window.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, Once, OnceLock, PoisonError};

#[cfg(not(windows))]
use host::{
    DownloadVerifyRequest, UpdateCheckRequest, UpdaterEvent, UpdaterHost, UpdaterHostConfig,
    build_changelog_page_url,
};
use vnotch_core::updater::{
    ChangelogMergeRequest, ChangelogSnapshot, ReleaseInfo, UpdateSecurityPolicy,
};
#[cfg(windows)]
use vnotch_rust::sys::m03::updater::{
    DownloadVerifyRequest, UpdateCheckRequest, UpdaterEvent, UpdaterHost, UpdaterHostConfig,
    build_changelog_page_url,
};

use crate::{i18n, log, settings};

/// The running application version, the same one the feed comparisons use.
pub const CURRENT_VERSION: &str = env!("VNOTCH_APP_VERSION");
const PUBLIC_KEY_PEM: &str = include_str!("../../../../Security/update-public-key.pem");
const CACHE_FILE_NAME: &str = "update-cache.json";
const EVENT_BATCH: usize = 64;
/// How long the event thread sleeps on an empty queue before it looks again.
const EVENT_WAIT_MS: u32 = 60_000;
/// Updates come from this fork's own signed releases (`pendiego/V-Notch-Next`): the feed, trusted
/// download hosts and signing key are the fork's.
const ENABLED: bool = true;

/// Outcome of the latest update check.
#[derive(Debug, Clone, Default)]
pub enum CheckState {
    /// No check has run yet.
    #[default]
    Idle,
    /// A check is in flight.
    Checking,
    /// The newest published release is the running version.
    Current,
    /// A newer, manifest-verified release exists.
    Available(ReleaseInfo),
    /// The check failed with this message.
    Failed(String),
}

/// State of the installer download for the release on offer.
#[derive(Debug, Clone, Default)]
pub enum DownloadState {
    /// Nothing downloaded or running.
    #[default]
    Idle,
    /// Download in progress.
    Running {
        /// Bytes received so far.
        downloaded: u64,
        /// Total size when the server reports it.
        total: Option<u64>,
    },
    /// The installer is downloaded and its signature and hash verified.
    Ready(PathBuf),
    /// The download or verification failed.
    Failed(String),
}

/// Snapshot of everything the update windows show.
#[derive(Debug, Clone, Default)]
pub struct UpdateState {
    /// Latest check result.
    pub check: CheckState,
    /// Latest installer download.
    pub download: DownloadState,
    /// Changelog pages merged so far.
    pub changelog: Option<ChangelogSnapshot>,
    /// Message of the last failed changelog page.
    pub changelog_error: Option<String>,
    /// Whether a changelog page is being fetched.
    pub changelog_loading: bool,
}

#[derive(Debug, Clone, Copy)]
enum Job {
    Check,
    Changelog { page: u32 },
    Download,
}

/// A finished feed request (update check or changelog page).
struct FeedReply {
    has_more: bool,
    releases: Vec<ReleaseInfo>,
    cancelled: bool,
    failure: Option<String>,
}

/// A finished installer download.
struct DownloadReply {
    verified: bool,
    path: Option<String>,
    cancelled: bool,
    failure: Option<String>,
}

/// Owns the core updater and the job bookkeeping that maps its events back to requests.
pub struct UpdateService {
    host: UpdaterHost,
    jobs: Mutex<HashMap<u64, Job>>,
    state: Mutex<UpdateState>,
}

static SERVICE: OnceLock<UpdateService> = OnceLock::new();
static EVENT_THREAD: Once = Once::new();

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `%LOCALAPPDATA%\V-Notch\update-cache.json`, the feed cache shared with the core.
fn cache_path() -> Option<String> {
    settings::local_dir().map(|dir| dir.join(CACHE_FILE_NAME).to_string_lossy().into_owned())
}

fn failure_text(error_code: Option<&'static str>, error: Option<String>) -> Option<String> {
    error.or_else(|| error_code.map(str::to_owned))
}

/// Creates the process-wide update service on first use and returns it.
///
/// # Errors
/// Returns a message when the core updater cannot start its runtime.
pub fn init() -> Result<&'static UpdateService, String> {
    if !ENABLED {
        return Err("updates are disabled: this fork has no release feed of its own".to_owned());
    }
    if let Some(service) = SERVICE.get() {
        return Ok(service);
    }
    let host = UpdaterHost::with_config(UpdaterHostConfig {
        target_hwnd: 0,
        current_version: CURRENT_VERSION.to_owned(),
        feed_url: None,
        cache_path: cache_path(),
        public_key_pem: Some(PUBLIC_KEY_PEM.to_owned()),
    })
    .map_err(|e| format!("updater init failed: {e}"))?;
    let service = UpdateService {
        host,
        jobs: Mutex::new(HashMap::new()),
        state: Mutex::new(UpdateState::default()),
    };
    let service = SERVICE.get_or_init(|| service);
    EVENT_THREAD.call_once(|| spawn_event_thread(service));
    Ok(service)
}

/// Spawns the thread that applies updater events as they arrive, launches a click-started install
/// and wakes the notch and the settings window.
fn spawn_event_thread(service: &'static UpdateService) {
    let spawned = std::thread::Builder::new()
        .name("vnotch-updates".to_owned())
        .spawn(move || {
            loop {
                if service.host.wait_events(EVENT_WAIT_MS) {
                    service.pump();
                    crate::notch::status::update_changed();
                    crate::notch::wake();
                    crate::settings_ui::request_repaint();
                }
            }
        });
    if let Err(e) = spawned {
        log::error("UPDATE", &format!("event thread failed to start: {e}"));
    }
}

/// The update service, once [`init`] has succeeded.
#[must_use]
pub fn service() -> Option<&'static UpdateService> {
    SERVICE.get()
}

/// Starts the installer accepted for an update: `<installer> --update`, which replaces the
/// installed files the same way the legacy shell did. The caller then closes the app.
///
/// # Errors
/// Returns a message when the installer cannot be started.
pub fn launch_installer(installer: &Path) -> Result<(), String> {
    let dir = installer.parent().unwrap_or_else(|| Path::new("."));
    Command::new(installer)
        .arg("--update")
        .current_dir(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not start installer: {e}"))
}

impl UpdateService {
    /// A copy of the current state for display.
    #[must_use]
    pub fn snapshot(&self) -> UpdateState {
        locked(&self.state).clone()
    }

    /// The check and download states alone, for the settings rows that paint on every frame.
    #[must_use]
    pub fn status(&self) -> (CheckState, DownloadState) {
        let state = locked(&self.state);
        (state.check.clone(), state.download.clone())
    }

    /// Starts a feed check; the result lands in [`UpdateState::check`] once the event thread
    /// applies it.
    pub fn check(&self, include_prereleases: bool) {
        log::info("UPDATE", "check started");
        locked(&self.state).check = CheckState::Checking;
        self.start_job(Job::Check, |host| {
            host.start_check_async(UpdateCheckRequest {
                current_version: CURRENT_VERSION.to_owned(),
                include_prereleases,
                cached_etag: None,
                feed_url: None,
                force_refresh: true,
                use_feed_cache: true,
            })
        });
    }

    /// Fetches one page of published releases for the changelog window.
    pub fn load_changelog_page(&self, page: u32) {
        locked(&self.state).changelog_loading = true;
        self.start_job(Job::Changelog { page }, |host| {
            host.start_changelog_page_async(page, build_changelog_page_url(page))
        });
    }

    /// Starts downloading `release`'s installer into `directory`, verifying its signed manifest.
    ///
    /// # Errors
    /// Returns a message when the installer name is not a plain file name or the directory cannot
    /// be created.
    pub fn start_download(&self, release: &ReleaseInfo, directory: &Path) -> Result<(), String> {
        let name = Path::new(&release.installer_name)
            .file_name()
            .filter(|n| n.to_string_lossy() == release.installer_name)
            .ok_or_else(|| "installer name is not a plain file name".to_owned())?;
        std::fs::create_dir_all(directory).map_err(|e| format!("create download dir: {e}"))?;
        let destination = directory.join(name);
        locked(&self.state).download = DownloadState::Running {
            downloaded: 0,
            total: None,
        };
        self.start_job(Job::Download, |host| {
            host.start_download_and_verify_async(DownloadVerifyRequest {
                download_url: release.download_url.clone(),
                manifest_url: release.manifest_url.clone(),
                manifest_signature_url: release.manifest_signature_url.clone(),
                public_key_pem: PUBLIC_KEY_PEM.to_owned(),
                expected_version: release.version.clone(),
                expected_installer: release.installer_name.clone(),
                current_version: CURRENT_VERSION.to_owned(),
                destination_path: destination.to_string_lossy().into_owned(),
                security_policy: UpdateSecurityPolicy::default(),
                expected_sha256: None,
            })
        });
        log::info("UPDATE", &format!("download started {}", release.version));
        Ok(())
    }

    /// Starts a job and records it as `job` under one hold of the job table, so the event thread
    /// cannot see the job's first event (a cached reply is queued before the id returns) and drop it
    /// as unknown.
    fn start_job(&self, job: Job, start: impl FnOnce(&UpdaterHost) -> u64) {
        let mut jobs = locked(&self.jobs);
        let id = start(&self.host);
        jobs.insert(id, job);
    }

    /// Applies up to [`EVENT_BATCH`] queued updater events to the state.
    fn pump(&self) {
        for event in self.host.drain_events(EVENT_BATCH) {
            self.apply(event);
        }
    }

    fn apply(&self, event: UpdaterEvent) {
        match event {
            UpdaterEvent::DownloadProgress {
                job_id,
                downloaded_bytes,
                total_bytes,
            } => self.on_progress(job_id, downloaded_bytes, total_bytes),
            UpdaterEvent::CheckCompleted { .. } => self.apply_feed(event),
            UpdaterEvent::DownloadFinished { .. } => self.apply_download_finished(event),
        }
    }

    fn apply_feed(&self, event: UpdaterEvent) {
        if let UpdaterEvent::CheckCompleted {
            job_id,
            has_more,
            releases,
            cancelled,
            error_code,
            error,
            ..
        } = event
        {
            let failure = failure_text(error_code, error);
            self.on_feed(
                job_id,
                FeedReply {
                    has_more,
                    releases,
                    cancelled,
                    failure,
                },
            );
        }
    }

    fn apply_download_finished(&self, event: UpdaterEvent) {
        if let UpdaterEvent::DownloadFinished {
            job_id,
            verified,
            path,
            cancelled,
            error_code,
            error,
        } = event
        {
            let failure = failure_text(error_code, error);
            self.on_download(
                job_id,
                DownloadReply {
                    verified,
                    path,
                    cancelled,
                    failure,
                },
            );
        }
    }

    fn take_job(&self, job_id: u64) -> Option<Job> {
        locked(&self.jobs).remove(&job_id)
    }

    fn on_feed(&self, job_id: u64, reply: FeedReply) {
        match self.take_job(job_id) {
            Some(Job::Check) => self.apply_check(reply),
            Some(Job::Changelog { page }) => self.apply_changelog(page, reply),
            _ => {}
        }
    }

    fn on_progress(&self, job_id: u64, downloaded: u64, total: Option<u64>) {
        if matches!(locked(&self.jobs).get(&job_id), Some(Job::Download)) {
            locked(&self.state).download = DownloadState::Running { downloaded, total };
        }
    }

    fn on_download(&self, job_id: u64, reply: DownloadReply) {
        if matches!(self.take_job(job_id), Some(Job::Download)) {
            self.apply_download(reply);
        }
    }

    fn apply_check(&self, reply: FeedReply) {
        let next = if reply.cancelled {
            CheckState::Idle
        } else if let Some(message) = reply.failure {
            CheckState::Failed(message)
        } else {
            reply
                .releases
                .into_iter()
                .find(|r| r.is_newer_version)
                .map_or(CheckState::Current, CheckState::Available)
        };
        log::info(
            "UPDATE",
            &format!("check result: {}", describe_check(&next)),
        );
        locked(&self.state).check = next;
    }

    fn apply_changelog(&self, page: u32, reply: FeedReply) {
        let mut state = locked(&self.state);
        state.changelog_loading = false;
        if let Some(message) = reply.failure {
            log::error(
                "UPDATE",
                &format!("changelog page {page} failed: {message}"),
            );
            state.changelog_error = Some(message);
            return;
        }
        let snapshot = self.host.merge_changelog(&ChangelogMergeRequest {
            releases: reply.releases,
            has_more: reply.has_more,
            page_number: page,
            current_version: CURRENT_VERSION.to_owned(),
            current_installed_text: i18n::tr("changelog.currentInstalled"),
        });
        state.changelog_error = None;
        state.changelog = Some(snapshot);
    }

    fn apply_download(&self, reply: DownloadReply) {
        let next = match (reply.verified, reply.path) {
            (true, Some(path)) => {
                log::info("UPDATE", "installer downloaded and verified");
                DownloadState::Ready(PathBuf::from(path))
            }
            _ if reply.cancelled => DownloadState::Idle,
            _ => {
                let message = reply
                    .failure
                    .unwrap_or_else(|| "download failed".to_owned());
                log::error("UPDATE", &format!("download failed: {message}"));
                DownloadState::Failed(message)
            }
        };
        locked(&self.state).download = next;
    }
}

fn describe_check(state: &CheckState) -> String {
    match state {
        CheckState::Idle => "idle".to_owned(),
        CheckState::Checking => "checking".to_owned(),
        CheckState::Current => "up to date".to_owned(),
        CheckState::Available(r) => format!("update {} available", r.version),
        CheckState::Failed(e) => format!("failed: {e}"),
    }
}

/// Linux stand-in for the Win32 updater host. The feed and installer backend is not ported, and
/// [`init`] refuses to start while updates are disabled, so no [`UpdaterHost`] value can exist.
#[cfg(not(windows))]
#[allow(
    dead_code,
    reason = "mirrors the Win32 updater API; only the uninhabited host is built"
)]
mod host {
    use vnotch_core::updater::{
        ChangelogMergeRequest, ChangelogSnapshot, ReleaseInfo, UpdateSecurityPolicy,
    };

    pub struct UpdaterHostConfig {
        pub target_hwnd: isize,
        pub current_version: String,
        pub feed_url: Option<String>,
        pub cache_path: Option<String>,
        pub public_key_pem: Option<String>,
    }

    pub struct UpdateCheckRequest {
        pub current_version: String,
        pub include_prereleases: bool,
        pub cached_etag: Option<String>,
        pub feed_url: Option<String>,
        pub force_refresh: bool,
        pub use_feed_cache: bool,
    }

    pub struct DownloadVerifyRequest {
        pub download_url: String,
        pub manifest_url: String,
        pub manifest_signature_url: String,
        pub public_key_pem: String,
        pub expected_version: String,
        pub expected_installer: String,
        pub current_version: String,
        pub destination_path: String,
        pub security_policy: UpdateSecurityPolicy,
        pub expected_sha256: Option<String>,
    }

    pub enum UpdaterEvent {
        DownloadProgress {
            job_id: u64,
            downloaded_bytes: u64,
            total_bytes: Option<u64>,
        },
        CheckCompleted {
            job_id: u64,
            not_modified: bool,
            has_more: bool,
            etag: Option<String>,
            retry_after_seconds: Option<u64>,
            releases: Vec<ReleaseInfo>,
            cancelled: bool,
            error_code: Option<&'static str>,
            error: Option<String>,
        },
        DownloadFinished {
            job_id: u64,
            verified: bool,
            path: Option<String>,
            cancelled: bool,
            error_code: Option<&'static str>,
            error: Option<String>,
        },
    }

    pub enum UpdaterHost {}

    impl UpdaterHost {
        pub fn with_config(_config: UpdaterHostConfig) -> Result<Self, String> {
            Err("the update feed is not available on this platform".to_owned())
        }

        pub fn merge_changelog(&self, _request: &ChangelogMergeRequest) -> ChangelogSnapshot {
            match *self {}
        }

        pub fn drain_events(&self, _max: usize) -> Vec<UpdaterEvent> {
            match *self {}
        }

        pub fn wait_events(&self, _timeout_ms: u32) -> bool {
            match *self {}
        }

        pub fn start_check_async(&self, _request: UpdateCheckRequest) -> u64 {
            match *self {}
        }

        pub fn start_changelog_page_async(&self, _page: u32, _url: String) -> u64 {
            match *self {}
        }

        pub fn start_download_and_verify_async(&self, _request: DownloadVerifyRequest) -> u64 {
            match *self {}
        }
    }

    /// The changelog page URL; unreachable on Linux because no host exists to request it.
    pub fn build_changelog_page_url(_page: u32) -> String {
        String::new()
    }
}

/// Live checks against the real release feed. Build with `VNOTCH_RELEASE_VERSION` set below the
/// latest release, then run `<test exe> updates::smoke --ignored` on Windows. They write the real
/// `update-cache.json`.
#[cfg(all(test, windows))]
mod smoke {
    use std::time::{Duration, Instant};

    use super::*;

    fn wait_for<T>(limit: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            if let Some(v) = f() {
                return Some(v);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    #[test]
    #[ignore = "needs the live GitHub feed and an older version stamp"]
    fn latest_release_is_offered_downloaded_and_verified() {
        let service = init().expect("init");
        service.check(false);
        let release = wait_for(Duration::from_secs(60), || match service.status().0 {
            CheckState::Available(r) => Some(r),
            CheckState::Current => panic!("{CURRENT_VERSION} was reported up to date"),
            CheckState::Failed(e) => panic!("check failed: {e}"),
            CheckState::Idle | CheckState::Checking => None,
        })
        .expect("the check result was never applied");
        let dir = std::env::temp_dir().join(format!("vn-update-smoke-{}", std::process::id()));
        service
            .start_download(&release, &dir)
            .expect("start download");
        let path = wait_for(Duration::from_secs(300), || match service.status().1 {
            DownloadState::Ready(p) => Some(p),
            DownloadState::Failed(e) => panic!("download failed: {e}"),
            DownloadState::Running { .. } | DownloadState::Idle => None,
        })
        .expect("the download never finished");
        assert!(std::fs::metadata(&path).expect("installer").len() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn load_first_page_and_wait(service: &UpdateService) {
        service.load_changelog_page(1);
        let applied = wait_for(Duration::from_secs(30), || {
            (!service.snapshot().changelog_loading).then_some(())
        });
        assert!(applied.is_some(), "the changelog page was never applied");
    }

    #[test]
    #[ignore = "needs the live GitHub feed"]
    fn a_repeated_first_page_request_served_from_cache_is_applied() {
        let service = init().expect("init");
        load_first_page_and_wait(service);
        load_first_page_and_wait(service);
        assert!(service.snapshot().changelog.is_some());
    }
}
