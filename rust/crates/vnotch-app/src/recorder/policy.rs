//! Pure recording rules: frame rate, bitrate, even frame size, output path, the video and audio clocks and
//! the elapsed-time label. Nothing here touches Windows, so every rule has a unit test.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Media Foundation time unit: 100 ns ticks per second.
pub const TICKS_PER_SEC: i64 = 10_000_000;
/// Sample rates the AAC encoder accepts from the loopback mix format.
pub const AAC_RATES: [u32; 2] = [44_100, 48_000];

/// Lowest bitrate the encoder is asked for, in bits per second.
const MIN_BITRATE: u64 = 1_000_000;
/// Highest bitrate the encoder is asked for, in bits per second.
const MAX_BITRATE: u64 = 40_000_000;
/// Audio gaps shorter than this are not padded: WASAPI packets jitter by a few milliseconds.
const AUDIO_GAP_TOLERANCE_TICKS: i64 = 200_000;
/// At most this much silence is inserted for one gap, so a clock fault cannot flood the file.
const MAX_SILENCE_TICKS: i64 = 5 * TICKS_PER_SEC;

/// The frame rate the setting names: 60 when asked, otherwise 30.
#[must_use]
pub const fn fps_from_setting(value: i32) -> u32 {
    if value == 60 { 60 } else { 30 }
}

/// Recording quality, which scales the video bitrate with the frame size and rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    /// Smallest files.
    Low,
    /// The default.
    Medium,
    /// Sharpest text and motion.
    High,
}

impl Quality {
    /// Parses the setting text; anything unknown is `Medium`.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "low" => Self::Low,
            "high" => Self::High,
            _ => Self::Medium,
        }
    }

    /// Bits per pixel per frame, in thousandths.
    const fn permille(self) -> u64 {
        match self {
            Self::Low => 50,
            Self::Medium => 100,
            Self::High => 200,
        }
    }
}

/// Average video bitrate in bits per second for a `width` x `height` recording at `fps`.
#[must_use]
pub fn video_bitrate(width: u32, height: u32, fps: u32, quality: Quality) -> u32 {
    let bits = u64::from(width) * u64::from(height) * u64::from(fps) * quality.permille() / 1000;
    u32::try_from(bits.clamp(MIN_BITRATE, MAX_BITRATE)).unwrap_or(40_000_000)
}

/// The frame size H.264 can encode: both sides even and at least 2. `None` for a degenerate size.
#[must_use]
pub fn even_size(width: i32, height: i32) -> Option<(u32, u32)> {
    let width = u32::try_from(width).ok()? & !1;
    let height = u32::try_from(height).ok()? & !1;
    (width >= 2 && height >= 2).then_some((width, height))
}

/// Presentation time of frame `index` at `fps`, in 100 ns ticks.
#[must_use]
pub fn frame_time(index: u64, fps: u32) -> i64 {
    i64::try_from(index)
        .unwrap_or(i64::MAX)
        .saturating_mul(TICKS_PER_SEC)
        / i64::from(fps.max(1))
}

/// Whether frame `index` is due once `elapsed_ticks` have passed since the first frame.
#[must_use]
pub fn frame_due(index: u64, fps: u32, elapsed_ticks: i64) -> bool {
    frame_time(index, fps) <= elapsed_ticks
}

/// Frames at `rate` that last `ticks`.
#[must_use]
pub fn ticks_to_frames(ticks: i64, rate: u32) -> i64 {
    ticks.saturating_mul(i64::from(rate)) / TICKS_PER_SEC
}

/// What to do with one audio packet before writing it: drop its first `skip` frames (they are already
/// on the timeline) and write `silence` frames first (a gap in the loopback stream).
#[derive(Debug, PartialEq, Eq)]
pub struct AudioPlan {
    /// Frames at the head of the packet to drop.
    pub skip: usize,
    /// Silent frames to write before the packet.
    pub silence: usize,
}

/// Audio frames written so far, placed on the timeline by the wall-clock time WASAPI gives each packet.
///
/// WASAPI loopback delivers nothing while the system is silent, so the timeline pads those gaps with silence
/// to keep the audio aligned with the video.
#[derive(Debug)]
pub struct AudioClock {
    rate: u32,
    written: i64,
}

impl AudioClock {
    /// A clock for audio at `rate` Hz, starting at the origin.
    #[must_use]
    pub const fn new(rate: u32) -> Self {
        Self { rate, written: 0 }
    }

    /// The plan for a packet of `frames` frames whose first frame sits at `packet_ticks` on the timeline.
    #[must_use]
    pub fn plan(&self, packet_ticks: i64, frames: usize) -> AudioPlan {
        let expected = audio_time(self.written, self.rate);
        let gap = packet_ticks.saturating_sub(expected);
        if gap > AUDIO_GAP_TOLERANCE_TICKS {
            let silence = ticks_to_frames(gap.min(MAX_SILENCE_TICKS), self.rate);
            return AudioPlan {
                skip: 0,
                silence: usize::try_from(silence).unwrap_or(0),
            };
        }
        let overlap = ticks_to_frames(-gap, self.rate).max(0);
        AudioPlan {
            skip: usize::try_from(overlap).unwrap_or(usize::MAX).min(frames),
            silence: 0,
        }
    }

