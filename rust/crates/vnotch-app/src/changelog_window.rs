//! What's New window: the merged release history from the update service, the installed release
//! marked, and the update action for a newer release. One window on the shared Slint thread;
//! [`open`] brings it to the front when it is already showing.

mod model;
mod page;
mod session;

use std::path::Path;
use std::time::{Duration, Instant};

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::updater::{ChangelogEntry, ChangelogSnapshot, ReleaseInfo};

use crate::i18n;
use crate::log;
use crate::settings_ui;
use crate::slint_ui::generated::WhatsNewWindow;
use crate::slint_ui::{offscreen, runtime};
use crate::updates::{self, CheckState, DownloadState, UpdateService, UpdateState};
use page::WhatsNew;

pub(crate) use session::close_for_shutdown;

const SIZE_DIP: (f32, f32) = (520.0, 400.0);
const SNAPSHOT_WAIT: Duration = Duration::from_secs(15);
const SNAPSHOT_POLL: Duration = Duration::from_millis(50);

/// Opens the What's New window, or brings the open one to the front.
///
/// # Errors
/// Returns a message when the update service cannot be created.
pub fn open() -> Result<(), String> {
    let service = updates::init()?;
    let cfg = settings_ui::live::current();
    start_fetches(service, &cfg);
    let local_only = cfg.enable_local_only_mode;
    runtime::post(move || session::show(service, local_only));
    Ok(())
}

/// Renders the What's New window offscreen to `path`. With `fixture`, it shows a fixed release
/// history; otherwise the live state, once the changelog has loaded or failed.
///
/// # Errors
/// Returns a message when the window cannot be rendered or written.
pub fn write_snapshot(path: &Path, scale: f32, fixture: bool) -> Result<(), String> {
    i18n::init(&settings_ui::live::current().language);
    let page = if fixture {
        WhatsNew::with_state(fixture_state(), false)
    } else {
        let service = updates::init()?;
        let cfg = settings_ui::live::current();
        start_fetches(service, &cfg);
        wait_for_changelog(service, cfg.enable_local_only_mode);
        WhatsNew::new(service, cfg.enable_local_only_mode)
    };
    let window = offscreen::install()?;
    let view = WhatsNewWindow::new().map_err(|e| format!("window: {e}"))?;
    crate::slint_ui::sync_accent(&view);
    session::apply(&view, &page.scene());
    offscreen::render_png(&window, &view, SIZE_DIP, scale, path)
}

/// The release history the `--fixture` snapshot shows: a newer release on offer, and one older
/// release that is installed.
fn fixture_state() -> UpdateState {
    let mut newest = fixture_entry(
        "v0.2.0",
        "### Added\n- **Settings:** Redesigned window drawn with Slint\n- **LocalSend:** Drag and drop files onto device tiles\n\n### Fixed\n- **Rendering:** Blend translucent icons cleanly\n\n### Performance\n- **Startup:** Faster initialization with the software renderer",
        "2026-12-01T00:00:00Z",
    );
    newest.is_latest = true;
    let mut installed = fixture_entry("v0.1.0", "- First Rust release", "2026-11-01T00:00:00Z");
    installed.is_current = true;
    UpdateState {
        check: CheckState::Available(fixture_release()),
        download: DownloadState::Idle,
        changelog: Some(ChangelogSnapshot {
            entries: vec![newest, installed],
            next_page: 2,
            select_published_current: false,
        }),
        changelog_error: None,
        changelog_loading: false,
    }
}

/// The newer release the fixture offers for download.
fn fixture_release() -> ReleaseInfo {
    ReleaseInfo {
        version: "0.2.0".to_owned(),
        release_tag: "v0.2.0".to_owned(),
        download_url: String::new(),
        manifest_url: String::new(),
        manifest_signature_url: String::new(),
        installer_name: String::new(),
        release_notes: String::new(),
        published_at: "2026-12-01T00:00:00Z".to_owned(),
        is_newer_version: true,
        is_prerelease: false,
    }
}

/// One changelog entry of the fixture, with no badges set.
fn fixture_entry(label: &str, content: &str, date: &str) -> ChangelogEntry {
    ChangelogEntry {
        version: label.trim_start_matches('v').to_owned(),
        label: label.to_owned(),
        content: content.to_owned(),
        date: Some(date.to_owned()),
        numbered: true,
        prerelease: false,
        is_current: false,
        is_latest: false,
        is_installed_only: false,
    }
}

/// Starts the update check and the first changelog page when they have not run yet. Local-only
/// mode blocks both, as the legacy shell does.
fn start_fetches(service: &UpdateService, cfg: &NotchSettings) {
    if cfg.enable_local_only_mode {
        return;
    }
    let state = service.snapshot();
    if matches!(state.check, CheckState::Idle) {
        service.check(cfg.include_prerelease_updates);
        log::info("WHATSNEW", "update check started");
    }
    if state.changelog.is_none() && !state.changelog_loading {
        request_page(service, 1);
    }
}

/// Requests one changelog page and records the request.
pub(super) fn request_page(service: &UpdateService, page: u32) {
    service.load_changelog_page(page);
    log::info("WHATSNEW", &format!("changelog page {page} requested"));
}

/// Pumps the update service until the first page has loaded, failed, or the wait runs out.
fn wait_for_changelog(service: &UpdateService, local_only: bool) {
    if local_only {
        return;
    }
    let deadline = Instant::now() + SNAPSHOT_WAIT;
    loop {
        service.pump();
        let state = service.snapshot();
        if state.changelog.is_some()
            || state.changelog_error.is_some()
            || Instant::now() >= deadline
        {
            return;
        }
        std::thread::sleep(SNAPSHOT_POLL);
    }
}
