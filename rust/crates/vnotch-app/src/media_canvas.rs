//! Spotify Canvas lookups (C# `SpotifyCanvasController` + `SpotifyCanvasService`): while the Media page is open and a
//! Spotify track plays, the shared M10 `SpotifyCanvasHost` resolves the track's Canvas, downloads its `.mp4` (16 MiB
//! cap) into `%APPDATA%\V-Notch\canvas_cache` and answers on the media event queue with the local file. The Media page
//! plays that file (`notch_ui/pages/media/canvas.rs`).

use std::path::Path;
use std::sync::Arc;

#[cfg(windows)]
use serde_json::json;
#[cfg(windows)]
use vnotch_core::media::heuristics::build_track_identity;
#[cfg(windows)]
use vnotch_core::media::platform::{MediaPlatform, is_junk_title};
#[cfg(windows)]
use vnotch_rust::sys::m10::{MediaEvent, MediaSnapshot, SpotifyCanvasHost};

#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::ticks::TICKS_PER_SECOND;

/// `NetworkFeature.Canvas`, the index the core's `network_privacy_allows` reads.
pub(crate) const FEATURE_CANVAS: i32 = 4;

/// The Canvas file a lookup answered with, if it is a downloaded local video. The host answers with the remote URL
/// when its download failed; the page only plays files the 16 MiB-capped download wrote.
#[must_use]
pub fn local_canvas(answer: Option<&str>) -> Option<Arc<str>> {
    answer
        .filter(|a| {
            Path::new(a)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
                && Path::new(a).is_file()
        })
        .map(Arc::from)
}

/// Starts the Canvas lookup of the Spotify track on screen and keeps its answer.
#[cfg(windows)]
pub struct CanvasCoordinator {
    host: Arc<SpotifyCanvasHost>,
    /// `NetworkPrivacy.Allows(Canvas)` with the Spotify lyrics on (the C# controller lives in the lyrics path).
    allowed: bool,
    /// The Media page is open (C# `IsSpotifyCanvasSurfaceVisible`): lookups only start then.
    visible: bool,
    /// Identity of the Spotify track on screen; empty when none can have a Canvas.
    track: String,
    title: String,
    artist: String,
    duration_ms: i64,
    job: Option<u64>,
    /// The lookup of this track finished (with or without a Canvas).
    done: bool,
    canvas: Option<Arc<str>>,
}

#[cfg(windows)]
impl CanvasCoordinator {
    /// A coordinator whose answers are pushed to the media event queue `session`.
    #[must_use]
    pub fn new(allowed: bool, session: i64) -> Self {
        let cache = crate::settings::settings_path()
            .and_then(|p| p.parent().map(|dir| dir.join("canvas_cache")))
            .map_or_else(String::new, |dir| dir.to_string_lossy().into_owned());
        Self {
            host: Arc::new(SpotifyCanvasHost::new(session, &cache)),
            allowed,
            visible: false,
            track: String::new(),
            title: String::new(),
            artist: String::new(),
            duration_ms: 0,
            job: None,
            done: false,
            canvas: None,
        }
    }

    /// The Canvas file of the track on screen.
    #[must_use]
    pub fn canvas(&self) -> Option<Arc<str>> {
        self.canvas.clone()
    }

    /// Privacy or lyrics settings changed (C# `UpdateSettings`): a change clears the cache and looks the track up again.
    pub fn configure(&mut self, allowed: bool) {
        if self.allowed == allowed {
            return;
        }
        self.allowed = allowed;
        self.host.clear_cache();
        self.restart();
    }

    /// The Media page opened or closed (C# `SetSurfaceVisibility`).
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.try_fetch();
    }

    /// The media on screen changed (C# `UpdateTrack`): a new Spotify track drops the old Canvas and starts a lookup.
    pub fn on_media(&mut self, snapshot: Option<&MediaSnapshot>, platform: MediaPlatform) {
        let s = snapshot.filter(|s| {
            platform == MediaPlatform::Spotify
                && !s.track.trim().is_empty()
                && !is_junk_title(&s.track, &s.artist)
        });
        let track = s.map_or_else(String::new, |s| build_track_identity(&s.track, &s.artist));
        if track == self.track {
            return;
        }
        self.track = track;
        if let Some(s) = s {
            self.title.clone_from(&s.track);
            self.artist.clone_from(&s.artist);
            self.duration_ms = s.duration_ticks / (TICKS_PER_SECOND / 1000);
        }
        self.restart();
    }

    fn restart(&mut self) {
        self.job = None;
        self.done = false;
        self.canvas = None;
        self.try_fetch();
    }

    /// C# `TryStartFetch`.
    fn try_fetch(&mut self) {
        if !self.allowed
            || !self.visible
            || self.done
            || self.job.is_some()
            || self.track.is_empty()
        {
            return;
        }
        let body = json!({
            "title": self.title,
            "artist": self.artist,
            "durationMs": self.duration_ms,
            "consentGranted": true,
            "featureEnabled": true,
        });
        let job = serde_json::to_vec(&body)
            .map_err(|e| e.to_string())
            .and_then(|bytes| self.host.fetch_async(&bytes).map_err(|e| format!("{e:?}")));
        match job {
            Ok(job) => self.job = Some(job),
            Err(e) => {
                self.done = true;
                log::error("CANVAS", &format!("lookup rejected: {e}"));
            }
        }
    }

    /// Applies a finished lookup; returns whether the event was a Canvas answer for the track on screen.
    pub fn on_event(&mut self, event: &MediaEvent) -> bool {
        let MediaEvent::CanvasCompleted {
            job_id, canvas_url, ..
        } = event
        else {
            return false;
        };
        if self.job != Some(*job_id) {
            return false;
        }
        self.job = None;
        self.done = true;
        self.canvas = local_canvas(canvas_url.as_deref());
        log::info(
            "CANVAS",
            if self.canvas.is_some() {
                "canvas ready"
            } else {
                "no canvas; keeping the blurred cover"
            },
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::local_canvas;

    #[test]
    fn only_downloaded_mp4_files_are_played() {
        let dir = std::env::temp_dir().join(format!("vn-canvas-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.mp4");
        std::fs::write(&file, b"x").unwrap();
        let path = file.to_string_lossy().into_owned();
        assert_eq!(local_canvas(Some(&path)).as_deref(), Some(path.as_str()));
        // the host's fallback when its download failed: never streamed
        assert!(local_canvas(Some("https://canvaz.scdn.co/upload/a.mp4")).is_none());
        // a missing file or another type
        assert!(local_canvas(Some(&dir.join("gone.mp4").to_string_lossy())).is_none());
        let other = dir.join("a.canvas");
        std::fs::write(&other, b"x").unwrap();
        assert!(local_canvas(Some(&other.to_string_lossy())).is_none());
        assert!(local_canvas(None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
