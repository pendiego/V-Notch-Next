//! One recording, start to finish, on the recorder worker thread.
//!
//! The timeline starts when the recording is requested, not when the first picture arrives: frames that fall
//! before the first captured picture show that picture, and audio is placed from the same origin. The loop then
//! writes every video frame that is due (a frame is repeated while the screen is still) and forwards the system
//! audio, padding its gaps with silence. The sink writer is finalized on every path after it is opened, so the file
//! plays even when the recording ends with an error.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use windows::Graphics::Capture::Direct3D11CaptureFrame;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_FULL, MFShutdown, MFStartup};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

use super::audio::{self, Chunk, Loopback};
use super::capture::{self, Capture};
use super::d3d::{Gpu, Readback};
use super::encoder::{self, Encoder, Layout};
use super::policy::{self, AudioClock, Quality, TICKS_PER_SEC};

/// How long the pump sleeps between passes; short enough that a frame is never more than a few ms late.
const PASS_INTERVAL: Duration = Duration::from_millis(2);
/// The rate of the audio track when there is no audio: any value keeps the clock well formed.
const NO_AUDIO_RATE: u32 = 48_000;
/// How far behind now the audio timeline may run before it is padded: packets arrive at most ~200 ms late.
const AUDIO_IDLE_SLACK_TICKS: i64 = 3_000_000;

/// What one recording needs, resolved from the settings.
#[derive(Debug, Clone)]
pub struct Job {
    /// The MP4 file to write.
    pub path: PathBuf,
    /// The GDI device name of the display to record, or empty for the primary display.
    pub monitor: String,
    /// Frames per second.
    pub fps: u32,
    /// Quality, which sets the bitrate.
    pub quality: Quality,
    /// Whether to record system audio.
    pub sound: bool,
}

/// Records `job` until `stop` is set or the recording fails. Returns the notes the user should see that did
/// not stop the recording (system audio that could not start).
///
/// # Errors
/// Returns why the recording stopped. The file is finalized either way once it was opened.
pub fn run(job: &Job, stop: &AtomicBool) -> Result<Vec<String>, String> {
    let origin = now_ticks();
    let _mf = MediaFoundation::start()?;
    let gpu = Gpu::new()?;
    let display = capture::resolve(&job.monitor)?;
    let (capture, size) = Capture::start(&gpu, display.handle)?;
    let (width, height) =
        policy::even_size(size.Width, size.Height).ok_or("the display has no usable size")?;
    let mut notes = Vec::new();
    let audio = start_audio(job.sound, &mut notes);
    let layout = Layout {
        width,
        height,
        fps: job.fps,
        bitrate: policy::video_bitrate(width, height, job.fps, job.quality),
        audio_rate: audio.as_ref().map(|a| a.rate),
    };
    let readback = Readback::new(&gpu, width, height)?;
    let encoder = Encoder::create(&job.path, &layout)?;
    let result = {
        let mut pump = Pump {
            capture: &capture,
            encoder: &encoder,
            readback: &readback,
            layout,
            origin,
            next_frame: 0,
            audio,
            clock: AudioClock::new(layout.audio_rate.unwrap_or(NO_AUDIO_RATE)),
        };
        // Dropping the pump stops the audio thread before the file is finalized.
        pump.run(stop)
    };
    // Finalize before anything else is dropped: the file is only complete after this call.
    let finished = encoder.finish();
    result.and(finished).map(|()| notes)
}

/// The system audio of a recording when `enabled`; a failure is a note, and the recording goes on without it.
fn start_audio(enabled: bool, notes: &mut Vec<String>) -> Option<Loopback> {
    if !enabled {
        return None;
    }
    match audio::start() {
        Ok(loopback) => Some(loopback),
        Err(reason) => {
            notes.push(format!(
                "system audio is unavailable ({reason}); recording video only"
            ));
            None
        }
    }
}

/// The state of one recording's loop: what is written so far and where the timeline starts.
struct Pump<'a> {
    capture: &'a Capture,
    encoder: &'a Encoder,
    readback: &'a Readback,
    layout: Layout,
    /// When the recording was requested, in 100 ns ticks; the timeline's zero.
    origin: i64,
    /// Index of the next video frame to write.
    next_frame: u64,
    audio: Option<Loopback>,
    clock: AudioClock,
}

