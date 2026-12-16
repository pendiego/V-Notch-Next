//! Spotify Canvas video decode: a Media Foundation source reader that yields BGRA frames for the Media page
//! background. The C# `SpotifyCanvasPresenter` plays the same file in a `MediaElement`.

use std::sync::LazyLock;

use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READER_MEDIASOURCE, MF_VERSION, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromURL, MFMediaType_Video, MFSTARTUP_LITE, MFStartup, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{GUID, PCWSTR};

/// `MF_SOURCE_READERF_ENDOFSTREAM`.
const END_OF_STREAM: u32 = 0x2;
/// `E_FAIL`.
const E_FAIL: i32 = -2_147_467_259;
/// `E_POINTER`.
const E_POINTER: i32 = -2_147_467_261;

/// Media Foundation is started once per process; the result is kept, as an `HRESULT` on failure.
static MF_STARTED: LazyLock<Result<(), i32>> = LazyLock::new(|| {
    // SAFETY: `MFStartup` is called once per process, here, with the public Media Foundation version.
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }.map_err(|e| e.code().0)
});

/// One decoded frame: straight BGRA with opaque alpha, `width * 4` bytes per row, top row first.
pub struct CanvasFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// BGRA pixels.
    pub bgra: Vec<u8>,
    /// Presentation time in 100 ns ticks from the start of the stream.
    pub time: i64,
}

/// A Media Foundation reader over one `.mp4` file or `http(s)` URL, decoding to RGB32 scaled to fit a side.
pub struct CanvasVideo {
    reader: IMFSourceReader,
    stream: u32,
    width: u32,
    height: u32,
    /// Row stride in bytes; negative for bottom-up images.
    stride: i32,
}

impl CanvasVideo {
    /// Opens `source` and decodes its video to RGB32, at most `max_side` on the long side.
    ///
    /// # Errors
    /// Returns the `HRESULT` of the first Media Foundation call that fails.
    pub fn open(source: &str, max_side: u32) -> Result<Self, i32> {
        (*MF_STARTED)?;
        let url: Vec<u16> = source.encode_utf16().chain(std::iter::once(0)).collect();
        let reader = open_reader(&url)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0.cast_unsigned();
        let (w, h) = frame_size(&current_type(&reader, stream)?)?;
        let (ow, oh) = fit(w, h, max_side);
        set_output(&reader, stream, ow, oh)?;
        let actual = current_type(&reader, stream)?;
        let (width, height) = frame_size(&actual)?;
        let stride = default_stride(&actual)
            .unwrap_or_else(|| i32::try_from(width.saturating_mul(4)).unwrap_or(i32::MAX));
        Ok(Self {
            reader,
            stream,
            width,
            height,
            stride,
        })
    }

    /// Length of the stream in 100 ns ticks (`MF_PD_DURATION`), `None` when the source does not report one.
    #[must_use]
    pub fn duration(&self) -> Option<i64> {
        // SAFETY: `MF_SOURCE_READER_MEDIASOURCE` asks the reader's own media source; the result is owned here.
        let value = unsafe {
            self.reader.GetPresentationAttribute(
                MF_SOURCE_READER_MEDIASOURCE.0.cast_unsigned(),
                &MF_PD_DURATION,
            )
        }
        .ok()?;
        u64::try_from(&value)
            .ok()
            .and_then(|t| i64::try_from(t).ok())
            .filter(|&t| t > 0)
    }

    /// Seeks back to the first frame, so the next [`Self::next_frame`] starts the stream again.
    ///
    /// # Errors
    /// Returns the `HRESULT` of `SetCurrentPosition`.
    pub fn rewind(&mut self) -> Result<(), i32> {
        let start = PROPVARIANT::from(0_i64);
        // SAFETY: `GUID_NULL` selects 100 ns units; `start` outlives the call.
        unsafe {
            self.reader
                .SetCurrentPosition(&GUID::zeroed(), &raw const start)
        }
        .map_err(|e| e.code().0)
    }

    /// The next frame, or `Ok(None)` at the end of the stream.
    ///
    /// # Errors
    /// Returns the `HRESULT` of the failing Media Foundation call.
    pub fn next_frame(&mut self) -> Result<Option<CanvasFrame>, i32> {
        loop {
            let (mut flags, mut sample) = (0_u32, None::<IMFSample>);
            // SAFETY: valid out-pointers for `ReadSample` on the live reader and its video stream.
            unsafe {
                self.reader.ReadSample(
                    self.stream,
                    0,
                    None,
                    Some(&raw mut flags),
                    None,
                    Some(&raw mut sample),
                )
            }
            .map_err(|e| e.code().0)?;
            if flags & END_OF_STREAM != 0 {
                return Ok(None);
            }
            let Some(sample) = sample else {
                continue;
            };
            // SAFETY: `sample` is a live sample returned by `ReadSample`.
            let time = unsafe { sample.GetSampleTime() }.unwrap_or(0);
            let bgra = read_bgra(&sample, self.width, self.height, self.stride)?;
            return Ok(Some(CanvasFrame {
                width: self.width,
                height: self.height,
                bgra,
                time,
            }));
        }
    }
}

