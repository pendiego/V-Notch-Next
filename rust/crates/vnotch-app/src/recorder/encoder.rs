//! The Media Foundation sink writer that encodes the recording: H.264 video from BGRA frames (the sink writer
//! converts to NV12), and optional AAC audio from 16-bit stereo PCM. The hardware transform is requested with
//! `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS`; the sink writer falls back to the software one when it cannot use it.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSinkWriter,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MFAudioFormat_AAC, MFAudioFormat_PCM,
    MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFCreateSinkWriterFromURL, MFMediaType_Audio, MFMediaType_Video, MFVideoFormat_H264,
    MFVideoFormat_RGB32, MFVideoInterlace_Progressive,
};
use windows::core::PCWSTR;

/// H.264 Main profile: decodes on every device that plays the file.
const H264_MAIN_PROFILE: u32 = 77;
/// Channels of the AAC track: system audio is downmixed to stereo.
const AUDIO_CHANNELS: u32 = 2;
/// Bytes per stereo PCM frame (two 16-bit samples).
const PCM_FRAME_BYTES: u32 = 4;
/// AAC bitrate of the audio track, in bits per second.
const AUDIO_BITRATE: u32 = 128_000;

/// What the sink writer encodes: the frame size and rate, the video bitrate and the audio rate, when there is
/// an audio track.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    /// Frame width, even.
    pub width: u32,
    /// Frame height, even.
    pub height: u32,
    /// Frames per second.
    pub fps: u32,
    /// Average video bitrate, bits per second.
    pub bitrate: u32,
    /// Sample rate of the audio track, when there is one.
    pub audio_rate: Option<u32>,
}

/// A file being written. [`Encoder::finish`] must run before the file is complete.
pub struct Encoder {
    writer: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
}

impl Encoder {
    /// Opens `path` for writing and configures the streams of `layout`.
    ///
    /// # Errors
    /// Returns the failing Media Foundation call as text.
    pub fn create(path: &Path, layout: &Layout) -> Result<Self, String> {
        let mut attributes: Option<IMFAttributes> = None;
        // SAFETY: `attributes` is a valid out-slot for the new attribute store.
        unsafe { MFCreateAttributes(&raw mut attributes, 1) }
            .map_err(|e| format!("encoder attributes: {e}"))?;
        let attributes = attributes.ok_or("encoder attributes were not created")?;
        // SAFETY: setting a UINT32 on a store we own.
        unsafe { attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1) }
            .map_err(|e| format!("hardware transforms: {e}"))?;
        let url: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `url` is NUL-terminated and outlives the call; the URL names a file, so no byte stream is given.
        let writer = unsafe { MFCreateSinkWriterFromURL(PCWSTR(url.as_ptr()), None, &attributes) }
            .map_err(|e| format!("open {}: {e}", path.display()))?;
        let output = video_type(layout, true).map_err(|e| format!("video type: {e}"))?;
        // SAFETY: `output` is a complete media type.
        let video =
            unsafe { writer.AddStream(&output) }.map_err(|e| format!("video stream: {e}"))?;
        let input = video_type(layout, false).map_err(|e| format!("video type: {e}"))?;
        // SAFETY: `input` describes the frames `write_video` sends.
        unsafe { writer.SetInputMediaType(video, &input, None) }
            .map_err(|e| format!("video input: {e}"))?;
        let audio = match layout.audio_rate {
            Some(rate) => Some(add_audio(&writer, rate)?),
            None => None,
        };
        // SAFETY: all streams are configured.
        unsafe { writer.BeginWriting() }.map_err(|e| format!("begin writing: {e}"))?;
        Ok(Self {
            writer,
            video,
            audio,
        })
    }

    /// Writes one video frame.
    ///
    /// # Errors
    /// Returns the failing sink-writer call as text.
    pub fn write_video(&self, sample: &IMFSample) -> Result<(), String> {
        // SAFETY: the sample is complete (buffer, time and duration) and the stream index is ours.
        unsafe { self.writer.WriteSample(self.video, sample) }
            .map_err(|e| format!("video frame: {e}"))
    }

    /// Writes one block of audio.
    ///
    /// # Errors
    /// Returns the failing sink-writer call as text, or when the file has no audio track.
    pub fn write_audio(&self, sample: &IMFSample) -> Result<(), String> {
        let stream = self.audio.ok_or("the file has no audio track")?;
        // SAFETY: the sample is complete and the stream index is the audio stream we added.
        unsafe { self.writer.WriteSample(stream, sample) }.map_err(|e| format!("audio block: {e}"))
    }

    /// Finalizes the file so that it plays: writes the last packets and the container index.
    ///
    /// # Errors
    /// Returns the failing sink-writer call as text.
    pub fn finish(self) -> Result<(), String> {
        // SAFETY: the writer is still open; it is dropped right after this call.
        unsafe { self.writer.Finalize() }.map_err(|e| format!("finalize: {e}"))
    }
}

