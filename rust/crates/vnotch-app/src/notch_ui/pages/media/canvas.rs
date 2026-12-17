//! The Spotify Canvas behind the lyrics column (C# `LyricsCanvasBackground` + `SpotifyCanvasPresenter`): the track's
//! short looping video, muted, cover-cropped over the right of the page and faded out by the border's radial opacity
//! mask, with the black brightness overlay over it.
//!
//! A worker thread decodes the downloaded `.mp4` with Media Foundation (`CanvasVideo`, RGB32 scaled near the box size)
//! and composes each frame into the box: cover crop, mask and brightness baked into one premultiplied bitmap. The loop
//! is the presenter's two-player swap: a second reader of the same file starts at the first frame `min(520 ms, 45 %)`
//! before the end, plays hidden for 150 ms, then fades over the ending one in 220 ms (`SineInOut`), and the two trade
//! places. The thread only runs while the page shows the lyrics; it stops when the notch folds or the page changes.

#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::Arc;
use std::time::Duration;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use super::art::mask_alpha;
use crate::easing::{Ease, Motion};
use crate::media_tint::{RadialMask, Rect};

/// `LyricsCanvasBackground.OpacityMask`: origin and centre `0.75, 0.6`, radii `0.55` and `0.6`.
pub(super) const CANVAS_MASK: RadialMask = RadialMask {
    center: (0.75, 0.6),
    radius: (0.55, 0.6),
    stops: [(0.0, 0xEE), (0.35, 0xAA), (0.7, 0x44), (0.98, 0x00)],
};

/// The pre-roll starts this long before the end of the clip, or 45 % of it for short clips (`OnLoopTimerTick`).
const PREROLL_LEAD_MS: f64 = 520.0;
const PREROLL_SHARE: f64 = 0.45;
/// Clips this short or shorter loop by seeking instead (`duration > 600 ms`).
const MIN_CROSSFADE_CLIP_MS: f64 = 600.0;
/// The incoming player decodes hidden this long before it fades in (`_crossfadeTimer`, 150 ms), then fades 220 ms.
const CROSSFADE_DELAY_MS: f64 = 150.0;
const CROSSFADE_MS: f64 = 220.0;
/// `FadeInBackgroundIfReady`: 520 ms `CubicOut`; `Hide`: 240 ms `QuadIn`.
const FADE_IN: (f64, Ease) = (520.0, Ease::CubicOut);
const FADE_OUT: (f64, Ease) = (240.0, Ease::QuadIn);
/// The blurred cover under it: out 480 ms `CubicInOut` (`HideBlurFallback`), back 350 ms `ExpOut(4)`.
const BLUR_OUT: (f64, Ease) = (480.0, Ease::CubicInOut);
const BLUR_IN: (f64, Ease) = (350.0, Ease::ExpOut(4.0));
/// How often the page looks for a new frame while the video runs (clips are 24 to 30 fps).
pub(super) const TICK: Duration = Duration::from_millis(20);

/// The video's box: the lyrics blur's box (margins `-30,-20,-20,-30` on the right column) widened 30 DIPs to the left
/// (`LyricsCanvasBackground` margins `-60,-20,-20,-30`).
#[must_use]
pub(super) fn canvas_box(lyrics: Rect) -> Rect {
    Rect {
        x: lyrics.x - 30.0,
        y: lyrics.y,
        width: lyrics.width + 30.0,
        height: lyrics.height,
    }
}

/// Whether the standby player should start, at `pos_ms` into a clip `dur_ms` long.
#[must_use]
pub(super) fn preroll_due(pos_ms: f64, dur_ms: f64) -> bool {
    dur_ms > MIN_CROSSFADE_CLIP_MS && pos_ms >= dur_ms - PREROLL_LEAD_MS.min(dur_ms * PREROLL_SHARE)
}

/// Opacity of the incoming player `elapsed_ms` after it started; `1` ends the swap.
#[must_use]
pub(super) fn crossfade_mix(elapsed_ms: f64) -> f64 {
    if elapsed_ms < CROSSFADE_DELAY_MS {
        return 0.0;
    }
    Ease::SineInOut.apply(((elapsed_ms - CROSSFADE_DELAY_MS) / CROSSFADE_MS).min(1.0))
}

