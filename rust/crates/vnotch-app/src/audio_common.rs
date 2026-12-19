//! Helpers shared by dictation and the voice glance: the elapsed-time label and the WASAPI mix-format helpers of
//! microphone capture.

use std::time::Duration;

#[cfg(windows)]
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
#[cfg(windows)]
use windows::Win32::Media::Audio::WAVEFORMATEX;
#[cfg(windows)]
use windows::Win32::Media::Audio::WAVEFORMATEXTENSIBLE;
#[cfg(windows)]
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
#[cfg(windows)]
use windows::core::GUID;

/// `WAVE_FORMAT_IEEE_FLOAT`, the format tag of float mix formats.
#[cfg(windows)]
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
/// `WAVE_FORMAT_EXTENSIBLE`, whose sub-format names the real encoding.
#[cfg(windows)]
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
#[cfg(windows)]
const KSDATAFORMAT_IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);

/// The label of the elapsed time as the pill shows it: `m:ss` (`1:24`, `0:07`), and `h:mm:ss` from one hour on.
#[must_use]
pub(crate) fn format_elapsed(elapsed: Duration) -> String {
    let total = elapsed.as_secs();
    let (hours, minutes, seconds) = (total / 3600, total % 3600 / 60, total % 60);
    if hours == 0 {
        format!("{minutes}:{seconds:02}")
    } else {
        format!("{hours}:{minutes:02}:{seconds:02}")
    }
}

/// How the device's samples are encoded.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleKind {
    /// 32-bit IEEE float, the usual shared-mode mix format.
    Float32,
    /// 16-bit signed integer.
    Int16,
}

#[cfg(windows)]
impl SampleKind {
    /// Bytes of one sample.
    #[must_use]
    pub(crate) const fn bytes(self) -> usize {
        match self {
            Self::Float32 => 4,
            Self::Int16 => 2,
        }
    }
}

/// Joins the multithreaded apartment. `RPC_E_CHANGED_MODE` means the thread is already in another one, which COM
/// still lets this code use.
#[cfg(windows)]
pub(crate) fn join_com() -> Result<(), String> {
    // SAFETY: initialises COM on this capture thread; paired with nothing, as the thread ends with the capture.
    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if init.is_err() && init != RPC_E_CHANGED_MODE {
        return Err(format!("COM: {init:?}"));
    }
    Ok(())
}

/// The COM-allocated mix format, freed on drop.
#[cfg(windows)]
pub(crate) struct MixFormat(pub(crate) *mut WAVEFORMATEX);

#[cfg(windows)]
impl Drop for MixFormat {
    fn drop(&mut self) {
        // SAFETY: the pointer came from `GetMixFormat` and is freed exactly once.
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

/// The sample rate, channel count and encoding of a mix format.
///
/// # Errors
/// Returns why the format is not one the microphone reads (anything but float32 or 16-bit PCM).
#[cfg(windows)]
pub(crate) fn parse_format(format: *const WAVEFORMATEX) -> Result<(u32, usize, SampleKind), String> {
    if format.is_null() {
        return Err("no mix format".to_owned());
    }
    // SAFETY: `format` is the live mix format from `GetMixFormat`; its header is read by value.
    let header = unsafe { std::ptr::read_unaligned(format) };
    let rate = header.nSamplesPerSec;
    let channels = usize::from(header.nChannels);
    let bits = header.wBitsPerSample;
    let float_tag = header.wFormatTag == WAVE_FORMAT_IEEE_FLOAT
        || (header.wFormatTag == WAVE_FORMAT_EXTENSIBLE && extensible_is_float(format));
    let kind = match (float_tag, bits) {
        (true, 32) => SampleKind::Float32,
        (false, 16) => SampleKind::Int16,
        _ => return Err(format!("unsupported system audio format ({bits}-bit)")),
    };
    if channels == 0 {
        return Err("system audio has no channels".to_owned());
    }
    Ok((rate, channels, kind))
}

/// Whether a `WAVE_FORMAT_EXTENSIBLE` format names the IEEE float sub-format.
#[cfg(windows)]
fn extensible_is_float(format: *const WAVEFORMATEX) -> bool {
    // SAFETY: the extensible header is only read when the format tag says it is extensible (checked by the caller)
    // and its `cbSize` covers the sub-format; `read_unaligned` tolerates the packed layout.
    let extensible = unsafe { std::ptr::read_unaligned(format.cast::<WAVEFORMATEXTENSIBLE>()) };
    let sub = extensible.SubFormat;
    sub == KSDATAFORMAT_IEEE_FLOAT
}

/// Converts `bytes` of interleaved frames of `channels` channels to stereo 16-bit samples appended to `out`: the
/// left channel is the first, the right the second, mono is duplicated, and further channels are dropped.
#[cfg(windows)]
#[allow(
    clippy::cast_possible_truncation,
    reason = "float samples are clamped to [-1, 1] before the scale, so the value fits 16 bits"
)]
pub(crate) fn to_stereo(bytes: &[u8], channels: usize, kind: SampleKind, out: &mut Vec<i16>) {
    let width = kind.bytes();
    let frame = channels * width;
    if channels == 0 || frame == 0 {
        return;
    }
    let sample = |chunk: &[u8]| -> i16 {
        match kind {
            SampleKind::Float32 => {
                let value = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                (value.clamp(-1.0, 1.0) * 32_767.0).round() as i16
            }
            SampleKind::Int16 => i16::from_le_bytes([chunk[0], chunk[1]]),
        }
    };
    for frame_bytes in bytes.chunks_exact(frame) {
        let left = sample(&frame_bytes[..width]);
        let right = if channels >= 2 {
            sample(&frame_bytes[width..2 * width])
        } else {
            left
        };
        out.push(left);
        out.push(right);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

#[cfg(all(test, windows))]
mod wasapi_tests {
    use super::*;

    #[test]
    fn float_stereo_passes_through_scaled_and_clamped() {
        let mut bytes = Vec::new();
        for value in [0.5f32, -0.5, 2.0, -2.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let mut out = Vec::new();
        to_stereo(&bytes, 2, SampleKind::Float32, &mut out);
        assert_eq!(out, vec![16_384, -16_384, 32_767, -32_767]);
    }

    #[test]
    fn mono_is_duplicated_and_extra_channels_are_dropped() {
        let mono: Vec<u8> = [1000i16, -1000]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let mut out = Vec::new();
        to_stereo(&mono, 1, SampleKind::Int16, &mut out);
        assert_eq!(out, vec![1000, 1000, -1000, -1000]);

        // Five channels per frame: only the first two are kept.
        let frame: Vec<u8> = [1i16, 2, 3, 4, 5]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let mut out = Vec::new();
        to_stereo(&frame, 5, SampleKind::Int16, &mut out);
        assert_eq!(out, vec![1, 2]);
    }

    #[test]
    fn partial_frames_are_ignored() {
        let mut out = Vec::new();
        to_stereo(&[0u8; 7], 2, SampleKind::Float32, &mut out);
        assert_eq!(out, Vec::<i16>::new());
    }
}
