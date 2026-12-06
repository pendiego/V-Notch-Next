//! Decisions behind the What's New window, kept free of drawing: which update action the button
//! offers, how the download reads, what the body shows, and how navigation moves.

use std::path::Path;

use vnotch_core::updater::{ChangelogEntry, ReleaseInfo};

use crate::i18n;
use crate::updates::{CheckState, DownloadState, UpdateState};

/// What the update button does when pressed.
pub(super) enum UpdateAction<'a> {
    /// Nothing to do: no newer release, or a download is already running.
    None,
    /// Start downloading and verifying this release's installer.
    Download(&'a ReleaseInfo),
    /// Launch the verified installer.
    Install(&'a Path),
}

/// The action for the current update state.
#[must_use]
pub(super) fn update_action(state: &UpdateState) -> UpdateAction<'_> {
    match (&state.check, &state.download) {
        (CheckState::Available(release), DownloadState::Idle | DownloadState::Failed(_)) => {
            UpdateAction::Download(release)
        }
        (CheckState::Available(_), DownloadState::Ready(path)) => {
            UpdateAction::Install(path.as_path())
        }
        _ => UpdateAction::None,
    }
}

/// Label and enabled flag of the update button, when a newer release is on offer.
#[must_use]
pub(super) fn update_button(state: &UpdateState) -> Option<(String, bool)> {
    if !matches!(state.check, CheckState::Available(_)) {
        return None;
    }
    Some(match &state.download {
        DownloadState::Idle | DownloadState::Failed(_) => (i18n::tr("update.clickToInstall"), true),
        DownloadState::Running { downloaded, total } => (percent_label(*downloaded, *total), false),
        DownloadState::Ready(_) => (i18n::tr("update.readyToUpdate"), true),
    })
}

/// `Preparing download...` before the first byte, `Downloading... 42%` once the size is known and the
/// plain downloading text while it is not.
#[must_use]
pub(super) fn percent_label(downloaded: u64, total: Option<u64>) -> String {
    match total.filter(|total| *total > 0) {
        None if downloaded == 0 => i18n::tr("update.preparing"),
        None => i18n::tr("update.downloading"),
        Some(total) => {
            let percent = (downloaded.saturating_mul(100) / total).min(100);
            i18n::tr("update.downloadingPercent").replace("{0}", &percent.to_string())
        }
    }
}

/// The line under the update button: the latest failure, if any.
#[must_use]
pub(super) fn status_message(state: &UpdateState, action_error: Option<&str>) -> Option<String> {
    if let Some(error) = action_error {
        return Some(error.to_owned());
    }
    if let DownloadState::Failed(message) = &state.download {
        return Some(message.clone());
    }
    if matches!(state.download, DownloadState::Running { .. }) {
        return Some(i18n::tr("update.pleaseWait"));
    }
    if matches!(state.check, CheckState::Failed(_)) {
        return Some(i18n::tr("update.releaseUnavailable"));
    }
    if state.changelog.is_some()
        && let Some(error) = state.changelog_error.as_deref()
    {
        return Some(load_error(error));
    }
    None
}

/// What the body shows instead of release notes: loading, failure, local-only mode, no entries,
/// or a release without notes. `None` when the selected release's notes can be drawn.
#[must_use]
pub(super) fn body_message(
    state: &UpdateState,
    selected: usize,
    local_only: bool,
) -> Option<String> {
    let Some(list) = state.changelog.as_ref() else {
        return Some(if local_only {
            i18n::tr("update.localOnly")
        } else if let Some(error) = state.changelog_error.as_deref() {
            format!(
                "{}\n{}",
                i18n::tr("changelog.loadFailed"),
                load_error(error)
            )
        } else {
            i18n::tr("changelog.loading")
        });
    };
    match list.entries.get(selected) {
        None => Some(i18n::tr("changelog.noEntries")),
        Some(entry) if entry.content.trim().is_empty() => Some(i18n::tr("changelog.noNotes")),
        Some(_) => None,
    }
}

fn load_error(error: &str) -> String {
    i18n::tr("changelog.loadError").replace("{0}", error)
}

/// Badge keys for an entry, in display order.
pub(super) fn badges(entry: &ChangelogEntry) -> impl Iterator<Item = &'static str> {
    [
        (entry.is_latest, "changelog.latest"),
        (entry.is_installed_only, "changelog.currentInstalled"),
        (
            entry.is_current && !entry.is_installed_only,
            "changelog.current",
        ),
    ]
    .into_iter()
    .filter_map(|(shown, key)| shown.then_some(key))
}

/// The date part of an ISO-8601 timestamp.
#[must_use]
pub(super) fn short_date(iso: &str) -> &str {
    iso.get(..10).unwrap_or(iso)
}

/// Index after moving one release newer (`older == false`) or older, clamped to the list.
#[must_use]
pub(super) fn moved(current: usize, len: usize, older: bool) -> usize {
    let last = len.saturating_sub(1);
    if older {
        (current + 1).min(last)
    } else {
        current.saturating_sub(1).min(last)
    }
}

/// The page to fetch when the selection sits on the oldest loaded release and more pages exist.
#[must_use]
pub(super) fn next_page_to_load(state: &UpdateState, selected: usize) -> Option<u32> {
    let list = state.changelog.as_ref()?;
    (selected + 1 >= list.entries.len() && list.next_page != 0 && !state.changelog_loading)
        .then_some(list.next_page)
}

/// Log text for a finished update check.
#[must_use]
pub(super) fn describe_check(check: &CheckState) -> String {
    match check {
        CheckState::Idle => "idle".to_owned(),
        CheckState::Checking => "checking".to_owned(),
        CheckState::Current => "up to date".to_owned(),
        CheckState::Available(release) => format!("update {} available", release.version),
        CheckState::Failed(error) => format!("failed: {error}"),
    }
}