/// Long side to decode at so the frame covers a `w` × `h` box at about one pixel per pixel: a 9:16 clip is then as
/// wide as the box, a 16:9 one as tall.
#[must_use]
fn decode_side((w, h): (u32, u32)) -> u32 {
    (w.max(h).saturating_mul(16) / 9).clamp(64, 1280)
}

/// Source index of each output pixel along one axis when `src` is scaled by `scale` and centred on `out`.
#[must_use]
fn cover_axis(out: u32, src: u32, scale: f64) -> Vec<u32> {
    let offset = (f64::from(src) - f64::from(out) / scale) / 2.0;
    (0..out)
        .map(|i| {
            let s = offset + (f64::from(i) + 0.5) / scale;
            (s.max(0.0) as u32).min(src.saturating_sub(1))
        })
        .collect()
}

/// Composes decoded BGRA frames into the box: cover crop, the radial mask and the brightness overlay, premultiplied.
struct Composer {
    size: (u32, u32),
    src: (u32, u32),
    map_x: Vec<u32>,
    map_y: Vec<u32>,
    /// Per pixel: the mask's alpha byte and the colour gain (`mask × brightness`, in 1/256).
    alpha: Vec<u8>,
    gain: Vec<u16>,
}

impl Composer {
    fn new(size: (u32, u32), src: (u32, u32), brightness: f64) -> Self {
        let (w, h) = size;
        let scale =
            (f64::from(w) / f64::from(src.0.max(1))).max(f64::from(h) / f64::from(src.1.max(1)));
        let (cx, cy) = (
            CANVAS_MASK.center.0 * f64::from(w),
            CANVAS_MASK.center.1 * f64::from(h),
        );
        let (rx, ry) = (
            (CANVAS_MASK.radius.0 * f64::from(w)).max(1e-6),
            (CANVAS_MASK.radius.1 * f64::from(h)).max(1e-6),
        );
        let bright = brightness.clamp(0.2, 1.0);
        let n = (w * h) as usize;
        let (mut alpha, mut gain) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for y in 0..h {
            for x in 0..w {
                let dx = (f64::from(x) + 0.5 - cx) / rx;
                let dy = (f64::from(y) + 0.5 - cy) / ry;
                let m = mask_alpha(&CANVAS_MASK, (dx * dx + dy * dy).sqrt());
                alpha.push((m * 255.0).round() as u8);
                gain.push((m * bright * 256.0).round() as u16);
            }
        }
        Self {
            size,
            src,
            map_x: cover_axis(w, src.0, scale),
            map_y: cover_axis(h, src.1, scale),
            alpha,
            gain,
        }
    }

    /// `a`, or `a` blended toward `b` by `mix` (the incoming player over the outgoing one), as the box's bitmap.
    fn compose(&self, a: &[u8], b: Option<(&[u8], f64)>) -> SharedPixelBuffer<Rgba8Pixel> {
        let (w, h) = self.size;
        let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
        let stride = self.src.0 as usize * 4;
        let (b, m) = match b {
            Some((b, mix)) if b.len() == a.len() => (b, (mix.clamp(0.0, 1.0) * 256.0) as u32),
            _ => (a, 0),
        };
        let pixels = out.make_mut_slice();
        for (y, &sy) in self.map_y.iter().enumerate() {
            let row = sy as usize * stride;
            for (x, &sx) in self.map_x.iter().enumerate() {
                let i = y * w as usize + x;
                let s = row + sx as usize * 4;
                let (Some(pa), Some(pb)) = (a.get(s..s + 3), b.get(s..s + 3)) else {
                    continue;
                };
                let alpha = self.alpha[i];
                let g = u32::from(self.gain[i]);
                // BGRA in, premultiplied RGBA out; `rgb <= alpha` holds up to rounding, which the min keeps.
                let ch = |k: usize| {
                    let v = (u32::from(pa[k]) * (256 - m) + u32::from(pb[k]) * m) >> 8;
                    ((v * g) >> 8).min(u32::from(alpha)) as u8
                };
                pixels[i] = Rgba8Pixel {
                    r: ch(2),
                    g: ch(1),
                    b: ch(0),
                    a: alpha,
                };
            }
        }
        out
    }
}