    /// Timeline position of the next frame to write, in 100 ns ticks.
    #[must_use]
    pub fn now_ticks(&self) -> i64 {
        audio_time(self.written, self.rate)
    }

    /// Records that `frames` frames were written.
    pub fn advance(&mut self, frames: usize) {
        self.written = self
            .written
            .saturating_add(i64::try_from(frames).unwrap_or(i64::MAX));
    }

    /// Frames of silence that bring the timeline up to `target_ticks` when it lags, at most five seconds at once.
    #[must_use]
    pub fn catch_up_frames(&self, target_ticks: i64) -> usize {
        let behind = target_ticks.saturating_sub(self.now_ticks());
        if behind <= 0 {
            return 0;
        }
        usize::try_from(ticks_to_frames(behind.min(MAX_SILENCE_TICKS), self.rate)).unwrap_or(0)
    }
}

/// Time of audio frame `frames` at `rate`, in 100 ns ticks.
#[must_use]
pub fn audio_time(frames: i64, rate: u32) -> i64 {
    frames.saturating_mul(TICKS_PER_SEC) / i64::from(rate.max(1))
}

/// The label of the elapsed time as the pill shows it: `m:ss` (`1:24`, `0:07`), and `h:mm:ss` from one hour on.
#[must_use]
pub fn format_elapsed(elapsed: Duration) -> String {
    let total = elapsed.as_secs();
    let (hours, minutes, seconds) = (total / 3600, total % 3600 / 60, total % 60);
    if hours == 0 {
        format!("{minutes}:{seconds:02}")
    } else {
        format!("{hours}:{minutes:02}:{seconds:02}")
    }
}

/// The file name of a recording started at local `date` (year, month, day) and `time` (hour, minute, second).
#[must_use]
pub fn file_name(date: (u16, u16, u16), time: (u16, u16, u16)) -> String {
    let ((year, month, day), (hour, minute, second)) = (date, time);
    format!(
        "{name} {year:04}-{month:02}-{day:02} {hour:02}-{minute:02}-{second:02}.mp4",
        name = vnotch_core::branding::DISPLAY_NAME
    )
}

/// The folder recordings go to: an absolute setting is used as is, a relative one (the default
/// `Videos\V-Notch`) is taken under the user profile folder `profile`.
#[must_use]
pub fn resolve_dir(setting: &str, profile: &Path) -> PathBuf {
    // "Copy as path" in Explorer wraps the path in quotes.
    let text = setting.trim().trim_matches('"').trim();
    if text.is_empty() {
        return profile.join("Videos").join("V-Notch");
    }
    if is_absolute_windows(text) {
        PathBuf::from(text)
    } else {
        profile.join(text)
    }
}

