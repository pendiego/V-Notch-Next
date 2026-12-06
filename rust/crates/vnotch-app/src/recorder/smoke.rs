//! Real-API smoke tests: record about two seconds of the primary display to a temporary MP4, then open the file
//! with a Media Foundation source reader and check its streams, a decoded sample from each, and its length. They
//! touch the GPU, the display and (for the audio test) the default playback device, so they are `#[ignore]`d:
//! `cargo test -p vnotch-app --release recorder::smoke -- --ignored --test-threads=1 --nocapture`.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use windows::Win32::Media::MediaFoundation::{
    IMFSourceReader, MF_PD_DURATION, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_VERSION,
    MFCreateSourceReaderFromURL, MFSTARTUP_FULL, MFShutdown, MFStartup,
};
use windows::core::PCWSTR;

use super::policy::Quality;
use super::session::{Job, run};

/// How long the smoke recording runs.
const RECORD_FOR: Duration = Duration::from_secs(2);

/// What the source reader found in the file.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per stream probe, read only by the asserts"
)]
struct Readback {
    video: bool,
    audio: bool,
    decoded_video: bool,
    decoded_audio: bool,
    duration_secs: f64,
}

/// Records `RECORD_FOR` of the primary display with the given audio setting, into a temporary folder.
fn record(name: &str, sound: bool) -> (PathBuf, Vec<String>) {
    let dir = std::env::temp_dir().join(format!("vnotch-rec-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temporary folder");
    let path = dir.join(name);
    let job = Job {
        path: path.clone(),
        monitor: String::new(),
        fps: 30,
        quality: Quality::Low,
        sound,
    };
    let stop = Arc::new(AtomicBool::new(false));
    let timer = Arc::clone(&stop);
    thread::spawn(move || {
        thread::sleep(RECORD_FOR);
        timer.store(true, Ordering::Release);
    });
    let notes = run(&job, &stop).expect("recording finishes cleanly");
    (path, notes)
}

/// Selects stream `index` and reads one sample from it. Returns whether the stream exists and whether a sample
/// decodes. The source reader leaves audio unselected by default, so each stream is selected first.
fn probe_stream(reader: &IMFSourceReader, index: u32) -> (bool, bool) {
    // SAFETY: selects a stream on the live reader; fails for a stream the file does not have.
    if unsafe { reader.SetStreamSelection(index, true) }.is_err() {
        return (false, false);
    }
    // SAFETY: the stream exists once selected; its media type is queried on the live reader.
    let present = unsafe { reader.GetCurrentMediaType(index) }.is_ok();
    let mut flags = 0u32;
    let mut sample = None;
    // SAFETY: reads one sample from the selected stream; the out-pointers are locals.
    let read = unsafe {
        reader.ReadSample(
            index,
            0,
            None,
            Some(&raw mut flags),
            None,
            Some(&raw mut sample),
        )
    }
    .is_ok();
    (present, read && sample.is_some())
}

/// Opens `path` with a source reader and reports its streams, a decoded sample from each, and its length.
#[allow(
    clippy::cast_precision_loss,
    reason = "a test reads a duration of a few seconds"
)]
fn read_back(path: &Path) -> Readback {
    // SAFETY: starts Media Foundation for this test; shut down before returning.
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.expect("Media Foundation");
    let url: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `url` is NUL-terminated and outlives the call.
    let reader = unsafe { MFCreateSourceReaderFromURL(PCWSTR(url.as_ptr()), None) }
        .expect("the recording opens as a media file");
    let (video, decoded_video) =
        probe_stream(&reader, MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32);
    let (audio, decoded_audio) =
        probe_stream(&reader, MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32);
    // SAFETY: reads the presentation duration attribute of the media source.
    let duration = unsafe {
        reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
    }
    .ok()
    .and_then(|value| u64::try_from(&value).ok())
    .unwrap_or(0);
    drop(reader);
    // SAFETY: balances the `MFStartup` above.
    let _ = unsafe { MFShutdown() };
    Readback {
        video,
        audio,
        decoded_video,
        decoded_audio,
        duration_secs: duration as f64 / 1e7,
    }
}

#[allow(
    clippy::print_stdout,
    reason = "the smoke test reports what the recorded file contains"
)]
fn check(path: &Path, notes: &[String], want_audio: bool) {
    let size = std::fs::metadata(path)
        .expect("recording file exists")
        .len();
    let info = read_back(path);
    println!(
        "recording: {size} bytes, video={} (decoded={}) audio={} (decoded={}) duration={:.3}s notes={notes:?}",
        info.video, info.decoded_video, info.audio, info.decoded_audio, info.duration_secs
    );
    assert!(info.video, "the file has a video stream");
    assert!(info.decoded_video, "one video frame decodes");
    assert!(size > 10 * 1024, "the file has content ({size} bytes)");
    assert!(
        (1.5..=3.0).contains(&info.duration_secs),
        "duration {:.3}s is within 1.5-3 s",
        info.duration_secs
    );
    if want_audio {
        assert!(info.audio, "the file has an audio stream");
        assert!(info.decoded_audio, "one audio block decodes");
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
#[ignore = "records the real primary display; run with --ignored"]
fn records_two_seconds_of_the_primary_display() {
    let (path, notes) = record("smoke-video.mp4", false);
    check(&path, &notes, false);
}

#[test]
#[ignore = "records the real display and playback loopback; run with --ignored"]
fn records_system_audio_as_an_aac_track() {
    let (path, notes) = record("smoke-audio.mp4", true);
    check(&path, &notes, true);
}