#[cfg(windows)]
mod player {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use super::super::canvas_video::{CanvasFrame, CanvasVideo};
    use slint::{Rgba8Pixel, SharedPixelBuffer};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

    use super::{Composer, crossfade_mix, decode_side, preroll_due};
    use crate::log;

    const TICKS_PER_MS: f64 = 10_000.0;
    /// Longest sleep between frames (a 25 fps frame), and the step while two players blend.
    const MAX_WAIT: Duration = Duration::from_millis(40);
    const BLEND_STEP: Duration = Duration::from_millis(16);

    /// What the decoder thread and the page share.
    #[derive(Default)]
    struct Shared {
        stop: AtomicBool,
        playing: AtomicBool,
        failed: AtomicBool,
        frame: Mutex<Option<SharedPixelBuffer<Rgba8Pixel>>>,
    }

    /// A running decoder thread for one file and box.
    pub(in super::super) struct Player {
        shared: Arc<Shared>,
        thread: JoinHandle<()>,
    }

    impl Player {
        pub(in super::super) fn start(
            path: Arc<str>,
            size: (u32, u32),
            brightness: f64,
            playing: bool,
        ) -> Option<Self> {
            let shared = Arc::new(Shared::default());
            shared.playing.store(playing, Ordering::Relaxed);
            let worker = Arc::clone(&shared);
            let thread = thread::Builder::new()
                .name("vn-canvas".to_owned())
                .spawn(move || {
                    if let Err(e) = run(&path, size, brightness, &worker) {
                        log::error("CANVAS", &format!("video failed: HRESULT {e:#010x}"));
                        worker.failed.store(true, Ordering::Relaxed);
                    }
                })
                .map_err(|e| log::error("CANVAS", &format!("decoder thread failed: {e}")))
                .ok()?;
            Some(Self { shared, thread })
        }

        /// Spotify paused or played (`SetPlaybackState`): a paused video keeps its frame.
        pub(in super::super) fn set_playing(&self, playing: bool) {
            if self.shared.playing.swap(playing, Ordering::Relaxed) != playing {
                self.thread.thread().unpark();
            }
        }

        pub(in super::super) fn take_frame(&self) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
            self.shared.frame.lock().ok()?.take()
        }