/// Adds the AAC track and tells the sink writer the PCM it receives.
fn add_audio(writer: &IMFSinkWriter, rate: u32) -> Result<u32, String> {
    let output = audio_type(rate, true).map_err(|e| format!("audio type: {e}"))?;
    // SAFETY: `output` is a complete AAC media type.
    let stream = unsafe { writer.AddStream(&output) }.map_err(|e| format!("audio stream: {e}"))?;
    let input = audio_type(rate, false).map_err(|e| format!("audio type: {e}"))?;
    // SAFETY: `input` describes the PCM `write_audio` sends.
    unsafe { writer.SetInputMediaType(stream, &input, None) }
        .map_err(|e| format!("audio input: {e}"))?;
    Ok(stream)
}

/// The video media type: H.264 for the file, RGB32 (BGRA in memory) for the frames.
fn video_type(layout: &Layout, encoded: bool) -> windows::core::Result<IMFMediaType> {
    // SAFETY: creates a media type owned by the returned interface.
    let media = unsafe { MFCreateMediaType() }?;
    // SAFETY: each call sets one attribute on the media type created above.
    unsafe {
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        if encoded {
            media.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            media.SetUINT32(&MF_MT_AVG_BITRATE, layout.bitrate)?;
            media.SetUINT32(&MF_MT_MPEG2_PROFILE, H264_MAIN_PROFILE)?;
        } else {
            media.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            // Top-down rows: the frames are copied in display order.
            media.SetUINT32(&MF_MT_DEFAULT_STRIDE, layout.width * 4)?;
        }
        media.SetUINT64(&MF_MT_FRAME_SIZE, pack(layout.width, layout.height))?;
        media.SetUINT64(&MF_MT_FRAME_RATE, pack(layout.fps, 1))?;
        media.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        media.SetUINT32(
            &MF_MT_INTERLACE_MODE,
            MFVideoInterlace_Progressive.0.cast_unsigned(),
        )?;
    }
    Ok(media)
}

/// The audio media type: AAC for the file, 16-bit stereo PCM for the samples.
fn audio_type(rate: u32, encoded: bool) -> windows::core::Result<IMFMediaType> {
    // SAFETY: creates a media type owned by the returned interface.
    let media = unsafe { MFCreateMediaType() }?;
    let bytes_per_second = if encoded {
        AUDIO_BITRATE / 8
    } else {
        rate * PCM_FRAME_BYTES
    };
    let subtype = if encoded {
        &MFAudioFormat_AAC
    } else {
        &MFAudioFormat_PCM
    };
    // SAFETY: each call sets one attribute on the media type created above.
    unsafe {
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, AUDIO_CHANNELS)?;
        media.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes_per_second)?;
        if !encoded {
            media.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, PCM_FRAME_BYTES)?;
        }
    }
    Ok(media)
}

