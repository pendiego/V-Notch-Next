//! Microphone capture: a WASAPI shared-mode capture of a capture endpoint (the default one unless chosen), mixed
//! down to mono floats.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use vnotch_core::speech::MAX_RECORDING_SECS;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, IAudioCaptureClient,
    IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::HSTRING;

use crate::recorder::audio::{MixFormat, SampleKind, join_com, parse_format, to_stereo};

/// Buffer length WASAPI is asked for, in 100 ns units (200 ms).
const BUFFER_DURATION_100NS: i64 = 2_000_000;
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// A started capture of a microphone.
pub(super) struct Capture {
    client: IAudioClient,
    service: IAudioCaptureClient,
    rate: u32,
    channels: usize,
    kind: SampleKind,
    gain: f32,
}

impl Capture {
    /// Opens the microphone `device_id` (an endpoint id; empty or unavailable = the default one) and starts it.
    /// Every sample is multiplied by `gain` and clamped to [-1, 1].
    pub(super) fn open(device_id: &str, gain: f32) -> Result<Self, String> {
        join_com()?;
        // SAFETY: standard COM class activation of the device enumerator.
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|e| format!("audio devices: {e}"))?;
        let device = match chosen(&enumerator, device_id) {
            Some(device) => device,
            // SAFETY: the default capture endpoint for the console role.
            None => unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }
                .map_err(|e| format!("microphone: {e}"))?,
        };
        // SAFETY: activates the audio client of the endpoint.
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|e| format!("audio client: {e}"))?;
        // SAFETY: returns a COM-allocated format, freed by `MixFormat` on drop.
        let mix =
            MixFormat(unsafe { client.GetMixFormat() }.map_err(|e| format!("mix format: {e}"))?);
        let (rate, channels, kind) = parse_format(mix.0)?;
        // SAFETY: the mix format is the endpoint's own, which shared mode accepts.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                0,
                BUFFER_DURATION_100NS,
                0,
                mix.0,
                None,
            )
        }
        .map_err(|e| format!("microphone init: {e}"))?;
        // SAFETY: the client is initialised, so its capture service exists.
        let service: IAudioCaptureClient =
            unsafe { client.GetService() }.map_err(|e| format!("capture service: {e}"))?;
        // SAFETY: starts the initialised client.
        unsafe { client.Start() }.map_err(|e| format!("start microphone: {e}"))?;
        Ok(Self {
            client,
            service,
            rate,
            channels,
            kind,
            gain,
        })
    }

    /// The capture rate in Hz.
    pub(super) const fn rate(&self) -> u32 {
        self.rate
    }

    /// Records until `stop` is set or the maximum length is reached; returns the mono samples and their rate.
    /// `each(samples, from)` runs every 10 ms with all samples so far and the index where the new ones start.
    pub(super) fn record(
        self,
        stop: &AtomicBool,
        mut each: impl FnMut(&[f32], usize),
    ) -> Result<(Vec<f32>, u32), String> {
        let max = usize::try_from(self.rate)
            .unwrap_or(0)
            .saturating_mul(MAX_RECORDING_SECS as usize);
        let mut samples = Vec::new();
        while !stop.load(Ordering::Acquire) && samples.len() < max {
            let from = samples.len();
            let got = self.drain(&mut samples)?;
            each(&samples, from);
            if !got {
                thread::sleep(POLL_INTERVAL);
            }
        }
        Ok((samples, self.rate))
    }

    /// Appends every packet waiting in the endpoint. Returns whether any arrived.
    fn drain(&self, out: &mut Vec<f32>) -> Result<bool, String> {
        let mut any = false;
        loop {
            // SAFETY: reads the size of the next packet from the started capture service.
            let frames = unsafe { self.service.GetNextPacketSize() }
                .map_err(|e| format!("audio packet: {e}"))?;
            if frames == 0 {
                return Ok(any);
            }
            any = true;
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut count = 0u32;
            let mut flags = 0u32;
            // SAFETY: the out-pointers are locals; the buffer is released below.
            unsafe {
                self.service
                    .GetBuffer(&raw mut data, &raw mut count, &raw mut flags, None, None)
            }
            .map_err(|e| format!("audio buffer: {e}"))?;
            self.append((data.cast_const(), count, flags), out);
            // SAFETY: balances the successful `GetBuffer` above, with the frame count it returned.
            unsafe { self.service.ReleaseBuffer(count) }
                .map_err(|e| format!("release audio buffer: {e}"))?;
        }
    }

    /// Mixes `frames` frames at `data` down to mono and appends them to `out`; silent packets append zeros.
    fn append(&self, (data, frames, flags): (*const u8, u32, u32), out: &mut Vec<f32>) {
        let count = usize::try_from(frames).unwrap_or(0);
        if flags & AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned() != 0 || data.is_null() {
            out.resize(out.len() + count, 0.0);
            return;
        }
        // SAFETY: WASAPI guarantees `frames` frames of the mix format at `data` until the buffer is released.
        let bytes =
            unsafe { std::slice::from_raw_parts(data, count * self.channels * self.kind.bytes()) };
        let mut stereo = Vec::with_capacity(count * 2);
        to_stereo(bytes, self.channels, self.kind, &mut stereo);
        out.extend(stereo.as_chunks::<2>().0.iter().map(|[l, r]| {
            ((f32::from(*l) + f32::from(*r)) / 65_536.0 * self.gain).clamp(-1.0, 1.0)
        }));
    }
}

/// The active endpoint `id`, or `None` for an empty id; an unplugged one is logged and also gives `None`, so
/// dictation falls back to the default microphone.
fn chosen(enumerator: &IMMDeviceEnumerator, id: &str) -> Option<IMMDevice> {
    if id.is_empty() {
        return None;
    }
    // SAFETY: looks up an endpoint by its id string.
    let device = unsafe { enumerator.GetDevice(&HSTRING::from(id)) }.ok();
    // SAFETY: reads the state of a live endpoint.
    let active = device
        .as_ref()
        .is_some_and(|d| unsafe { d.GetState() }.is_ok_and(|s| s == DEVICE_STATE_ACTIVE));
    if !active {
        crate::log::info(
            "SPEECH",
            "chosen microphone unavailable, using the default one",
        );
    }
    device.filter(|_| active)
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: stopping a started client; a no-op when it already stopped.
        let _ = unsafe { self.client.Stop() };
    }
}