        pub(in super::super) fn failed(&self) -> bool {
            self.shared.failed.load(Ordering::Relaxed)
        }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            // The thread notices within one read; it is not joined so the UI never waits on a decode.
            self.shared.stop.store(true, Ordering::Relaxed);
            self.thread.thread().unpark();
        }
    }

    /// COM for this thread's Media Foundation reader.
    struct Com(bool);

    impl Com {
        fn init() -> Self {
            // SAFETY: plain per-thread COM initialization, balanced in `drop` when it succeeded.
            Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: balances the successful `CoInitializeEx` of this thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// One reader of the clip and its clock (C# one `MediaElement`).
    pub(in super::super) struct Source {
        video: CanvasVideo,
        shown: Option<CanvasFrame>,
        next: Option<CanvasFrame>,
        origin: Instant,
        ended: bool,
    }

    impl Source {
        pub(in super::super) fn open(path: &str, size: (u32, u32)) -> Result<Self, i32> {
            Ok(Self {
                video: CanvasVideo::open(path, decode_side(size))?,
                shown: None,
                next: None,
                origin: Instant::now(),
                ended: false,
            })
        }

        /// Plays from the first frame, starting now.
        fn restart(&mut self, now: Instant) -> Result<(), i32> {
            self.video.rewind()?;
            self.origin = now;
            self.next = None;
            self.ended = false;
            Ok(())
        }

        fn pos_ms(&self, now: Instant) -> f64 {
            now.saturating_duration_since(self.origin).as_secs_f64() * 1000.0
        }

        /// Shows the newest frame due at `now`; returns whether the shown frame changed and when the next one is due.
        fn advance(&mut self, now: Instant) -> Result<(bool, Option<Duration>), i32> {
            let pos = self.pos_ms(now) * TICKS_PER_MS;
            let mut changed = false;
            loop {
                if self.next.is_none() && !self.ended {
                    self.next = self.video.next_frame()?;
                    self.ended = self.next.is_none();
                }
                match &self.next {
                    Some(f) if f.time as f64 <= pos => {
                        self.shown = self.next.take();
                        changed = true;
                    }
                    _ => break,
                }
            }
            let due = self.next.as_ref().map(|f| {
                Duration::from_secs_f64(((f.time as f64 - pos) / TICKS_PER_MS / 1000.0).max(0.0))
            });
            Ok((changed, due))
        }

        /// The first frame at or after `at_ms`, read as fast as it decodes (the snapshot still).
        pub(in super::super) fn frame_at(
            &mut self,
            at_ms: f64,
        ) -> Result<Option<CanvasFrame>, i32> {
            let mut last = None;
            while let Some(f) = self.video.next_frame()? {
                let done = f.time as f64 >= at_ms * TICKS_PER_MS;
                last = Some(f);
                if done {
                    break;
                }
            }
            Ok(last)
        }

        pub(in super::super) fn duration_ms(&self) -> Option<f64> {
            self.video.duration().map(|t| t as f64 / TICKS_PER_MS)
        }

        pub(in super::super) fn rewind(&mut self) -> Result<(), i32> {
            self.video.rewind()
        }
    }

    pub(in super::super) fn com() -> impl Drop {
        Com::init()
    }

    fn run(path: &str, size: (u32, u32), brightness: f64, shared: &Shared) -> Result<(), i32> {
        let _com = Com::init();
        let mut active = Source::open(path, size)?;
        // The standby player, opened up front like `SetSource` cues `VideoAlt`; without it the loop seeks.
        let mut standby = Source::open(path, size).ok();
        let duration = active.duration_ms();
        let mut incoming: Option<Source> = None;
        let mut composer: Option<Composer> = None;
        let mut paused_at: Option<Instant> = None;
        let mut last_mix = 0.0;
        while !shared.stop.load(Ordering::Relaxed) {
            if !shared.playing.load(Ordering::Relaxed) && active.shown.is_some() {
                paused_at.get_or_insert_with(Instant::now);
                thread::park();
                continue;
            }
            let now = Instant::now();
            if let Some(at) = paused_at.take() {
                let gap = now - at;
                active.origin += gap;
                if let Some(b) = incoming.as_mut() {
                    b.origin += gap;
                }
            }
            let (mut changed, mut wait) = active.advance(now)?;
            if incoming.is_none() {
                let tail = duration.is_some_and(|d| preroll_due(active.pos_ms(now), d));
                let ended = active.ended && active.next.is_none();
                if tail || ended {
                    match standby.take() {
                        Some(mut s) => {
                            s.restart(now)?;
                            incoming = Some(s);
                        }
                        // `FallbackSeekToZero`.
                        None => {
                            if ended {
                                active.restart(now)?;
                            }
                        }
                    }
                }
            }
            let mut mix = 0.0;
            if let Some(b) = incoming.as_mut() {
                let (b_changed, b_wait) = b.advance(now)?;
                mix = crossfade_mix(b.pos_ms(now));
                changed |= b_changed || mix != last_mix;
                wait = Some(
                    wait.map_or(BLEND_STEP, |w| w.min(BLEND_STEP))
                        .min(b_wait.unwrap_or(BLEND_STEP)),
                );
                if mix >= 1.0 {
                    // The incoming player covers the outgoing one: they trade roles and the old one is cued.
                    if let Some(next) = incoming.take() {
                        let mut old = std::mem::replace(&mut active, next);
                        old.rewind()?;
                        old.next = None;
                        old.shown = None;
                        old.ended = false;
                        standby = Some(old);
                    }
                    mix = 0.0;
                }
            }
            last_mix = mix;
            if changed && let Some(a) = active.shown.as_ref() {
                let c = composer
                    .get_or_insert_with(|| Composer::new(size, (a.width, a.height), brightness));
                let b = incoming
                    .as_ref()
                    .and_then(|s| s.shown.as_ref())
                    .filter(|_| mix > 0.0)
                    .map(|f| (f.bgra.as_slice(), mix));
                let buffer = c.compose(&a.bgra, b);
                if let Ok(mut slot) = shared.frame.lock() {
                    *slot = Some(buffer);
                }
            }
            thread::park_timeout(wait.unwrap_or(MAX_WAIT).min(MAX_WAIT));
        }
        Ok(())
    }
}

#[cfg(windows)]
use player::Player;

/// One composed frame of `path` for the offscreen snapshot: the frame about one second in, at full opacity.
#[cfg(windows)]
fn still(path: &str, size: (u32, u32), brightness: f64) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let _com = player::com();
    let mut source = player::Source::open(path, size).ok()?;
    let frame = source.frame_at(1000.0).ok()??;
    Some(Composer::new(size, (frame.width, frame.height), brightness).compose(&frame.bgra, None))
}

