//! Browser downloads: the user's Downloads folder is listed on each look and the growth of its partial files since
//! the last look is the rate. The folder is only read, never written.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use vnotch_core::pill_status::Transfer;
use vnotch_core::pill_status::downloads::{active_partials, growth_rate, leading_partial};

/// The Downloads folder of the signed-in user (`%USERPROFILE%\Downloads`).
#[must_use]
pub fn user_downloads() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("Downloads"))
}

/// Remembers the partial files of the previous look, to measure growth against.
#[derive(Debug, Default)]
pub struct Watch {
    previous: HashMap<String, u64>,
    last_growth: HashMap<String, Instant>,
    last: Option<Instant>,
}

impl Watch {
    /// Lists `dir` and returns the download in progress, if any. The first look has no rate yet.
    pub fn poll(&mut self, dir: &std::path::Path, now: Instant) -> Option<Transfer> {
        let files = list_files(dir)?;
        let elapsed = self
            .last
            .map_or(0.0, |at| now.duration_since(at).as_secs_f64());
        self.last = Some(now);
        let (rate, next) = growth_rate(&self.previous, &files, elapsed);
        let (growing, growth) = active_partials(&self.previous, &files, &self.last_growth, now);
        self.previous = next;
        self.last_growth = growth;
        let (name, done_bytes) = leading_partial(&growing)?;
        Some(Transfer {
            name,
            source: vnotch_core::pill_status::TransferSource::Browser,
            done_bytes,
            total_bytes: None,
            bytes_per_sec: (rate > 0).then_some(rate),
        })
    }
}

/// The files directly in `dir` by name and size. Subfolders are not looked into.
fn list_files(dir: &std::path::Path) -> Option<Vec<(String, u64)>> {
    let entries = fs::read_dir(dir).ok()?;
    Some(
        entries
            .flatten()
            .filter_map(|entry| {
                let meta = entry.metadata().ok()?;
                meta.is_file()
                    .then(|| (entry.file_name().to_string_lossy().into_owned(), meta.len()))
            })
            .collect(),
    )
}
