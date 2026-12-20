//! Browser downloads in progress, measured from the growth of their partial files between two looks at the folder.
//!
//! A browser writes a download to a partial file (`.crdownload` for Chromium and Edge, `.download` for Safari) and
//! renames it when it completes. Torrent clients also write partial files; their suffixes are recognised and never
//! counted. Firefox's `.part` is counted too; Transmission writes the same suffix, so its in-progress files show as
//! downloads. That is a known limit.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a partial file may keep the same size before it stops counting as a download in progress. The folder
/// is read every two seconds, so this is about fifteen looks without growth.
pub const STALE_AFTER: Duration = Duration::from_secs(30);

/// Suffixes of partial files that are browser downloads.
const BROWSER_PARTIAL_SUFFIXES: [&str; 3] = [".crdownload", ".download", ".part"];
/// Suffixes torrent clients give partial files. Listed so that they are never mistaken for browser downloads.
const TORRENT_PARTIAL_SUFFIXES: [&str; 5] = [".!qb", ".utpart", ".bt!", ".aria2", ".!ut"];

/// Whether `name` is a browser's partial download file.
#[must_use]
pub fn is_browser_partial(name: &str) -> bool {
    let lower = name.to_lowercase();
    if TORRENT_PARTIAL_SUFFIXES.iter().any(|s| lower.contains(s)) {
        return false;
    }
    BROWSER_PARTIAL_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

/// The partial files among `files` (name, size in bytes) by name and size.
#[must_use]
pub fn partials(files: &[(String, u64)]) -> HashMap<String, u64> {
    files
        .iter()
        .filter(|(name, _)| is_browser_partial(name))
        .map(|(name, size)| (name.clone(), *size))
        .collect()
}

/// The download that is largest now: its file name without the partial suffix, and the bytes on disk. `None` when no
/// browser download is in progress.
#[must_use]
pub fn leading_partial(files: &[(String, u64)]) -> Option<(String, u64)> {
    files
        .iter()
        .filter(|(name, _)| is_browser_partial(name))
        .max_by_key(|(_, size)| *size)
        .map(|(name, size)| (without_partial_suffix(name), *size))
}

/// `name` without its browser partial suffix (`setup.exe.crdownload` gives `setup.exe`).
fn without_partial_suffix(name: &str) -> String {
    BROWSER_PARTIAL_SUFFIXES
        .iter()
        .find_map(|suffix| {
            let at = name.len().checked_sub(suffix.len())?;
            name.get(at..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
                .then(|| name[..at].to_owned())
        })
        .unwrap_or_else(|| name.to_owned())
}

/// The partial files still being written, with their sizes: those whose size changed since `previous` (a new file
/// counts as changed) or whose last growth in `last_growth` is less than [`STALE_AFTER`] before `now`. Also returns
/// the growth instants to remember for the next look. A file left behind by an abandoned download stops counting
/// after [`STALE_AFTER`] without growth and resumes if it grows again.
#[must_use]
pub fn active_partials<S: std::hash::BuildHasher, T: std::hash::BuildHasher>(
    previous: &HashMap<String, u64, S>,
    files: &[(String, u64)],
    last_growth: &HashMap<String, Instant, T>,
    now: Instant,
) -> (Vec<(String, u64)>, HashMap<String, Instant>) {
    let mut growth = HashMap::new();
    let mut active = Vec::new();
    for (name, size) in partials(files) {
        let grew = previous.get(&name).is_none_or(|&old| old != size);
        let at = if grew {
            now
        } else {
            last_growth.get(&name).copied().unwrap_or(now)
        };
        if grew || now.saturating_duration_since(at) < STALE_AFTER {
            growth.insert(name.clone(), at);
            active.push((name, size));
        }
    }
    (active, growth)
}

/// Bytes per second the partial files grew by since `previous`, over `elapsed_secs`, and the sizes to remember for
/// the next look. A partial file that appeared since the last look counts from zero. A partial that disappeared
/// (it completed) adds nothing.
#[must_use]
pub fn growth_rate<S: std::hash::BuildHasher>(
    previous: &HashMap<String, u64, S>,
    files: &[(String, u64)],
    elapsed_secs: f64,
) -> (u64, HashMap<String, u64>) {
    let current = partials(files);
    let grown: u64 = current
        .iter()
        .map(|(name, size)| size.saturating_sub(previous.get(name).copied().unwrap_or(0)))
        .sum();
    if elapsed_secs <= 0.0 {
        return (0, current);
    }
    #[allow(
        clippy::cast_precision_loss,
        reason = "a byte count per interval; the rate is shown rounded, so precision beyond 2^53 is moot"
    )]
    let rate = grown as f64 / elapsed_secs;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the rate is finite and non-negative, and truncating to whole bytes per second is intended"
    )]
    (rate as u64, current)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64) -> (String, u64) {
        (name.to_owned(), size)
    }

    #[test]
    fn browser_partials_are_recognised_and_torrent_partials_are_not() {
        assert!(is_browser_partial("setup.exe.crdownload"));
        assert!(is_browser_partial("Video.DOWNLOAD"));
        assert!(!is_browser_partial("setup.exe"));
        assert!(
            is_browser_partial("ubuntu.iso.part"),
            "Firefox writes .part files"
        );
        assert!(!is_browser_partial("movie.mkv.!qB"));
        assert!(!is_browser_partial("movie.mkv.utpart"));
        assert!(!is_browser_partial("notes.crdownload.bt!"));
    }

    #[test]
    fn the_largest_partial_names_the_download_without_its_suffix() {
        let files = [
            file("small.crdownload", 10),
            file("ubuntu.iso.CRDOWNLOAD", 2_400),
            file("done.zip", 9_999),
        ];
        assert_eq!(
            leading_partial(&files),
            Some(("ubuntu.iso".to_owned(), 2_400))
        );
        assert_eq!(leading_partial(&files[2..]), None);
    }

    #[test]
    fn growth_is_bytes_added_per_second() {
        let before = partials(&[file("a.crdownload", 1_000), file("done.zip", 9_999)]);
        let now = [file("a.crdownload", 3_000), file("done.zip", 9_999)];
        let (rate, next) = growth_rate(&before, &now, 2.0);
        assert_eq!(rate, 1_000);
        assert_eq!(next.get("a.crdownload"), Some(&3_000));
        assert!(!next.contains_key("done.zip"));
    }

    #[test]
    fn a_new_partial_counts_from_zero_and_a_finished_one_adds_nothing() {
        let before = partials(&[file("old.crdownload", 500)]);
        let now = [file("new.crdownload", 800)];
        let (rate, _) = growth_rate(&before, &now, 1.0);
        assert_eq!(rate, 800);
        let (rate, _) = growth_rate(&before, &[], 1.0);
        assert_eq!(rate, 0);
    }

    #[test]
    fn a_stalled_or_shrinking_partial_reports_no_growth() {
        let before = partials(&[file("a.crdownload", 700)]);
        let (rate, _) = growth_rate(&before, &[file("a.crdownload", 700)], 3.0);
        assert_eq!(rate, 0);
        let (rate, _) = growth_rate(&before, &[file("a.crdownload", 100)], 3.0);
        assert_eq!(
            rate, 0,
            "a shrinking partial is restarted, not negative growth"
        );
    }

    #[test]
    fn an_unchanged_partial_counts_for_a_while_then_stops() {
        let start = Instant::now();
        let before = partials(&[file("a.crdownload", 100)]);
        let (active, growth) = active_partials(
            &before,
            &[file("a.crdownload", 200)],
            &HashMap::new(),
            start,
        );
        assert_eq!(active, vec![file("a.crdownload", 200)]);
        assert_eq!(growth.get("a.crdownload"), Some(&start));

        let later = start + Duration::from_secs(20);
        let still = partials(&[file("a.crdownload", 200)]);
        let (active, growth) =
            active_partials(&still, &[file("a.crdownload", 200)], &growth, later);
        assert_eq!(
            active,
            vec![file("a.crdownload", 200)],
            "still inside the grace period"
        );
        assert_eq!(
            growth.get("a.crdownload"),
            Some(&start),
            "the last growth instant does not move"
        );

        let stale = start + STALE_AFTER + Duration::from_millis(1);
        let (active, growth) =
            active_partials(&still, &[file("a.crdownload", 200)], &growth, stale);
        assert!(active.is_empty(), "an abandoned partial stops counting");
        assert!(growth.is_empty());

        let (active, _) = active_partials(
            &still,
            &[file("a.crdownload", 300)],
            &HashMap::new(),
            stale + Duration::from_secs(1),
        );
        assert_eq!(
            active,
            vec![file("a.crdownload", 300)],
            "a resumed download counts again"
        );
    }

    #[test]
    fn a_zero_interval_reports_nothing_rather_than_dividing_by_zero() {
        let (rate, next) = growth_rate(&HashMap::new(), &[file("a.crdownload", 10)], 0.0);
        assert_eq!(rate, 0);
        assert_eq!(next.len(), 1);
    }
}