/// What the page shows of the Canvas this tick.
pub(super) struct CanvasView {
    /// A new bitmap to show, if one arrived.
    pub(super) image: Option<Image>,
    /// The bitmap is gone: the page drops it.
    pub(super) clear: bool,
    /// Opacity of the video's box.
    pub(super) alpha: f32,
    /// Multiplier of the blurred cover under it (the blur fallback).
    pub(super) blur: f32,
    /// A fade still moves.
    pub(super) busy: bool,
    /// The video runs: new frames keep coming.
    pub(super) running: bool,
}

/// The video wanted on screen: file, box in physical pixels, brightness (`SpotifyCanvasBrightness`).
pub(super) type Want = (Arc<str>, (u32, u32), f64);

/// The page side of the Canvas (C# presenter state): its player, fades and the file that failed.
pub(super) struct Canvas {
    #[cfg(windows)]
    player: Option<Player>,
    key: Option<(Arc<str>, (u32, u32), u64)>,
    alpha: Motion,
    blur: Motion,
    has_frame: bool,
    failed: Option<Arc<str>>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            player: None,
            key: None,
            alpha: Motion::at(0.0),
            blur: Motion::at(1.0),
            has_frame: false,
            failed: None,
        }
    }
}

impl Canvas {
    /// The surface stopped showing (`SetSurfaceVisibility(false)` → `Hide(restoreFallback: false)`): the decoder
    /// stops and the box is cleared at once.
    pub(super) fn hide(&mut self) {
        #[cfg(windows)]
        {
            self.player = None;
        }
        self.key = None;
        self.has_frame = false;
        self.alpha = Motion::at(0.0);
        self.blur = Motion::at(1.0);
    }

