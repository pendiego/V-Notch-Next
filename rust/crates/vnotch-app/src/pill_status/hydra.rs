//! Hydra Launcher downloads: the active download from Hydra's local LevelDB database, with its rate measured
//! between polls. The database is read in place without opening it, so Hydra's own lock does not block V-Notch.

use std::path::PathBuf;
use std::time::Instant;

use vnotch_core::pill_status::{Transfer, TransferSource, hydra};

/// The Hydra Launcher executable, as installed in `%LOCALAPPDATA%\Programs\Hydra Neo`.
const HYDRA_EXE: &str = "Hydra Neo.exe";

/// Hydra's native data folder (`%APPDATA%\hydralauncher-native`), where `hydra-db` lives.
#[must_use]
pub fn database_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|dir| dir.join("hydralauncher-native").join("hydra-db"))
}

/// Remembers the previous look to measure the download's rate.
#[derive(Debug, Default)]
pub struct Watch {
    previous: Option<(String, u64, Instant)>,
}

impl Watch {
    /// The active Hydra download, or `None` when Hydra is not running, has none or its database is missing.
    pub fn poll(&mut self, now: Instant) -> Option<Transfer> {
        // A folder check is far cheaper than listing every process.
        let Some(dir) = database_dir().filter(|dir| dir.is_dir()) else {
            self.previous = None;
            return None;
        };
        if !crate::process::running(HYDRA_EXE) {
            self.previous = None;
            return None;
        }
        let Some(download) = hydra::active_download(&dir) else {
            self.previous = None;
            return None;
        };
        let bytes_per_sec = self
            .previous
            .take()
            .filter(|(id, bytes, _)| *id == download.id && download.done_bytes > *bytes)
            .map(|(_, bytes, at)| {
                let secs = now.duration_since(at).as_secs_f64().max(0.001);
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss
                )]
                let rate = ((download.done_bytes - bytes) as f64 / secs) as u64;
                rate
            })
            .filter(|rate| *rate > 0);
        self.previous = Some((download.id, download.done_bytes, now));
        Some(Transfer {
            name: download.name,
            source: TransferSource::Hydra,
            done_bytes: download.done_bytes,
            total_bytes: download.total_bytes,
            bytes_per_sec,
        })
    }
}