/// Packs a `(high, low)` pair the way Media Foundation stores frame sizes and rates.
fn pack(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

/// A video sample of `size` (width and height) BGRA pixels at `(time, duration)` in 100 ns ticks. `fill` writes
/// the pixels: it gets the buffer and its stride in bytes.
///
/// # Errors
/// Returns the failing Media Foundation call, or the error `fill` returns.
pub fn video_sample(
    size: (u32, u32),
    (time, duration): (i64, i64),
    fill: impl FnOnce(&mut [u8], usize) -> Result<(), String>,
) -> Result<IMFSample, String> {
    let stride = size.0 as usize * 4;
    let total = stride * size.1 as usize;
    let buffer = new_buffer(total)?;
    with_locked(&buffer, total, |dst| fill(dst, stride))?;
    sample(&buffer, time, duration)
}

/// An audio sample of interleaved stereo `samples` at `time` for `duration` (100 ns ticks).
///
/// # Errors
/// Returns the failing Media Foundation call as text.
pub fn audio_sample(samples: &[i16], time: i64, duration: i64) -> Result<IMFSample, String> {
    let total = samples.len() * 2;
    let buffer = new_buffer(total)?;
    with_locked(&buffer, total, |dst| {
        for (out, value) in dst.as_chunks_mut::<2>().0.iter_mut().zip(samples) {
            *out = value.to_le_bytes();
        }
        Ok(())
    })?;
    sample(&buffer, time, duration)
}

fn new_buffer(total: usize) -> Result<IMFMediaBuffer, String> {
    let size = u32::try_from(total).map_err(|_| "frame is too large".to_owned())?;
    // SAFETY: allocates a buffer of `size` bytes owned by the returned interface.
    unsafe { MFCreateMemoryBuffer(size) }.map_err(|e| format!("buffer: {e}"))
}

/// Runs `fill` on the first `total` bytes of `buffer` while it is locked, then sets the length.
fn with_locked(
    buffer: &IMFMediaBuffer,
    total: usize,
    fill: impl FnOnce(&mut [u8]) -> Result<(), String>,
) -> Result<(), String> {
    let mut data: *mut u8 = std::ptr::null_mut();
    // SAFETY: `data` receives the locked pointer; the buffer holds at least `total` bytes (allocated above).
    unsafe { buffer.Lock(&raw mut data, None, None) }.map_err(|e| format!("buffer lock: {e}"))?;
    let result = if data.is_null() {
        Err("buffer lock returned no memory".to_owned())
    } else {
        // SAFETY: the locked region is `total` bytes long, exclusively ours until `Unlock`.
        fill(unsafe { std::slice::from_raw_parts_mut(data, total) })
    };
    // SAFETY: balances the successful `Lock` above.
    unsafe { buffer.Unlock() }.map_err(|e| format!("buffer unlock: {e}"))?;
    result?;
    let length = u32::try_from(total).unwrap_or(u32::MAX);
    // SAFETY: `total` fits the buffer's allocation.
    unsafe { buffer.SetCurrentLength(length) }.map_err(|e| format!("buffer length: {e}"))
}

/// A sample that holds `buffer`, stamped with `time` and `duration`.
fn sample(buffer: &IMFMediaBuffer, time: i64, duration: i64) -> Result<IMFSample, String> {
    // SAFETY: creates a sample owned by the returned interface.
    let sample = unsafe { MFCreateSample() }.map_err(|e| format!("sample: {e}"))?;
    // SAFETY: the sample takes a reference to the buffer, which is complete.
    unsafe { sample.AddBuffer(buffer) }.map_err(|e| format!("sample buffer: {e}"))?;
    // SAFETY: sets the time and duration on the sample created above.
    unsafe { sample.SetSampleTime(time) }.map_err(|e| format!("sample time: {e}"))?;
    // SAFETY: as above.
    unsafe { sample.SetSampleDuration(duration) }.map_err(|e| format!("sample duration: {e}"))?;
    Ok(sample)
}