    /// Follows the wanted video and the playback state; `still` decodes one frame synchronously (snapshot tool).
    pub(super) fn sync(
        &mut self,
        want: Option<Want>,
        playing: bool,
        still: bool,
        now: f64,
    ) -> CanvasView {
        let want = want.filter(|w| self.failed.as_ref() != Some(&w.0));
        let key = want
            .as_ref()
            .map(|(p, s, b)| (Arc::clone(p), *s, b.to_bits()));
        let mut image = None;
        if key != self.key {
            let same_file = matches!((&key, &self.key), (Some(a), Some(b)) if a.0 == b.0);
            #[cfg(windows)]
            {
                self.player = None;
            }
            match &want {
                None => self.fade_out(now),
                Some(_) if !same_file => {
                    // `SetSource`: a new clip starts from a hidden box.
                    self.alpha = Motion::at(0.0);
                    self.has_frame = false;
                }
                Some(_) => {}
            }
            #[cfg(windows)]
            {
                if let Some((path, size, brightness)) = &want {
                    if still {
                        if let Some(buffer) = self::still(path, *size, *brightness) {
                            image = Some(Image::from_rgba8_premultiplied(buffer));
                            self.has_frame = true;
                            self.alpha = Motion::at(1.0);
                            self.blur = Motion::at(0.0);
                        }
                    } else {
                        self.player = Player::start(Arc::clone(path), *size, *brightness, playing);
                    }
                }
            }
            self.key = key;
        }
        #[cfg(windows)]
        {
            let mut failed = false;
            if let Some(player) = &self.player {
                player.set_playing(playing);
                if let Some(buffer) = player.take_frame() {
                    image = Some(Image::from_rgba8_premultiplied(buffer));
                    if !self.has_frame {
                        self.has_frame = true;
                        self.alpha.retarget(now, 1.0, FADE_IN);
                        self.blur.retarget(now, 0.0, BLUR_OUT);
                    }
                }
                failed = player.failed();
            }
            if failed {
                // `MediaFailed`: the lookup counts as done without a Canvas and the blurred cover returns.
                self.failed = want.as_ref().map(|w| Arc::clone(&w.0));
                self.player = None;
                // The next tick wants nothing: a stale key would run `fade_out` again and cut this fade.
                self.key = None;
                self.fade_out(now);
            }
        }
        let _ = (playing, still);
        let alpha = self.alpha.value(now) as f32;
        let fading = !self.alpha.done(now) || !self.blur.done(now);
        #[cfg(windows)]
        let running = self.player.is_some() && playing;
        #[cfg(not(windows))]
        let running = false;
        let clear = !self.has_frame && alpha <= 0.0 && self.alpha.done(now);
        CanvasView {
            image,
            clear,
            alpha,
            blur: self.blur.value(now) as f32,
            busy: fading,
            running,
        }
    }

    /// `Hide(clearSource: true)` with a frame on screen: 240 ms out, the blurred cover back.
    fn fade_out(&mut self, now: f64) {
        if self.has_frame {
            self.alpha.retarget(now, 0.0, FADE_OUT);
            self.blur.retarget(now, 1.0, BLUR_IN);
        } else {
            self.alpha = Motion::at(0.0);
            self.blur = Motion::at(1.0);
        }
        self.has_frame = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preroll_starts_520_ms_before_the_end_or_45_percent_of_short_clips() {
        assert!(!preroll_due(7_400.0, 8_000.0));
        assert!(preroll_due(7_480.0, 8_000.0));
        // 1 s clip: lead is 450 ms
        assert!(!preroll_due(540.0, 1_000.0));
        assert!(preroll_due(550.0, 1_000.0));
        // 600 ms and shorter seek instead
        assert!(!preroll_due(599.0, 600.0));
    }

    #[test]
    fn crossfade_waits_150_ms_then_fades_220_ms() {
        assert_eq!(crossfade_mix(0.0), 0.0);
        assert_eq!(crossfade_mix(149.0), 0.0);
        assert!((crossfade_mix(260.0) - 0.5).abs() < 1e-9);
        assert_eq!(crossfade_mix(370.0), 1.0);
        assert_eq!(crossfade_mix(1_000.0), 1.0);
    }

    #[test]
    fn cover_crop_keeps_the_centre_of_a_tall_clip() {
        // 90x160 clip into a 90x90 box: scale 1, the middle 90 rows.
        let rows = cover_axis(90, 160, 1.0);
        assert_eq!(rows.first(), Some(&35));
        assert_eq!(rows.last(), Some(&124));
        // upscaled 2x: each source column twice, centred
        let cols = cover_axis(4, 4, 2.0);
        assert_eq!(cols, vec![1, 1, 2, 2]);
    }

    #[test]
    fn composed_frame_is_masked_dimmed_and_premultiplied() {
        // 4x2 white clip, 8x4 box: the mask centre (0.75, 0.6) is the brightest pixel, the far left fades out.
        let src = vec![255_u8; 4 * 2 * 4];
        let c = Composer::new((8, 4), (4, 2), 0.7);
        let out = c.compose(&src, None);
        let px = out.as_slice();
        let centre = px[2 * 8 + 6];
        assert_eq!(centre.a, c.alpha[2 * 8 + 6]);
        assert!(centre.a > 200 && centre.r <= centre.a);
        // brightness 0.7: the overlay takes 30 % of the colour
        assert!((f64::from(centre.r) - f64::from(centre.a) * 0.7).abs() <= 2.0);
        assert!(px[0].a < centre.a / 2);
        // a crossfade halfway between black and white
        let black = vec![0_u8; src.len()];
        let mid = c.compose(&black, Some((&src, 0.5))).as_slice()[2 * 8 + 6];
        assert!((i32::from(mid.r) - i32::from(centre.r) / 2).abs() <= 2);
    }

    #[test]
    fn decode_side_covers_both_orientations() {
        // 9:16 decoded 256 wide covers a 256x200 box; capped for huge boxes
        assert_eq!(decode_side((256, 200)), 455);
        assert_eq!(decode_side((2000, 10)), 1280);
    }

    #[test]
    fn canvas_box_is_30_dip_wider_on_the_left() {
        let r = canvas_box(Rect {
            x: 300.0,
            y: -18.0,
            width: 200.0,
            height: 187.0,
        });
        assert!(
            (r.x - 270.0).abs() < 1e-9
                && (r.width - 230.0).abs() < 1e-9
                && (r.y + 18.0).abs() < 1e-9
        );
    }
}

/// Decodes a real clip through the Media Foundation path and writes composed frames as PNGs:
/// `VNOTCH_CANVAS_SAMPLE=<mp4> VNOTCH_CANVAS_OUT=<dir> vnotch.exe-test canvas_smoke --ignored`.
#[cfg(all(test, windows))]
mod smoke {
    use super::*;