impl Pump<'_> {
    /// Runs passes until `stop` is set, then releases the newest frame. Errors end the loop.
    fn run(&mut self, stop: &AtomicBool) -> Result<(), String> {
        let mut latest: Option<Direct3D11CaptureFrame> = None;
        let result = self
            .pass_loop(stop, &mut latest)
            .and_then(|()| self.write_audio(0));
        if let Some(frame) = latest {
            let _ = frame.Close();
        }
        result
    }

    fn pass_loop(
        &mut self,
        stop: &AtomicBool,
        latest: &mut Option<Direct3D11CaptureFrame>,
    ) -> Result<(), String> {
        while !stop.load(Ordering::Acquire) {
            if self.capture.is_closed() {
                return Err("the recorded display was disconnected".to_owned());
            }
            if let Some(previous) = self
                .capture
                .newest()
                .and_then(|frame| latest.replace(frame))
            {
                let _ = previous.Close();
            }
            self.write_audio(AUDIO_IDLE_SLACK_TICKS)?;
            if let Some(frame) = latest.as_ref() {
                self.write_frames(frame)?;
            }
            thread::sleep(PASS_INTERVAL);
        }
        Ok(())
    }

    /// Writes the video frames that are due from the newest picture.
    fn write_frames(&mut self, frame: &Direct3D11CaptureFrame) -> Result<(), String> {
        self.check_size()?;
        let texture = capture::frame_texture(frame)?;
        let elapsed = now_ticks() - self.origin;
        self.write_due_frames(&texture, elapsed)
    }

    /// Fails when the display changed size: the encoder is configured for one size.
    fn check_size(&self) -> Result<(), String> {
        match self.capture.current_size() {
            Some(size) => match policy::even_size(size.Width, size.Height) {
                Some((w, h)) if w == self.layout.width && h == self.layout.height => Ok(()),
                _ => Err("the display changed size".to_owned()),
            },
            None => Err("the display is no longer available".to_owned()),
        }
    }

    /// Writes every frame whose time has come, repeating the newest captured picture when the screen is still.
    fn write_due_frames(&mut self, texture: &ID3D11Texture2D, elapsed: i64) -> Result<(), String> {
        let fps = self.layout.fps;
        let size = (self.layout.width, self.layout.height);
        while policy::frame_due(self.next_frame, fps, elapsed) {
            let time = policy::frame_time(self.next_frame, fps);
            let duration = policy::frame_time(self.next_frame + 1, fps) - time;
            let readback = self.readback;
            let sample = encoder::video_sample(size, (time, duration), |dst, stride| {
                readback.read(texture, dst, stride)
            })?;
            self.encoder.write_video(&sample)?;
            self.next_frame += 1;
        }
        Ok(())
    }

    /// Forwards the queued loopback packets on the timeline, padding gaps with silence. WASAPI loopback delivers
    /// nothing while the output is silent, so the timeline is also padded up to `slack` ticks before now: silence
    /// there is correct, and a packet still in flight (at most ~200 ms old) lands after it. Packets from before the
    /// origin are dropped.
    fn write_audio(&mut self, slack: i64) -> Result<(), String> {
        let Some(audio) = self.audio.as_ref() else {
            return Ok(());
        };
        let pending: Vec<Chunk> = std::iter::from_fn(|| audio.chunks.try_recv().ok()).collect();
        for chunk in pending {
            self.write_chunk(&chunk)?;
        }
        let frames = self
            .clock
            .catch_up_frames(now_ticks() - self.origin - slack);
        if frames > 0 {
            self.write_block(&vec![0i16; frames * 2], frames)?;
        }
        Ok(())
    }

    fn write_chunk(&mut self, chunk: &Chunk) -> Result<(), String> {
        let frames = chunk.pcm.len() / 2;
        let plan = self.clock.plan(chunk.ticks - self.origin, frames);
        if plan.silence > 0 {
            let silence = vec![0i16; plan.silence * 2];
            self.write_block(&silence, plan.silence)?;
        }
        if plan.skip < frames {
            let kept = &chunk.pcm[plan.skip * 2..];
            self.write_block(kept, kept.len() / 2)?;
        }
        Ok(())
    }

    /// Writes `frames` stereo frames at the clock's position and advances the clock.
    fn write_block(&mut self, samples: &[i16], frames: usize) -> Result<(), String> {
        let rate = self.layout.audio_rate.unwrap_or(NO_AUDIO_RATE);
        let time = self.clock.now_ticks();
        let duration = policy::audio_time(i64::try_from(frames).unwrap_or(0), rate);
        let sample = encoder::audio_sample(samples, time, duration)?;
        self.encoder.write_audio(&sample)?;
        self.clock.advance(frames);
        Ok(())
    }
}

/// Media Foundation for the worker thread: started on creation, shut down on drop.
struct MediaFoundation;

impl MediaFoundation {
    fn start() -> Result<Self, String> {
        // SAFETY: joins the multithreaded WinRT apartment; an already-joined thread reports a benign status.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        // SAFETY: starts the platform with the full feature set; every start is paired with a shutdown on drop.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }
            .map_err(|e| format!("Media Foundation: {e}"))?;
        Ok(Self)
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        // SAFETY: balances the successful `MFStartup` in `start`.
        let _ = unsafe { MFShutdown() };
    }
}

/// The QPC clock in 100 ns ticks, the time base WASAPI packets use too.
#[must_use]
pub fn now_ticks() -> i64 {
    let mut counter = 0i64;
    let mut frequency = 0i64;
    // SAFETY: both calls write to live locals and cannot fail on supported Windows versions.
    unsafe {
        let _ = QueryPerformanceCounter(&raw mut counter);
        let _ = QueryPerformanceFrequency(&raw mut frequency);
    }
    let frequency = frequency.max(1);
    let scaled = i128::from(counter) * i128::from(TICKS_PER_SEC) / i128::from(frequency);
    i64::try_from(scaled).unwrap_or(i64::MAX)
}
