//! Decisions behind the What's New window, kept free of drawing: which update action the button
//! offers, how the download reads, what the body shows, and how navigation moves.

use std::path::Path;

use vnotch_core::updater::{ChangelogEntry, NoteBlock, ReleaseInfo};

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

/// The window's content as plain values the Slint properties bind to.
#[allow(
    clippy::struct_excessive_bools,
    reason = "plain view model: each bool is an independent Slint property"
)]
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Scene {
    /// Content heading.
    pub title: String,
    /// Line under the heading.
    pub subtitle: String,
    /// Whether the update button is shown.
    pub update_visible: bool,
    /// Update button label.
    pub update_label: String,
    /// Whether the update button can be pressed.
    pub update_enabled: bool,
    /// Line under the update button; empty when there is none.
    pub status: String,
    /// Body text that replaces the notes (loading, failure, local-only); empty when the notes show.
    pub message: String,
    /// Label of the selected release; empty without entries.
    pub version: String,
    /// Whether the selected release is a prerelease.
    pub prerelease: bool,
    /// Badge texts of the selected release, in display order.
    pub badges: Vec<String>,
    /// Short date of the selected release; empty when unknown.
    pub date: String,
    /// Structured release-note blocks of the selected release.
    pub note_blocks: Vec<NoteBlock>,
    /// Whether the changelog has at least one release; the release header and footer show only then.
    pub has_list: bool,
    /// `n/total`, with `+` while more pages exist; empty without entries.
    pub counter: String,
    /// Whether the newer-release arrow is enabled.
    pub newer_enabled: bool,
    /// Whether the older-release arrow is enabled.
    pub older_enabled: bool,
}

/// What the window shows besides the update state: the selection, the notes and the messages.
pub(super) struct Input<'a> {
    /// Index of the selected release.
    pub selected: usize,
    /// Structured release-note blocks of the selected release.
    pub note_blocks: &'a [NoteBlock],
    /// Failure of the latest update action, if any.
    pub action_error: Option<&'a str>,
    /// Whether local-only mode is on.
    pub local_only: bool,
}

/// The window's content for the given state and input.
#[must_use]
pub(super) fn scene(state: &UpdateState, input: &Input<'_>) -> Scene {
    let list = state.changelog.as_ref();
    let len = list.map_or(0, |list| list.entries.len());
    let next_page = list.map_or(0, |list| list.next_page);
    let entry = list.and_then(|list| list.entries.get(input.selected));
    let (update_visible, update_label, update_enabled) = update_fields(state);
    Scene {
        title: i18n::tr("changelog.title"),
        subtitle: i18n::tr("changelog.subtitle"),
        update_visible,
        update_label,
        update_enabled,
        status: status_message(state, input.action_error).unwrap_or_default(),
        message: body_message(state, input.selected, input.local_only).unwrap_or_default(),
        version: entry.map_or_else(String::new, |entry| entry.label.clone()),
        prerelease: entry.is_some_and(|entry| entry.prerelease),
        badges: entry.map_or_else(Vec::new, |entry| badges(entry).map(i18n::tr).collect()),
        date: entry
            .and_then(|entry| entry.date.as_deref())
            .map_or_else(String::new, |iso| short_date(iso).to_owned()),
        note_blocks: input.note_blocks.to_vec(),
        has_list: len > 0,
        counter: counter(len, input.selected, next_page),
        newer_enabled: input.selected > 0,
        older_enabled: input.selected + 1 < len || next_page != 0,
    }
}

/// Visibility, label and enabled flag of the update button.
fn update_fields(state: &UpdateState) -> (bool, String, bool) {
    match update_button(state) {
        Some((label, enabled)) => (true, label, enabled),
        None => (false, String::new(), false),
    }
}

/// `n/total`, with `+` while more pages exist; empty without entries.
fn counter(len: usize, selected: usize, next_page: u32) -> String {
    if len == 0 {
        return String::new();
    }
    let more = if next_page == 0 { "" } else { "+" };
    format!("{}/{len}{more}", selected + 1)
}

#[cfg(test)]
mod tests {
    use vnotch_core::updater::ChangelogSnapshot;

    use super::*;

    fn release(label: &str) -> ChangelogEntry {
        ChangelogEntry {
            version: label.trim_start_matches('v').to_owned(),
            label: label.to_owned(),
            content: format!("notes for {label}"),
            date: None,
            numbered: true,
            prerelease: false,
            is_current: false,
            is_latest: false,
            is_installed_only: false,
        }
    }

    fn listed(labels: &[&str], next_page: u32) -> UpdateState {
        UpdateState {
            changelog: Some(ChangelogSnapshot {
                entries: labels.iter().map(|&label| release(label)).collect(),
                next_page,
                select_published_current: false,
            }),
            ..UpdateState::default()
        }
    }

    #[test]
    fn counter_and_arrows_follow_the_selection() {
        let last = show(&listed(&["v3", "v2", "v1"], 0), 2, &[], false);
        assert_eq!(last.counter, "3/3");
        assert!(last.newer_enabled);
        assert!(!last.older_enabled);

        let more = show(&listed(&["v3", "v2", "v1"], 2), 2, &[], false);
        assert_eq!(more.counter, "3/3+");
        assert!(more.older_enabled);
    }

    #[test]
    fn message_is_empty_when_an_entry_is_selected() {
        let state = listed(&["v1"], 0);
        assert_eq!(show(&state, 0, &[], false).message, "");
    }

    #[test]
    fn local_only_replaces_the_body_with_a_message() {
        let shown = show(&UpdateState::default(), 0, &[], true);
        assert_ne!(shown.message, "");
        assert!(!shown.has_list);
    }

    fn show(
        state: &UpdateState,
        selected: usize,
        note_blocks: &[NoteBlock],
        local_only: bool,
    ) -> Scene {
        let input = Input {
            selected,
            note_blocks,
            action_error: None,
            local_only,
        };
        scene(state, &input)
    }
}
