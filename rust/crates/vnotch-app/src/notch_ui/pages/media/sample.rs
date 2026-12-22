//! DEBUG SAMPLE, FOR THE OFFSCREEN SNAPSHOT TOOL ONLY.
//!
//! With `VNOTCH_MEDIA_SAMPLE=1` the Media page draws a fixed track (a title, an artist, a gradient cover, a bar at 72 s of
//! 4:03, pinned) instead of the live media session, so `vnotch.exe --snapshot-window notch out.png --expanded --view media` shows a
//! populated page. Nothing here runs when the variable is unset.

use std::sync::Arc;

use crate::media_feed::EngineSnapshot as MediaSnapshot;
use vnotch_core::media::progress::{ProgressState, UiProgressFrame};

use crate::media_art::Artwork;
use crate::media_feed::{DisplayText, MediaState};
use crate::ticks::TICKS_PER_SECOND;

/// Whether the sample replaces the live session.
pub(super) fn enabled() -> bool {
    std::env::var_os("VNOTCH_MEDIA_SAMPLE").is_some_and(|v| v == "1")
}

/// The widget named by `VNOTCH_MEDIA_SLOT` (`calendar`, `clock`, `wordclock`, `digitalclock`, `weather`, `none`).
pub(super) fn slot_override() -> Option<String> {
    std::env::var("VNOTCH_MEDIA_SLOT").ok()
}

const POSITION_SECONDS: i64 = 72;
const DURATION_SECONDS: i64 = 243;
/// The session volume the page shows.
pub(super) const VOLUME: f32 = 0.62;

/// The sample session: a playing, seekable track with a cover.
pub(super) fn state() -> MediaState {
    let mut st = MediaState::default();
    st.snapshot = Some(Arc::new(MediaSnapshot {
        session_key: "sample".to_owned(),
        source_app_id: "Spotify.exe".to_owned(),
        media_source: "Spotify".to_owned(),
        track: "Midnight City".to_owned(),
        artist: "M83".to_owned(),
        playback_rate: 1.0,
        is_playing: true,
        is_seek_enabled: true,
        is_pinned: true,
        duration_ticks: DURATION_SECONDS * TICKS_PER_SECOND,
        position_ticks: POSITION_SECONDS * TICKS_PER_SECOND,
        ..MediaSnapshot::default()
    }));
    st.display = DisplayText {
        title: "Midnight City".to_owned(),
        artist: "M83".to_owned(),
    };
    st.artwork = Some(Arc::new(cover(96)));
    st.polled = true;
    st.track_generation = 1;
    match std::env::var("VNOTCH_MEDIA_LYRICS").as_deref() {
        Ok("1") => st.lyrics.lines = Some(Arc::new(lyrics())),
        Ok("search") => st.lyrics.searching = true,
        _ => {}
    }
    // `VNOTCH_MEDIA_CANVAS=<mp4>`: that clip plays as the track's Spotify Canvas (it shows with the lyrics on).
    st.canvas = std::env::var("VNOTCH_MEDIA_CANVAS").ok().map(Arc::from);
    st
}

/// One lyric line, started before the sample's position (`VNOTCH_MEDIA_LYRICS=1`).
fn lyrics() -> vnotch_core::lyrics::ParsedLyrics {
    use vnotch_core::lyrics::{ParsedLyricLine, ParsedLyricWord, ParsedLyrics};
    let text = "All the sudden, I'm hypnotized".to_owned();
    // Word spans around the sample's 72 s position: "All the sudden," sung, "I'm" half way, "hypnotized" to come.
    let at = |s: f64| (s * TICKS_PER_SECOND as f64) as i64;
    let words = [(70.0, 70.6, 0, 3), (70.6, 71.2, 4, 7), (71.2, 72.0, 8, 15), (72.0, 72.8, 16, 19), (72.8, 74.0, 20, 30)]
        .into_iter()
        .map(|(s, e, a, b)| ParsedLyricWord {
            start_ticks: at(s),
            end_ticks: at(e),
            utf8_offset: a,
            utf8_len: b - a,
        })
        .collect::<Vec<_>>();
    ParsedLyrics {
        lines: vec![ParsedLyricLine {
            start_ticks: 0,
            utf8_offset: 0,
            utf8_len: text.len() as u32,
            word_offset: 0,
            word_count: words.len() as u32,
        }],
        words,
        text,
    }
}

/// The sample's progress frame.
pub(super) fn frame() -> UiProgressFrame {
    UiProgressFrame {
        position_ticks: POSITION_SECONDS * TICKS_PER_SECOND,
        duration_ticks: DURATION_SECONDS * TICKS_PER_SECOND,
        show_indeterminate: false,
        state: ProgressState::Playing,
        duration_just_changed: false,
    }
}

/// A violet to orange diagonal gradient with a light disc, as premultiplied BGRA (fully opaque).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sample pixel coordinates are small and channels are clamped to 0..=255 before the cast"
)]
fn cover(side: u32) -> Artwork {
    let mut bgra = Vec::with_capacity((side * side * 4) as usize);
    for row in 0..side {
        for column in 0..side {
            let (across, down) = (
                (column as f32 + 0.5) / side as f32,
                (row as f32 + 0.5) / side as f32,
            );
            let t = f32::midpoint(across, down);
            let in_disc = ((across - 0.5).powi(2) + (down - 0.5).powi(2)).sqrt() < 0.22;
            let disc = if in_disc { 0.35 } else { 0.0 };
            let channel = |from: f32, to: f32| {
                ((from + (to - from) * t + disc).clamp(0.0, 1.0) * 255.0).round() as u8
            };
            bgra.extend_from_slice(&[
                channel(0.60, 0.20),
                channel(0.15, 0.45),
                channel(0.45, 0.95),
                255,
            ]);
        }
    }
    Artwork {
        generation: u64::MAX - 7,
        width: side,
        height: side,
        bgra,
        subject: None,
    }
}
