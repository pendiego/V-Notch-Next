//! Status chips for the folded pill: Steam downloads, browser downloads, OBS recording and streaming, a Windows
//! VPN connection, GitHub checks in progress, and the shelf of files dropped onto the pill.
//!
//! Each source is read by the app; this module holds the parsing that does not touch the OS and the value a chip
//! shows. Every chip is switched on separately in the settings and is off by default.

pub mod ci;
pub mod downloads;
pub mod hydra;
pub mod obs;
pub mod shelf;
pub mod steam;
pub mod websocket;

/// Where a download comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferSource {
    /// A file downloading in the browser, seen in the Downloads folder.
    Browser,
    /// A Steam app update or download.
    Steam,
    /// A Hydra Launcher game download or extraction.
    Hydra,
}

/// A file download in progress, from a browser, Steam or Hydra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    /// The file's name, or the game's name for Steam.
    pub name: String,
    /// The application the download belongs to.
    pub source: TransferSource,
    /// Bytes on disk so far.
    pub done_bytes: u64,
    /// Bytes the file needs in total, when the source knows them.
    pub total_bytes: Option<u64>,
    /// Bytes per second over the last look, when it was measured.
    pub bytes_per_sec: Option<u64>,
}

impl Transfer {
    /// Progress in `0.0..=1.0`, when the total is known.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "a byte count as a fraction for a ring; precision beyond 2^53 is moot"
    )]
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total_bytes.filter(|&t| t > 0)?;
        Some((self.done_bytes as f32 / total as f32).min(1.0))
    }
}

/// One status the pill can show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chip {
    /// A file is downloading.
    Download(Transfer),
    /// OBS is recording for `elapsed_secs`.
    Recording {
        /// Seconds recorded so far.
        elapsed_secs: u64,
    },
    /// OBS is streaming.
    Streaming,
    /// A Windows VPN connection is up.
    Vpn {
        /// The connection's name.
        name: String,
    },
    /// GitHub checks are running.
    Ci {
        /// How many runs are in progress.
        running: u32,
    },
}

/// `mm:ss`, or `h:mm:ss` from an hour, for a running time in whole seconds.
#[must_use]
pub fn format_elapsed(secs: u64) -> String {
    let (h, m, s) = (secs / 3_600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// A byte count in 1000-based units: one decimal below 10 units (`2.4 GB`), whole units from 10 (`14 MB`).
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "a display size rounded to one decimal place or whole units"
)]
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [(&str, u64); 3] = [("GB", 1_000_000_000), ("MB", 1_000_000), ("KB", 1_000)];
    for (unit, scale) in UNITS {
        if bytes >= scale {
            let value = bytes as f64 / scale as f64;
            return if value < 10.0 {
                format!("{value:.1} {unit}")
            } else {
                format!("{value:.0} {unit}")
            };
        }
    }
    format!("{bytes} B")
}

/// A transfer rate in [`format_bytes`] units per second, such as `14 MB/s`.
#[must_use]
pub fn format_rate(bytes_per_sec: u64) -> String {
    format!("{}/s", format_bytes(bytes_per_sec))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_time_switches_to_hours() {
        assert_eq!(format_elapsed(0), "00:00");
        assert_eq!(format_elapsed(61), "01:01");
        assert_eq!(format_elapsed(3_599), "59:59");
        assert_eq!(format_elapsed(3_600), "1:00:00");
        assert_eq!(format_elapsed(3_723), "1:02:03");
    }

    #[test]
    fn rates_pick_a_unit_by_size() {
        assert_eq!(format_rate(512), "512 B/s");
        assert_eq!(format_rate(1_500), "1.5 KB/s");
        assert_eq!(format_rate(2_000_000), "2.0 MB/s");
        assert_eq!(format_rate(14_000_000), "14 MB/s");
        assert_eq!(format_rate(3_200_000_000), "3.2 GB/s");
    }

    #[test]
    fn sizes_keep_one_decimal_until_ten_units() {
        assert_eq!(format_bytes(2_400_000_000), "2.4 GB");
        assert_eq!(format_bytes(12_300_000_000), "12 GB");
    }

    #[test]
    fn a_fraction_needs_a_total() {
        let mut transfer = Transfer {
            name: "a.iso".to_owned(),
            source: TransferSource::Browser,
            done_bytes: 2_400,
            total_bytes: Some(8_000),
            bytes_per_sec: None,
        };
        assert_eq!(transfer.fraction(), Some(0.3));
        transfer.total_bytes = None;
        assert_eq!(transfer.fraction(), None);
    }
}
