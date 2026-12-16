//! System audio for the recording: a WASAPI loopback capture of the default render endpoint, converted to 16-bit
//! stereo PCM. Packets carry the QPC time of their first frame, which the session places on the timeline.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::core::GUID;

use super::policy::AAC_RATES;

/// Buffer length WASAPI is asked for, in 100 ns units (200 ms).
const BUFFER_DURATION_100NS: i64 = 2_000_000;
/// How long the capture thread sleeps between polls of the endpoint.
const POLL_INTERVAL: Duration = Duration::from_millis(5);
/// `WAVE_FORMAT_IEEE_FLOAT`, the format tag of float mix formats.
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
/// `WAVE_FORMAT_EXTENSIBLE`, whose sub-format names the real encoding.
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
const KSDATAFORMAT_IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);

/// How the device's samples are encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKind {
    /// 32-bit IEEE float, the usual shared-mode mix format.
    Float32,
    /// 16-bit signed integer.
    Int16,
}

impl SampleKind {
    /// Bytes of one sample.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Float32 => 4,
            Self::Int16 => 2,
        }
    }
}

/// One packet of loopback audio, already 16-bit stereo.
pub struct Chunk {
    /// QPC time of the packet's first frame, in 100 ns ticks.
    pub ticks: i64,
    /// Interleaved stereo samples: two per frame.
    pub pcm: Vec<i16>,
}

/// A running loopback capture. Dropping it stops the capture thread and waits for it.
pub struct Loopback {
    /// Sample rate of the chunks, which the encoder's audio track uses.
    pub rate: u32,
    /// The chunks in capture order.
    pub chunks: Receiver<Chunk>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Starts the loopback capture of the default render endpoint.
///
/// # Errors
/// Returns why the endpoint cannot be captured: no device, an unsupported mix format or rate.
pub fn start() -> Result<Loopback, String> {
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, String>>(1);
    let (chunk_tx, chunks) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let thread = thread::Builder::new()
        .name("recorder-audio".to_owned())
        .spawn(move || run(&ready_tx, &chunk_tx, &thread_stop))
        .map_err(|e| format!("audio thread: {e}"))?;
    let rate = ready_rx
        .recv()
        .map_err(|_| "audio thread ended before it started".to_owned())??;
    Ok(Loopback {
        rate,
        chunks,
        stop,
        thread: Some(thread),
    })
}

/// The capture thread: opens the endpoint, reports the rate, then forwards packets until stopped.
fn run(ready: &SyncSender<Result<u32, String>>, chunks: &Sender<Chunk>, stop: &AtomicBool) {
    let open = match Open::new() {
        Ok(open) => open,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let _ = ready.send(Ok(open.rate));
    while !stop.load(Ordering::Acquire) {
        match open.drain(chunks) {
            Ok(true) => {}
            Ok(false) => thread::sleep(POLL_INTERVAL),
            Err(_) => break,
        }
    }
}

/// An initialised, started loopback client and its capture service.
struct Open {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    rate: u32,
    channels: usize,
    kind: SampleKind,
}

impl Open {
    /// Opens the default render endpoint in loopback and starts it.
    fn new() -> Result<Self, String> {
        join_com()?;
        let client = default_client()?;
        // SAFETY: returns a COM-allocated format, freed by `MixFormat` on drop.
        let mix =
            MixFormat(unsafe { client.GetMixFormat() }.map_err(|e| format!("mix format: {e}"))?);
        let (rate, channels, kind) = parse_format(mix.0)?;
        if !AAC_RATES.contains(&rate) {
            return Err(format!(
                "system audio runs at {rate} Hz; AAC needs 44100 or 48000"
            ));
        }
        // SAFETY: the mix format is the endpoint's own, which shared-mode loopback accepts.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                BUFFER_DURATION_100NS,
                0,
                mix.0,
                None,
            )
        }
        .map_err(|e| format!("loopback: {e}"))?;
        // SAFETY: the client is initialised, so its capture service exists.
        let capture: IAudioCaptureClient =
            unsafe { client.GetService() }.map_err(|e| format!("capture service: {e}"))?;
        // SAFETY: starts the initialised client.
        unsafe { client.Start() }.map_err(|e| format!("start loopback: {e}"))?;
        Ok(Self {
            client,
            capture,
            rate,
            channels,
            kind,
        })
    }

    /// Forwards every packet waiting in the endpoint. Returns whether any packet was forwarded.
    fn drain(&self, chunks: &Sender<Chunk>) -> Result<bool, String> {
        let mut any = false;
        while let Some(chunk) = self.next_packet()? {
            any = true;
            if chunks.send(chunk).is_err() {
                break;
            }
        }
        Ok(any)
    }