fn open_reader(url: &[u16]) -> Result<IMFSourceReader, i32> {
    let mut attributes: Option<IMFAttributes> = None;
    // SAFETY: `attributes` is a valid out-pointer; the store it receives is owned by this function.
    unsafe { MFCreateAttributes(&raw mut attributes, 1) }.map_err(|e| e.code().0)?;
    let attributes = attributes.ok_or(E_POINTER)?;
    // SAFETY: `attributes` is a live store and the key is a Media Foundation GUID constant.
    unsafe { attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1) }
        .map_err(|e| e.code().0)?;
    // SAFETY: `url` is NUL-terminated and outlives the call.
    unsafe { MFCreateSourceReaderFromURL(PCWSTR(url.as_ptr()), &attributes) }
        .map_err(|e| e.code().0)
}

fn current_type(reader: &IMFSourceReader, stream: u32) -> Result<IMFMediaType, i32> {
    // SAFETY: `reader` is live and `stream` is its video stream.
    unsafe { reader.GetCurrentMediaType(stream) }.map_err(|e| e.code().0)
}

fn frame_size(media_type: &IMFMediaType) -> Result<(u32, u32), i32> {
    // SAFETY: `MF_MT_FRAME_SIZE` is a UINT64 attribute holding width << 32 | height.
    let packed = unsafe { media_type.GetUINT64(&MF_MT_FRAME_SIZE) }.map_err(|e| e.code().0)?;
    Ok((
        u32::try_from(packed >> 32).unwrap_or(0),
        u32::try_from(packed & 0xFFFF_FFFF).unwrap_or(0),
    ))
}

fn default_stride(media_type: &IMFMediaType) -> Option<i32> {
    // SAFETY: optional UINT32 attribute read; the bit pattern of a negative stride is kept.
    let raw = unsafe { media_type.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.ok()?;
    Some(i32::from_ne_bytes(raw.to_ne_bytes()))
}

/// `width` × `height` scaled so the long side is at most `max_side`, with even sides.
fn fit(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let long = width.max(height).max(1);
    if long <= max_side {
        return (width, height);
    }
    let scale = |v: u32| {
        u32::try_from(u64::from(v) * u64::from(max_side) / u64::from(long))
            .unwrap_or(max_side)
            .max(2)
            & !1
    };
    (scale(width), scale(height))
}

fn set_output(reader: &IMFSourceReader, stream: u32, width: u32, height: u32) -> Result<(), i32> {
    // SAFETY: the media type is created and configured here; `SetCurrentMediaType` only reads it.
    unsafe {
        let media_type: IMFMediaType = MFCreateMediaType().map_err(|e| e.code().0)?;
        media_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| e.code().0)?;
        media_type
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(|e| e.code().0)?;
        media_type
            .SetUINT64(
                &MF_MT_FRAME_SIZE,
                (u64::from(width) << 32) | u64::from(height),
            )
            .map_err(|e| e.code().0)?;
        reader
            .SetCurrentMediaType(stream, None, &media_type)
            .map_err(|e| e.code().0)
    }
}

fn read_bgra(sample: &IMFSample, width: u32, height: u32, stride: i32) -> Result<Vec<u8>, i32> {
    let row = usize::try_from(width).unwrap_or(0) * 4;
    let src_stride = usize::try_from(stride.unsigned_abs()).unwrap_or(0);
    let rows = usize::try_from(height).unwrap_or(0);
    // SAFETY: the contiguous buffer is locked for the copy and unlocked before this function returns.
    unsafe {
        let buffer: IMFMediaBuffer = sample.ConvertToContiguousBuffer().map_err(|e| e.code().0)?;
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0_u32);
        buffer
            .Lock(&raw mut ptr, None, Some(&raw mut len))
            .map_err(|e| e.code().0)?;
        let copied = copy_rows(ptr, len, [row, src_stride, rows], stride < 0);
        let _ = buffer.Unlock();
        copied
    }
}

/// Copies a locked buffer into top-down BGRA rows with opaque alpha.
///
/// # Safety
/// `ptr` must point to `len` readable bytes that stay valid for the call.
unsafe fn copy_rows(
    ptr: *const u8,
    len: u32,
    [row, src_stride, rows]: [usize; 3],
    bottom_up: bool,
) -> Result<Vec<u8>, i32> {
    if ptr.is_null() || row == 0 {
        return Err(E_FAIL);
    }
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let src = unsafe { std::slice::from_raw_parts(ptr, usize::try_from(len).unwrap_or(0)) };
    let mut out = vec![0_u8; row * rows];
    for (y, dst) in out.chunks_exact_mut(row).enumerate() {
        let sy = if bottom_up { rows - 1 - y } else { y };
        let start = sy * src_stride;
        let Some(line) = src.get(start..start + row) else {
            return Err(E_FAIL);
        };
        dst.copy_from_slice(line);
        for px in dst.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }
    Ok(out)
}