/// Whether `text` is an absolute Windows path (`C:\...` or a UNC `\\server\...`).
fn is_absolute_windows(text: &str) -> bool {
    let bytes = text.as_bytes();
    text.starts_with("\\\\")
        || (bytes.len() >= 3 && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fps_setting_accepts_only_sixty_and_defaults_to_thirty() {
        assert_eq!(fps_from_setting(60), 60);
        assert_eq!(fps_from_setting(30), 30);
        assert_eq!(fps_from_setting(0), 30);
        assert_eq!(fps_from_setting(144), 30);
    }

    #[test]
    fn quality_parses_case_insensitively_with_medium_fallback() {
        assert_eq!(Quality::parse(" Low "), Quality::Low);
        assert_eq!(Quality::parse("HIGH"), Quality::High);
        assert_eq!(Quality::parse("medium"), Quality::Medium);
        assert_eq!(Quality::parse("ultra"), Quality::Medium);
        assert_eq!(Quality::parse(""), Quality::Medium);
    }

    #[test]
    fn bitrate_scales_with_pixels_rate_and_quality_within_bounds() {
        assert_eq!(video_bitrate(1920, 1080, 30, Quality::Medium), 6_220_800);
        assert_eq!(video_bitrate(1920, 1080, 60, Quality::High), 24_883_200);
        assert_eq!(video_bitrate(16, 16, 30, Quality::Low), 1_000_000);
        assert_eq!(video_bitrate(7680, 4320, 60, Quality::High), 40_000_000);
    }

    #[test]
    fn even_size_rounds_down_and_rejects_degenerate_frames() {
        assert_eq!(even_size(1921, 1081), Some((1920, 1080)));
        assert_eq!(even_size(1920, 1080), Some((1920, 1080)));
        assert_eq!(even_size(3, 2), Some((2, 2)));
        assert_eq!(even_size(1, 1080), None);
        assert_eq!(even_size(0, 1080), None);
        assert_eq!(even_size(-4, 1080), None);
    }

    #[test]
    fn frame_times_are_exact_multiples_of_the_frame_duration() {
        assert_eq!(frame_time(0, 30), 0);
        assert_eq!(frame_time(1, 30), 333_333);
        assert_eq!(frame_time(30, 30), TICKS_PER_SEC);
        assert_eq!(frame_time(60, 60), TICKS_PER_SEC);
        assert!(frame_due(1, 30, 333_333));
        assert!(!frame_due(1, 30, 333_332));
    }

    #[test]
    fn audio_clock_pads_gaps_and_drops_overlap() {
        let mut clock = AudioClock::new(48_000);
        assert_eq!(
            clock.plan(0, 480),
            AudioPlan {
                skip: 0,
                silence: 0
            }
        );
        clock.advance(480);
        // The timeline is at 100_000 ticks (480 frames). A packet 100 ms later leaves 4800 silent frames.
        assert_eq!(
            clock.plan(100_000 + 1_000_000, 480),
            AudioPlan {
                skip: 0,
                silence: 4800
            }
        );
        // A packet that starts 5 ms before the timeline's end: its first 240 frames are already written.
        assert_eq!(
            clock.plan(100_000 - 50_000, 480),
            AudioPlan {
                skip: 240,
                silence: 0
            }
        );
    }

    #[test]
    fn audio_packets_before_the_origin_are_dropped_up_to_their_length() {
        let clock = AudioClock::new(48_000);
        assert_eq!(
            clock.plan(-50_000, 480),
            AudioPlan {
                skip: 240,
                silence: 0
            }
        );
        assert_eq!(
            clock.plan(-1_000_000, 480),
            AudioPlan {
                skip: 480,
                silence: 0
            }
        );
    }

    #[test]
    fn audio_gap_padding_is_capped() {
        let clock = AudioClock::new(48_000);
        let plan = clock.plan(60 * TICKS_PER_SEC, 480);
        assert_eq!(plan.silence, 5 * 48_000);
    }

    #[test]
    fn audio_catch_up_pads_only_when_the_timeline_lags() {
        let mut clock = AudioClock::new(48_000);
        assert_eq!(clock.catch_up_frames(0), 0);
        // One second behind: 48000 silent frames, all at once.
        assert_eq!(clock.catch_up_frames(TICKS_PER_SEC), 48_000);
        // Longer lags are padded in capped steps.
        assert_eq!(clock.catch_up_frames(60 * TICKS_PER_SEC), 5 * 48_000);
        clock.advance(48_000);
        assert_eq!(clock.catch_up_frames(TICKS_PER_SEC), 0);
    }

    #[test]
    fn elapsed_label_is_minutes_and_seconds_then_hours() {
        assert_eq!(format_elapsed(Duration::from_secs(0)), "0:00");
        assert_eq!(format_elapsed(Duration::from_millis(59_999)), "0:59");
        assert_eq!(format_elapsed(Duration::from_secs(61)), "1:01");
        assert_eq!(format_elapsed(Duration::from_secs(84)), "1:24");
        assert_eq!(format_elapsed(Duration::from_secs(3599)), "59:59");
        assert_eq!(format_elapsed(Duration::from_secs(3600)), "1:00:00");
        assert_eq!(format_elapsed(Duration::from_secs(3725)), "1:02:05");
    }

    #[test]
    fn file_name_is_sortable_and_zero_padded() {
        assert_eq!(
            file_name((2026, 2, 3), (4, 5, 6)),
            format!(
                "{} 2026-02-03 04-05-06.mp4",
                vnotch_core::branding::DISPLAY_NAME
            )
        );
    }

    #[test]
    fn default_setting_resolves_under_the_profile_videos_folder() {
        let profile = Path::new(r"C:\Users\ana");
        assert_eq!(
            resolve_dir("Videos\\V-Notch", profile),
            PathBuf::from(r"C:\Users\ana\Videos\V-Notch")
        );
        assert_eq!(
            resolve_dir("", profile),
            PathBuf::from(r"C:\Users\ana\Videos\V-Notch")
        );
        assert_eq!(
            resolve_dir(r"D:\Captures", profile),
            PathBuf::from(r"D:\Captures")
        );
        assert_eq!(
            resolve_dir(r"\\nas\share\rec", profile),
            PathBuf::from(r"\\nas\share\rec")
        );
    }

    #[test]
    fn a_quoted_folder_is_the_folder_inside_the_quotes() {
        assert_eq!(
            resolve_dir("\"D:\\Clips\"", Path::new(r"C:\Users\me")),
            PathBuf::from(r"D:\Clips")
        );
    }

    #[test]
    fn aac_rates_are_the_encoder_supported_ones() {
        assert!(AAC_RATES.contains(&48_000));
        assert!(AAC_RATES.contains(&44_100));
    }
}