    /// The next waiting packet as a chunk, or `None` when the endpoint has none.
    fn next_packet(&self) -> Result<Option<Chunk>, String> {
        // SAFETY: reads the size of the next packet from the started capture service.
        let frames = unsafe { self.capture.GetNextPacketSize() }
            .map_err(|e| format!("audio packet: {e}"))?;
        if frames == 0 {
            return Ok(None);
        }
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut count = 0u32;
        let mut flags = 0u32;
        let mut qpc = 0u64;
        // SAFETY: the out-pointers are locals; the buffer is released with `ReleaseBuffer` below.
        unsafe {
            self.capture.GetBuffer(
                &raw mut data,
                &raw mut count,
                &raw mut flags,
                None,
                Some(&raw mut qpc),
            )
        }
        .map_err(|e| format!("audio buffer: {e}"))?;
        let pcm = self.decode(data.cast_const(), count, flags);
        // SAFETY: balances the successful `GetBuffer` above, with the frame count it returned.
        unsafe { self.capture.ReleaseBuffer(count) }
            .map_err(|e| format!("release audio buffer: {e}"))?;
        Ok(Some(Chunk {
            ticks: i64::try_from(qpc).unwrap_or(i64::MAX),
            pcm,
        }))
    }

    /// The stereo samples of a packet of `frames` frames at `data`: silence when WASAPI flags the packet silent.
    fn decode(&self, data: *const u8, frames: u32, flags: u32) -> Vec<i16> {
        let count = usize::try_from(frames).unwrap_or(0);
        let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned() != 0 || data.is_null();
        if silent {
            return vec![0; count * 2];
        }
        let block = self.channels * self.kind.bytes();
        // SAFETY: WASAPI guarantees `frames` frames of `block` bytes at `data` until the buffer is released.
        let bytes = unsafe { std::slice::from_raw_parts(data, count * block) };
        let mut pcm = Vec::with_capacity(count * 2);
        to_stereo(bytes, self.channels, self.kind, &mut pcm);
        pcm
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: stopping a started client; a no-op when it already stopped.
        let _ = unsafe { self.client.Stop() };
    }
}

/// Joins the multithreaded apartment. `RPC_E_CHANGED_MODE` means the thread is already in another one, which COM
/// still lets this code use.
pub(crate) fn join_com() -> Result<(), String> {
    // SAFETY: initialises COM on this capture thread; paired with nothing, as the thread ends with the capture.
    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if init.is_err() && init != RPC_E_CHANGED_MODE {
        return Err(format!("COM: {init:?}"));
    }
    Ok(())
}

/// The default render endpoint's audio client, not yet initialised.
fn default_client() -> Result<IAudioClient, String> {
    // SAFETY: standard COM class activation of the device enumerator.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| format!("audio devices: {e}"))?;
    // SAFETY: the default render endpoint for the console role.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
        .map_err(|e| format!("playback device: {e}"))?;
    // SAFETY: activates the audio client of the endpoint.
    unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(|e| format!("audio client: {e}"))
}

/// The COM-allocated mix format, freed on drop.
pub(crate) struct MixFormat(pub(crate) *mut WAVEFORMATEX);

impl Drop for MixFormat {
    fn drop(&mut self) {
        // SAFETY: the pointer came from `GetMixFormat` and is freed exactly once.
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

/// The sample rate, channel count and encoding of a mix format.
///
/// # Errors
/// Returns why the format is not one the recorder reads (anything but float32 or 16-bit PCM).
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
fn extensible_is_float(format: *const WAVEFORMATEX) -> bool {
    // SAFETY: the extensible header is only read when the format tag says it is extensible (checked by the caller)
    // and its `cbSize` covers the sub-format; `read_unaligned` tolerates the packed layout.
    let extensible = unsafe { std::ptr::read_unaligned(format.cast::<WAVEFORMATEXTENSIBLE>()) };
    let sub = extensible.SubFormat;
    sub == KSDATAFORMAT_IEEE_FLOAT
}

/// Converts `bytes` of interleaved frames of `channels` channels to stereo 16-bit samples appended to `out`: the
/// left channel is the first, the right the second, mono is duplicated, and further channels are dropped.
#[allow(
    clippy::cast_possible_truncation,
    reason = "float samples are clamped to [-1, 1] before the scale, so the value fits 16 bits"
)]
pub fn to_stereo(bytes: &[u8], channels: usize, kind: SampleKind, out: &mut Vec<i16>) {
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