    fn save(buffer: &SharedPixelBuffer<Rgba8Pixel>, path: &std::path::Path) {
        // Premultiplied over the notch's black: the colour bytes are the picture.
        let rgb: Vec<u8> = buffer
            .as_slice()
            .iter()
            .flat_map(|p| [p.r, p.g, p.b])
            .collect();
        image::save_buffer(
            path,
            &rgb,
            buffer.width(),
            buffer.height(),
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    }

    #[test]
    #[ignore = "needs a sample clip: VNOTCH_CANVAS_SAMPLE and VNOTCH_CANVAS_OUT"]
    fn canvas_smoke() {
        let path = std::env::var("VNOTCH_CANVAS_SAMPLE").unwrap();
        let out = std::path::PathBuf::from(std::env::var("VNOTCH_CANVAS_OUT").unwrap());
        let size = (345, 281);
        let _com = player::com();
        let mut a = player::Source::open(&path, size).unwrap();
        let dur = a.duration_ms().unwrap();
        let first = a.frame_at(0.0).unwrap().unwrap();
        let mut frames = 1;
        let mut last = None;
        // `frame_at(0.0)` is the next frame: read the clip to its end.
        while let Some(f) = a.frame_at(0.0).unwrap() {
            frames += 1;
            last = Some(f);
        }
        let last = last.unwrap();
        a.rewind().unwrap();
        let again = a.frame_at(0.0).unwrap().unwrap();
        assert_eq!(again.time, first.time, "rewind starts the clip again");
        let c = Composer::new(size, (first.width, first.height), 0.7);
        save(&c.compose(&first.bgra, None), &out.join("canvas-first.png"));
        save(&c.compose(&last.bgra, None), &out.join("canvas-last.png"));
        save(
            &c.compose(&last.bgra, Some((&first.bgra, 0.5))),
            &out.join("canvas-crossfade.png"),
        );
        let s = still(&path, size, 0.7).unwrap();
        save(&s, &out.join("canvas-still.png"));
        println!(
            "decoded {}x{} duration {dur:.0} ms, read {frames} reads, last frame at {} ms",
            first.width,
            first.height,
            last.time / 10_000
        );
    }
}
