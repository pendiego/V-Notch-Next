//! The Liquid Glass backdrop: the desktop under the notch, blurred and bent at the rim, drawn by the Slint glass
//! layer inside the notch shape. The CPU path of C# `LiquidGlassController` (`ProcessCpuFrame`): capture the
//! notch rectangle plus a sampling margin, three Gaussian box-blur passes, the refraction map, the gather with
//! saturation and brightness, then the frame goes to `NotchBridge.glass-backdrop`.
//!
//! The capture leaves the notch out without hiding it from screenshots (C#: "only Ghost mode may hide windows"):
//! the Magnification API with the notch in its exclusion list, or, when that API fails, the wallpaper-and-windows
//! composite of `backdrop_composite`. The worker sleeps while the skin is off or the notch is hidden, and drops
//! to a slow probe while the pixels behind the notch do not change.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use vnotch_core::glass::{
    CaptureRect, GlassMapParams, HorizontalBlurRegion, RefractGatherConfig, RefractionLutParams,
    SamplingMarginParams, VerticalBlurRegion, box_blur_horizontal, box_blur_horizontal_parallel,
    build_refraction_lut, build_refraction_rows_parallel, clamp_capture_origin, compute_rim_width,
    compute_sampling_margin, downsample_2x, gaussian_box_radii,
};
use vnotch_core::settings::model::{LiquidGlassConfig, NotchSettings};
use vnotch_rust::simd::glass::{
    box_blur_vertical_fast, box_blur_vertical_parallel_fast, refract_gather_fast,
    refract_gather_parallel_fast,
};
use vnotch_rust::sys::m12::backdrop_composite::composite_frame;
use vnotch_rust::sys::m12::magcap::{MagnifierSource, virtual_screen_bounds};

use crate::log;
use crate::slint_ui::generated::{NotchBridge, NotchWindow};

/// Whether the glass layer shows a captured backdrop (the body fill then steps aside, `glass::look`).
static LIVE: AtomicBool = AtomicBool::new(false);

/// Whether the glass layer shows a captured backdrop.
pub(crate) fn is_live() -> bool {
    LIVE.load(Ordering::Relaxed)
}

/// Refraction LUT length (C# `RefractionLutSize`).
const LUT_LEN: usize = 512;
/// Box passes that approximate the Gaussian blur (C# `GaussianBoxRadii(sigma, 3)`).
const BLUR_PASSES: usize = 3;
/// Blur (Gaussian sigma in physical pixels) from which the frame is processed at half resolution and Slint scales
/// it back up: the blur already removes the detail a 2x2 average drops, and blur, gather and upload cost a quarter.
const HALF_RES_MIN_SIGMA: f64 = 2.0;
/// Frame rate cap of the CPU path while the notch moves.
const MAX_FPS: i32 = 30;
/// Frame rate cap while only the content behind a resting notch changes (a video, a page scrolling): a frosted
/// backdrop does not need more, and it keeps a busy desktop from costing a full frame loop.
const STATIC_FPS: i32 = 12;
/// How long after a geometry change the notch counts as moving.
const MOVING_FOR: Duration = Duration::from_millis(500);
/// Every n-th pixel on both axes goes into the change probe.
const PROBE_STEP: usize = 4;
/// Mean change per channel (0-255) below which a capture counts as unchanged: a blinking caret, a clock digit or
/// the last steps of a slow fade do not cost a frame.
const MIN_CHANGE: f64 = 0.75;
/// Probe interval once the backdrop stopped changing.
const IDLE_PROBE: Duration = Duration::from_millis(200);
/// Unchanged frames before the probe slows down.
const IDLE_AFTER: u32 = 3;
/// Failed captures in a row before the layer gives up and the smoked body returns.
const FAILS_TO_DROP: u32 = 30;
/// Wait before the Magnification API is tried again after it failed.
const MAG_RETRY: Duration = Duration::from_secs(10);
/// Missed Magnification frames in a row before the composite takes over (C# `_magFailStreak >= 60`).
const MAG_MISSES_TO_DROP: u32 = 60;

/// The optical settings the frame depends on, from [`LiquidGlassConfig`].
#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Optics {
    blur: f64,
    refraction: f64,
    edge_bend: f64,
    chroma: f64,
    distortion: f64,
    z_radius: f64,
    saturation: f64,
    brightness: f64,
    bevel_mode: i32,
    target_fps: i32,
    curve: [f64; 5],
}

impl Optics {
    fn from_config(g: &LiquidGlassConfig) -> Self {
        Self {
            blur: g.blur_amount,
            refraction: g.refraction,
            edge_bend: g.edge_bend,
            chroma: g.chromatic_aberration,
            distortion: g.distortion,
            z_radius: g.z_radius,
            saturation: g.saturation,
            brightness: g.brightness,
            bevel_mode: g.bevel_mode,
            target_fps: g.target_fps,
            curve: [
                g.f_power,
                g.refraction_a,
                g.refraction_b,
                g.refraction_c,
                g.refraction_d,
            ],
        }
    }

    /// C# `ScaleRefractionB`.
    fn scaled_b(&self) -> f64 {
        let r = self.refraction;
        self.curve[2]
            * if r > 1e-4 {
                0.15 + 1.15 * r.clamp(0.0, 3.0)
            } else {
                0.0
            }
    }

    /// C# `ScaleRefractionD`.
    fn scaled_d(&self) -> f64 {
        let z = if self.z_radius.is_finite() {
            self.z_radius
        } else {
            0.25
        };
        (self.curve[4] * (0.25 / z.clamp(0.04, 1.0))).clamp(1.2, 24.0)
    }

    /// C# `BlurAmountToSigma`: fine control near zero, 28 px of frost at the top, scaled by DPI.
    fn sigma(&self, scale: f64) -> f64 {
        let a = if self.blur.is_finite() {
            self.blur.clamp(0.0, 1.0)
        } else {
            0.0
        };
        28.0 * a * a * scale.clamp(0.5, 4.0)
    }
}

/// What the notch shows and where, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Target {
    /// The skin is selected and the notch is on screen.
    pub active: bool,
    /// The notch body on the screen: left, top, width, height in physical pixels.
    pub rect: (i32, i32, i32, i32),
    /// Corner radii in DIPs: top (0 when the notch hangs from the screen edge) and bottom.
    pub radii: (f64, f64),
    /// Monitor DPI scale.
    pub scale: f64,
    /// The notch window, left out of the capture.
    pub hwnd: isize,
    optics: Optics,
}

impl Target {
    /// The target of the notch drawn at `rect` (physical pixels) with `radii` (DIPs) for `cfg`.
    pub(crate) fn new(
        cfg: &NotchSettings,
        on_screen: bool,
        rect: (i32, i32, i32, i32),
        radii: (f64, f64),
        scale: f64,
        hwnd: isize,
    ) -> Self {
        Self {
            active: on_screen && hwnd != 0 && crate::glass::is_glass_style(&cfg.notch_style),
            rect,
            radii,
            scale,
            hwnd,
            optics: Optics::from_config(&cfg.liquid_glass),
        }
    }
}

struct Shared {
    /// The latest target and its revision.
    target: Mutex<(Target, u64)>,
    wake: Condvar,
    /// A frame is on its way to the Slint thread; the next one waits.
    posting: AtomicBool,
}

/// The backdrop worker of the notch window. Owned by the Slint thread; the worker thread starts on first use.
pub(crate) struct Backdrop {
    shared: Arc<Shared>,
    ui: slint::Weak<NotchWindow>,
    started: AtomicBool,
}

impl Backdrop {
    /// A backdrop that posts its frames to `ui`.
    pub(crate) fn new(ui: slint::Weak<NotchWindow>) -> Self {
        Self {
            shared: Arc::new(Shared {
                target: Mutex::new((Target::default(), 0)),
                wake: Condvar::new(),
                posting: AtomicBool::new(false),
            }),
            ui,
            started: AtomicBool::new(false),
        }
    }

    /// Hands the worker the notch as drawn now; wakes it when anything changed.
    pub(crate) fn update(&self, t: Target) {
        {
            let mut cur = self
                .shared
                .target
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if cur.0 == t {
                return;
            }
            cur.0 = t;
            cur.1 += 1;
        }
        self.shared.wake.notify_one();
        if t.active && !self.started.swap(true, Ordering::AcqRel) {
            let shared = Arc::clone(&self.shared);
            let ui = self.ui.clone();
            let spawned = std::thread::Builder::new()
                .name("VNotchGlass".into())
                .spawn(move || Worker::new(shared, ui).run());
            if spawned.is_err() {
                log::error("GLASS", "backdrop thread failed to start");
            }
        }
    }

    /// Stops capturing: the notch is hidden or closed.
    pub(crate) fn pause(&self) {
        let t = {
            let cur = self
                .shared
                .target
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Target {
                active: false,
                ..cur.0
            }
        };
        self.update(t);
    }
}

/// Where the last frame came from, logged when it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Magnifier,
    Composite,
}

/// Per-frame pipeline stages, timed with `VNOTCH_GLASS_STATS`.
const STAGES: [&str; 7] = [
    "capture", "probe", "halve", "blur", "map", "gather", "convert",
];

/// Where the notch samples the desktop for one frame, in physical pixels.
#[derive(Clone, Copy, Debug)]
struct Geom {
    out_w: i32,
    out_h: i32,
    margin: i32,
    src_x: i32,
    src_y: i32,
    src_w: i32,
    src_h: i32,
    shift: (i32, i32),
    /// Blur, refraction and the posted frame run at half resolution ([`HALF_RES_MIN_SIGMA`]).
    half: bool,
}

impl Geom {
    /// The capture rectangle of `t`: the notch plus the sampling margin, clamped to the virtual desktop.
    fn of(t: &Target, vs: (i32, i32, i32, i32)) -> Option<Self> {
        let (x, y, out_w, out_h) = t.rect;
        if out_w < 2 || out_h < 2 {
            return None;
        }
        let o = &t.optics;
        let half = o.sigma(t.scale) >= HALF_RES_MIN_SIGMA;
        let min_half = f64::from(out_w.min(out_h)) * 0.5;
        let rim = compute_rim_width(o.z_radius, t.scale, min_half);
        let margin = compute_sampling_margin(SamplingMarginParams {
            rim_width: rim,
            refraction: o.refraction,
            chroma: o.chroma,
            distortion: o.distortion,
            bevel_mode: o.bevel_mode,
            edge_bend: o.edge_bend,
        });
        // An even margin keeps the halved notch on whole halved source pixels.
        let margin = if half { margin + (margin & 1) } else { margin };
        let (src_w, src_h) = (out_w + margin * 2, out_h + margin * 2);
        let (req_x, req_y) = (x - margin, y - margin);
        let src_x = clamp_capture_origin(req_x, src_w, vs.0, vs.2);
        let src_y = clamp_capture_origin(req_y, src_h, vs.1, vs.3);
        Some(Self {
            out_w,
            out_h,
            margin,
            src_x,
            src_y,
            src_w,
            src_h,
            shift: (src_x - req_x, src_y - req_y),
            half,
        })
    }
}

struct Worker {
    shared: Arc<Shared>,
    ui: slint::Weak<NotchWindow>,
    mag: Option<Arc<MagnifierSource>>,
    mag_hwnd: isize,
    mag_failed_at: Option<Instant>,
    mag_misses: u32,
    source: Option<Source>,
    publication: u64,
    src: Vec<u8>,
    scratch: Vec<u8>,
    /// The capture at half resolution ([`Geom::half`]).
    small: Vec<u8>,
    composite: Vec<u32>,
    out: Vec<u8>,
    lut: Vec<f64>,
    map: Vec<i32>,
    map_key: Option<GlassMapParams>,
    /// Probe of the last processed capture and the target revision it was taken for.
    sample: Vec<u8>,
    sample_rev: Option<u64>,
    probe: Vec<u8>,
    fails: u32,
    /// The last frame as RGBA for Slint.
    frame_buf: SharedPixelBuffer<Rgba8Pixel>,
    /// The frame before, reused by the next conversion.
    spare: SharedPixelBuffer<Rgba8Pixel>,
    /// Time spent in each of [`STAGES`] since the last stats line.
    stage: [Duration; STAGES.len()],
    /// `VNOTCH_GLASS_DUMP=<png>`: the raw capture taken 3 s after start, to check the notch is left out.
    dump: Option<(std::path::PathBuf, Instant)>,
}

impl Worker {
    fn new(shared: Arc<Shared>, ui: slint::Weak<NotchWindow>) -> Self {
        Self {
            shared,
            ui,
            mag: None,
            mag_hwnd: 0,
            mag_failed_at: None,
            mag_misses: 0,
            source: None,
            publication: 0,
            src: Vec::new(),
            scratch: Vec::new(),
            small: Vec::new(),
            composite: Vec::new(),
            out: Vec::new(),
            lut: vec![0.0; LUT_LEN],
            map: Vec::new(),
            map_key: None,
            sample: Vec::new(),
            sample_rev: None,
            probe: Vec::new(),
            fails: 0,
            frame_buf: SharedPixelBuffer::new(0, 0),
            spare: SharedPixelBuffer::new(0, 0),
            stage: [Duration::ZERO; STAGES.len()],
            dump: std::env::var_os("VNOTCH_GLASS_DUMP")
                .map(|p| (p.into(), Instant::now() + Duration::from_secs(3))),
        }
    }

    /// Adds the time since `since` to `stage` and returns now.
    fn lap(&mut self, stage: usize, since: Instant) -> Instant {
        let now = Instant::now();
        self.stage[stage] += now - since;
        now
    }

    fn run(mut self) {
        let mut still = 0_u32;
        let mut sleep = Duration::ZERO;
        // `VNOTCH_GLASS_STATS=1`: logs posted, unchanged and failed frames and the busy time every 10 s.
        let stats = std::env::var_os("VNOTCH_GLASS_STATS").is_some();
        let (mut counts, mut busy, mut window) = ([0_u32; 3], Duration::ZERO, Instant::now());
        let (mut seen_rev, mut moved_at) = (0_u64, Instant::now());
        // A frame was posted since the last `post_live(false)`: its closure may still set `LIVE` after this pause.
        let mut posted = false;
        loop {
            let (t, rev) = self.next_target(sleep);
            if rev != seen_rev {
                (seen_rev, moved_at) = (rev, Instant::now());
            }
            if stats && window.elapsed() >= Duration::from_secs(10) {
                let mut stages = String::new();
                for (name, d) in STAGES.iter().zip(&self.stage) {
                    let _ = write!(stages, " {name}_ms={}", d.as_millis());
                }
                log::info(
                    "GLASS",
                    &format!(
                        "stats posted={} still={} failed={} busy_ms={}{stages}",
                        counts[0],
                        counts[1],
                        counts[2],
                        busy.as_millis()
                    ),
                );
                (counts, busy, window) = ([0; 3], Duration::ZERO, Instant::now());
                self.stage = [Duration::ZERO; STAGES.len()];
            }
            if !t.active {
                if let Some(mag) = &self.mag {
                    mag.set_capture_enabled(false);
                }
                if posted || is_live() {
                    // A stale frame must not show when the notch comes back.
                    self.post_live(false);
                    posted = false;
                }
                self.sample_rev = None;
                sleep = Duration::MAX;
                continue;
            }
            let mut fps = if t.optics.target_fps > 0 {
                t.optics.target_fps.min(MAX_FPS)
            } else {
                MAX_FPS
            };
            if moved_at.elapsed() >= MOVING_FOR {
                fps = fps.min(STATIC_FPS);
            }
            let started = Instant::now();
            let result = self.frame(&t, rev);
            busy += started.elapsed();
            counts[match result {
                Some(true) => 0,
                Some(false) => 1,
                None => 2,
            }] += 1;
            match result {
                Some(true) => {
                    still = 0;
                    self.fails = 0;
                    if self.post() {
                        posted = true;
                    } else {
                        // Dropped while the previous frame is in flight: the next pass sends it again.
                        self.sample_rev = None;
                    }
                }
                Some(false) => still += 1,
                None => {
                    self.fails += 1;
                    if self.fails == FAILS_TO_DROP {
                        log::error(
                            "GLASS",
                            "backdrop capture keeps failing; smoked glass shown",
                        );
                        self.post_live(false);
                        posted = false;
                    }
                }
            }
            sleep = if still >= IDLE_AFTER || self.fails >= FAILS_TO_DROP {
                IDLE_PROBE
            } else {
                Duration::from_millis(u64::try_from(1000 / fps.max(1)).unwrap_or(33))
            };
        }
    }

    /// Waits up to `sleep` (forever for `Duration::MAX`) or until the target changes, then returns it.
    fn next_target(&self, sleep: Duration) -> (Target, u64) {
        let guard = self
            .shared
            .target
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let seen = guard.1;
        let guard = if sleep == Duration::MAX {
            self.shared
                .wake
                .wait_while(guard, |g| g.1 == seen)
                .unwrap_or_else(PoisonError::into_inner)
        } else if sleep.is_zero() {
            guard
        } else {
            self.shared
                .wake
                .wait_timeout_while(guard, sleep, |g| g.1 == seen)
                .unwrap_or_else(PoisonError::into_inner)
                .0
        };
        *guard
    }

    /// Captures, processes and posts one frame: `Some(true)` posted, `Some(false)` nothing changed, `None` failed.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "pixel sizes are positive and bounded by the virtual screen"
    )]
    fn frame(&mut self, t: &Target, rev: u64) -> Option<bool> {
        let vs = virtual_screen_bounds();
        let Some(g) = Geom::of(t, (vs.left, vs.top, vs.right - vs.left, vs.bottom - vs.top)) else {
            return Some(false);
        };
        self.src.resize((g.src_w * g.src_h * 4) as usize, 0);
        let at = Instant::now();
        // A missed Magnification frame keeps the last one instead of mixing in the composite (C# `CaptureBackdrop`).
        let captured = self.capture(
            t,
            CaptureRect::from_xywh(g.src_x, g.src_y, g.src_w, g.src_h),
        );
        self.lap(0, at);
        if !captured? {
            return Some(false);
        }
        self.dump_capture(g.src_w as u32, g.src_h as u32);
        self.process(t, &g, rev)
    }

    /// Turns the capture in `self.src` into the frame in `self.frame_buf`: `Some(false)` when it barely changed
    /// since the last processed one for the same target revision.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "pixel sizes are positive and bounded by the virtual screen"
    )]
    fn process(&mut self, t: &Target, g: &Geom, rev: u64) -> Option<bool> {
        let o = &t.optics;
        let at = Instant::now();
        probe_pixels(&self.src, g.src_w as usize, &mut self.probe);
        let unchanged =
            self.sample_rev == Some(rev) && mean_change(&self.sample, &self.probe) < MIN_CHANGE;
        let at = self.lap(1, at);
        if unchanged {
            return Some(false);
        }
        std::mem::swap(&mut self.sample, &mut self.probe);
        self.sample_rev = Some(rev);
        // Half resolution: every pixel length the optics use shrinks by `div`; the core map takes the chromatic
        // split and the distortion in pixels, so they halve too (same clamps as `RowBuildCtx`).
        let div = if g.half { 2 } else { 1 };
        let (src_w, src_h) = if g.half {
            let (half_w, half_h) = downsample_2x(
                &self.src,
                g.src_w as usize,
                g.src_h as usize,
                &mut self.small,
            )
            .ok()?;
            (half_w as i32, half_h as i32)
        } else {
            (g.src_w, g.src_h)
        };
        let at = self.lap(2, at);
        let img = if g.half {
            &mut self.small
        } else {
            &mut self.src
        };
        // At half resolution the frame is small enough that rayon's hand-off and spinning cost more CPU than they
        // save in wall time: the kernels run on this thread.
        let parallel = !g.half;
        blur(
            img,
            &mut self.scratch,
            (src_w, src_h),
            o.sigma(t.scale) / f64::from(div),
            parallel,
        );
        let at = self.lap(3, at);
        let (out_w, out_h) = ((g.out_w + div - 1) / div, (g.out_h + div - 1) / div);
        let (chroma, distortion) = if g.half {
            (
                o.chroma.clamp(0.0, 1.5) * 0.5,
                o.distortion.clamp(0.0, 2.0) * 0.5,
            )
        } else {
            (o.chroma, o.distortion)
        };
        let params = GlassMapParams {
            out_w,
            out_h,
            src_w,
            src_h,
            margin: g.margin / div,
            notch_w: out_w,
            notch_h: out_h,
            notch_off_x: 0,
            notch_off_y: 0,
            capture_shift_x: g.shift.0 / div,
            capture_shift_y: g.shift.1 / div,
            out_scale: t.scale / f64::from(div),
            top_corner_radius: (t.radii.0 * 2.0).round() / 2.0,
            bottom_corner_radius: (t.radii.1 * 2.0).round() / 2.0,
            edge_bend: o.edge_bend,
            chromatic_aberration: chroma,
            distortion,
            f_power: o.curve[0],
            refraction_a: o.curve[1],
            refraction_b: o.scaled_b(),
            refraction_c: o.curve[3],
            refraction_d: o.scaled_d(),
            refraction: o.refraction,
            z_radius: o.z_radius,
            bevel_mode: o.bevel_mode,
        };
        if self.map_key != Some(params) {
            let lut = RefractionLutParams {
                f_power: params.f_power,
                refraction_a: params.refraction_a,
                refraction_b: params.refraction_b,
                refraction_c: params.refraction_c,
                refraction_d: params.refraction_d,
            };
            self.map.resize((out_w * out_h * 6) as usize, 0);
            if build_refraction_lut(lut, &mut self.lut).is_err()
                || build_refraction_rows_parallel(&params, &self.lut, &mut self.map).is_err()
            {
                self.map_key = None;
                return None;
            }
            self.map_key = Some(params);
        }
        let at = self.lap(4, at);
        let pixels = out_w * out_h;
        self.out.resize((pixels * 4) as usize, 0);
        let adjust = o.saturation.abs() > 1e-3 || o.brightness.abs() > 1e-3;
        let gather = RefractGatherConfig {
            src_stride: src_w * 4,
            start_pixel: 0,
            end_pixel: pixels,
            adjust_color: adjust,
            sat_factor: (1.0 + o.saturation) as f32,
            bright_add: (o.brightness * 255.0) as f32,
        };
        let img = if g.half { &self.small } else { &self.src };
        if parallel {
            refract_gather_parallel_fast(img, &mut self.out, &self.map, gather).ok()?;
        } else {
            refract_gather_fast(img, &mut self.out, &self.map, gather).ok()?;
        }
        let at = self.lap(5, at);
        self.convert(out_w as u32, out_h as u32);
        self.lap(6, at);
        Some(true)
    }

    /// Copies `req` of the desktop, without the notch, into `self.src`: `Some(false)` when the Magnification
    /// frame is not ready yet, `None` when no source works.
    fn capture(&mut self, t: &Target, req: CaptureRect) -> Option<bool> {
        if self.ensure_magnifier(t.hwnd)
            && let Some(mag) = &self.mag
        {
            if mag.capture_into(req, &mut self.src) {
                self.mag_misses = 0;
                self.note_source(Source::Magnifier);
                return Some(true);
            }
            self.mag_misses += 1;
            if self.mag_misses < MAG_MISSES_TO_DROP {
                return Some(false);
            }
            log::error(
                "GLASS",
                "Magnification capture keeps missing; using the desktop composite",
            );
            mag.stop();
            self.mag = None;
            self.mag_misses = 0;
            self.mag_failed_at = Some(Instant::now());
        }
        let w = req.right - req.left;
        let h = req.bottom - req.top;
        self.composite.resize(self.src.len() / 4, 0);
        if composite_frame(
            (req.left, req.top, w, h),
            &mut self.composite,
            Some(&mut self.publication),
            0,
        ) != Some(true)
        {
            return None;
        }
        for (d, s) in self.src.chunks_exact_mut(4).zip(&self.composite) {
            d.copy_from_slice(&s.to_le_bytes());
        }
        self.note_source(Source::Composite);
        Some(true)
    }

    /// Writes the raw capture once, after the dump deadline (`VNOTCH_GLASS_DUMP`).
    fn dump_capture(&mut self, w: u32, h: u32) {
        if !self
            .dump
            .as_ref()
            .is_some_and(|(_, at)| Instant::now() >= *at)
        {
            return;
        }
        let Some((path, _)) = self.dump.take() else {
            return;
        };
        let rgba: Vec<u8> = self
            .src
            .chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0], 255])
            .collect();
        let saved = image::RgbaImage::from_raw(w, h, rgba).map(|img| img.save(&path));
        log::info(
            "GLASS",
            &format!("capture dump {}: {saved:?}", path.display()),
        );
    }

    /// Starts (or resumes) the Magnification capture that leaves `hwnd` out; `false` while it is unavailable.
    fn ensure_magnifier(&mut self, hwnd: isize) -> bool {
        if let Some(mag) = &self.mag {
            if mag.state() == (true, true) {
                if self.mag_hwnd != hwnd {
                    mag.remove_exclude(self.mag_hwnd);
                    mag.add_exclude(hwnd);
                    self.mag_hwnd = hwnd;
                }
                mag.set_capture_enabled(true);
                return true;
            }
            self.mag = None;
        }
        if self
            .mag_failed_at
            .is_some_and(|at| at.elapsed() < MAG_RETRY)
        {
            return false;
        }
        let mag = Arc::new(MagnifierSource::new());
        let (ready, stage) = mag.start(hwnd);
        if !ready {
            log::error(
                "GLASS",
                &format!(
                    "Magnification capture unavailable (stage {stage}); using the desktop composite"
                ),
            );
            self.mag_failed_at = Some(Instant::now());
            return false;
        }
        self.mag = Some(mag);
        self.mag_hwnd = hwnd;
        true
    }

    fn note_source(&mut self, s: Source) {
        if self.source.replace(s) != Some(s) {
            log::info("GLASS", &format!("backdrop source: {s:?}"));
        }
    }

    /// Sends the last frame to the glass layer, unless the previous frame is still on its way.
    fn post(&self) -> bool {
        if self.shared.posting.swap(true, Ordering::AcqRel) {
            return false;
        }
        let buf = self.frame_buf.clone();
        let shared = Arc::clone(&self.shared);
        let _ = self.ui.upgrade_in_event_loop(move |ui| {
            let bridge = ui.global::<NotchBridge<'_>>();
            bridge.set_glass_backdrop(Image::from_rgba8(buf));
            if !LIVE.swap(true, Ordering::Relaxed) {
                bridge.set_glass_live(true);
                bridge.set_glass_fill(slint::Color::from_argb_u8(0, 0, 0, 0));
            }
            shared.posting.store(false, Ordering::Release);
        });
        true
    }

    /// Converts `self.out` (BGRA, `w` x `h`) into the RGBA frame for Slint, reusing the frame before the last one:
    /// Slint let go of it when the last one replaced it (if it still holds it, `make_mut_slice` copies).
    fn convert(&mut self, w: u32, h: u32) {
        std::mem::swap(&mut self.frame_buf, &mut self.spare);
        if (self.frame_buf.width(), self.frame_buf.height()) != (w, h) {
            self.frame_buf = SharedPixelBuffer::new(w, h);
        }
        for (d, s) in self
            .frame_buf
            .make_mut_slice()
            .iter_mut()
            .zip(self.out.chunks_exact(4))
        {
            *d = Rgba8Pixel::new(s[2], s[1], s[0], 255);
        }
    }

    /// Switches the glass layer between the captured backdrop and the smoked body.
    fn post_live(&self, live: bool) {
        let _ = self.ui.upgrade_in_event_loop(move |ui| {
            LIVE.store(live, Ordering::Relaxed);
            let bridge = ui.global::<NotchBridge<'_>>();
            bridge.set_glass_live(live);
            let accent = crate::theme::accent();
            if let Some(look) = crate::glass::look(
                &crate::settings_ui::live::current(),
                (accent.0, accent.1, accent.2),
            ) {
                let (r, g, b, a) = look.fill;
                bridge.set_glass_fill(slint::Color::from_argb_u8(a, r, g, b));
            }
        });
    }
}

/// Copies every [`PROBE_STEP`]-th BGR pixel of a BGRA frame `width` pixels wide into `out`.
fn probe_pixels(bgra: &[u8], width: usize, out: &mut Vec<u8>) {
    out.clear();
    for row in bgra.chunks_exact(width * 4).step_by(PROBE_STEP) {
        for px in row.chunks_exact(4).step_by(PROBE_STEP) {
            out.extend_from_slice(&px[..3]);
        }
    }
}

/// Three box passes, horizontal then vertical, over the BGRA frame `img` (`w` x `h`), approximating a Gaussian of
/// `sigma` px (C# `BlurCapturedSource`).
fn blur(img: &mut [u8], scratch: &mut Vec<u8>, (w, h): (i32, i32), sigma: f64, parallel: bool) {
    let mut radii = [0_i32; BLUR_PASSES];
    if gaussian_box_radii(sigma, 3, &mut radii).is_err() {
        return;
    }
    scratch.resize(img.len(), 0);
    let max_radius = (w.min(h) / 2).max(1);
    for r in radii {
        let radius = r.clamp(0, max_radius);
        if radius == 0 {
            continue;
        }
        let horizontal = HorizontalBlurRegion {
            w,
            radius,
            y0: 0,
            y1: h,
        };
        let vertical = VerticalBlurRegion {
            w,
            h,
            radius,
            x0: 0,
            x1: w,
        };
        let done = if parallel {
            box_blur_horizontal_parallel(img, scratch, horizontal)
                .and_then(|()| box_blur_vertical_parallel_fast(scratch, img, vertical))
        } else {
            box_blur_horizontal(img, scratch, horizontal)
                .and_then(|()| box_blur_vertical_fast(scratch, img, vertical))
        };
        if done.is_err() {
            return;
        }
    }
}

/// Mean absolute difference per channel of two probes; a size change counts as a full change.
#[allow(clippy::cast_precision_loss, reason = "probe sums stay far below 2^52")]
fn mean_change(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return f64::INFINITY;
    }
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    sum as f64 / a.len() as f64
}

/// `--snapshot-window notch`: captures one backdrop for the notch drawn at `rect` (x, y, w, h, bottom radius in
/// window DIPs) in a window
/// `window_w` DIPs wide, centred at the top of the primary monitor, and shows it, on the calling thread.
#[allow(
    clippy::cast_possible_truncation,
    reason = "window DIPs times the DPI scale fit in i32"
)]
pub(crate) fn snapshot(
    ui: &NotchWindow,
    cfg: &NotchSettings,
    rect: (f64, f64, f64, f64, f64),
    round_top: bool,
    window_w: f64,
    scale: f64,
) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN};
    let px = |v: f64| (v * scale).round() as i32;
    // `VNOTCH_GLASS_ORIGIN=<x>,<y>` puts the window's top-left elsewhere on the screen (physical pixels).
    let origin = std::env::var("VNOTCH_GLASS_ORIGIN").ok().and_then(|v| {
        let (x, y) = v.split_once(',')?;
        Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?))
    });
    // SAFETY: `GetSystemMetrics` has no preconditions.
    let (left, top) = origin.unwrap_or_else(|| {
        (
            (unsafe { GetSystemMetrics(SM_CXSCREEN) } - px(window_w)) / 2,
            0,
        )
    });
    let (x, y, w, h, radius) = rect;
    let top_radius = if round_top { radius } else { 0.0 };
    let t = &Target::new(
        cfg,
        true,
        (left + px(x), top + px(y), px(w), px(h)),
        (top_radius, radius),
        scale,
        0,
    );
    let shared = Arc::new(Shared {
        target: Mutex::new((*t, 0)),
        wake: Condvar::new(),
        posting: AtomicBool::new(false),
    });
    let mut worker = Worker::new(shared, ui.as_weak());
    // The first Magnification request only starts its pump; a later one returns the frame.
    for _ in 0..20 {
        if worker.frame(t, 0) == Some(true) {
            let bridge = ui.global::<NotchBridge<'_>>();
            bridge.set_glass_backdrop(Image::from_rgba8(worker.frame_buf.clone()));
            bridge.set_glass_live(true);
            bridge.set_glass_fill(slint::Color::from_argb_u8(0, 0, 0, 0));
            log::info(
                "GLASS",
                &format!(
                    "snapshot backdrop {}x{} from {:?}",
                    worker.frame_buf.width(),
                    worker.frame_buf.height(),
                    worker.source
                ),
            );
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("no backdrop frame captured".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CPU time of the whole process (every rayon thread included).
    fn process_cpu() -> Duration {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let z = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut c, mut e, mut k, mut u) = (z, z, z, z);
        // SAFETY: valid out pointers and the current-process pseudo handle.
        unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) };
        let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
        Duration::from_nanos((ticks(k) + ticks(u)) * 100)
    }

    /// Offline cost of one processed frame over a fixed capture, so the user's app keeps running:
    /// `t.exe glass_backdrop::tests::bench --ignored --nocapture` with `VNOTCH_GLASS_BENCH=<capture png>`
    /// (a `VNOTCH_GLASS_DUMP`), optional `VNOTCH_GLASS_BENCH_OUT=<png>` for the processed frame.
    #[test]
    #[ignore = "benchmark; needs VNOTCH_GLASS_BENCH=<capture png>"]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "benchmark arithmetic on small sizes"
    )]
    fn bench() {
        let path = std::env::var("VNOTCH_GLASS_BENCH").expect("VNOTCH_GLASS_BENCH");
        let img = image::open(&path).expect("capture png").to_rgba8();
        let (w, h) = (img.width() as i32, img.height() as i32);
        let cfg = NotchSettings::default();
        // The notch whose capture (notch plus sampling margin) is this image, at 200 %.
        let mut t = Target::default();
        let mut margin = 0;
        for _ in 0..8 {
            let rect = (margin, margin, w - 2 * margin, h - 2 * margin);
            t = Target::new(&cfg, true, rect, (0.0, 24.0), 2.0, 1);
            margin = Geom::of(&t, (0, 0, w, h)).expect("notch size").margin;
        }
        let natural = Geom::of(&t, (0, 0, w, h)).expect("notch size");
        let out = std::env::var("VNOTCH_GLASS_BENCH_OUT").ok();
        let mut frames_rgba = Vec::new();
        for half in [false, true] {
            let g = Geom { half, ..natural };
            let pristine: Vec<u8> = (0..g.src_h)
                .flat_map(|y| (0..g.src_w).map(move |x| (x, y)))
                .flat_map(|(x, y)| {
                    let p = img.get_pixel(x.min(w - 1) as u32, y.min(h - 1) as u32);
                    [p[2], p[1], p[0], 255]
                })
                .collect();
            let shared = Arc::new(Shared {
                target: Mutex::new((t, 0)),
                wake: Condvar::new(),
                posting: AtomicBool::new(false),
            });
            let mut worker = Worker::new(shared, slint::Weak::default());
            worker.src.clone_from(&pristine);
            let cold = Instant::now();
            assert_eq!(worker.process(&t, &g, 0), Some(true));
            let cold = cold.elapsed();
            worker.stage = [Duration::ZERO; STAGES.len()];
            let frames = 200_u32;
            let (cpu, wall) = (process_cpu(), Instant::now());
            for _ in 0..frames {
                let at = Instant::now();
                worker.src.copy_from_slice(&pristine);
                worker.lap(0, at);
                worker.sample_rev = None;
                assert_eq!(worker.process(&t, &g, 0), Some(true));
            }
            let (wall, cpu) = (wall.elapsed(), process_cpu() - cpu);
            let per = |d: Duration| d.as_secs_f64() * 1000.0 / f64::from(frames);
            let stages: String = STAGES
                .iter()
                .zip(&worker.stage)
                .map(|(name, d)| format!(" {name}={:.3}", per(*d)))
                .collect();
            println!(
                "glass bench half={half} src {}x{} out {}x{} margin {} sigma {:.2}: wall {:.3} ms/frame, \
                 cpu {:.3} ms/frame, first frame {:.3} ms; stages ms/frame:{stages}",
                g.src_w,
                g.src_h,
                g.out_w,
                g.out_h,
                g.margin,
                t.optics.sigma(t.scale),
                per(wall),
                per(cpu),
                cold.as_secs_f64() * 1000.0,
            );
            // The frame as the notch shows it: Slint stretches it to the notch size with bilinear filtering.
            let f = &worker.frame_buf;
            let frame = image::RgbaImage::from_raw(f.width(), f.height(), f.as_bytes().to_vec())
                .expect("frame");
            let shown = image::imageops::resize(
                &frame,
                g.out_w as u32,
                g.out_h as u32,
                image::imageops::FilterType::Triangle,
            );
            if let Some(out) = &out {
                shown
                    .save(format!("{out}-{}.png", if half { "half" } else { "full" }))
                    .expect("save frame");
            }
            frames_rgba.push(shown);
        }
        let (a, b) = (&frames_rgba[0], &frames_rgba[1]);
        let diffs: Vec<u8> = a
            .as_raw()
            .iter()
            .zip(b.as_raw())
            .map(|(x, y)| x.abs_diff(*y))
            .collect();
        let mean = diffs.iter().map(|d| f64::from(*d)).sum::<f64>() / diffs.len() as f64;
        let over8 = diffs.iter().filter(|d| **d > 8).count() as f64 / diffs.len() as f64;
        println!(
            "glass bench full vs half: mean |diff| {mean:.3} / 255, {:.3} % of channels off by more than 8",
            over8 * 100.0
        );
    }

    #[test]
    fn small_flickers_do_not_count_as_a_new_backdrop() {
        let frame = vec![100_u8; 16 * 8 * 4];
        let (mut a, mut b) = (Vec::new(), Vec::new());
        probe_pixels(&frame, 16, &mut a);
        assert_eq!(a.len(), 4 * 2 * 3, "every 4th pixel on both axes, BGR only");
        let mut caret = frame.clone();
        caret[0] = 255; // one probed pixel jumps: mean change 155 / 24 channels
        probe_pixels(&caret, 16, &mut b);
        assert!(mean_change(&a, &b) > MIN_CHANGE);
        let mut faint = frame.clone();
        faint[1] = 110; // a 10-level step on one channel stays under the threshold
        probe_pixels(&faint, 16, &mut b);
        assert!(mean_change(&a, &b) < MIN_CHANGE);
        assert!(mean_change(&a, &[]).is_infinite());
    }

    #[test]
    fn blur_sigma_and_refraction_scaling_follow_the_csharp_formulas() {
        let mut o = Optics::from_config(&LiquidGlassConfig::default());
        o.blur = 0.5;
        assert!((o.sigma(1.5) - 28.0 * 0.25 * 1.5).abs() < 1e-9);
        o.blur = 0.0;
        assert!(o.sigma(2.0).abs() < 1e-12);
        o.refraction = 0.0;
        assert!(o.scaled_b().abs() < 1e-12, "no refraction, no bend");
        o.refraction = 1.0;
        assert!((o.scaled_b() - o.curve[2] * 1.30).abs() < 1e-9);
        o.z_radius = 0.25;
        assert!((o.scaled_d() - o.curve[4].clamp(1.2, 24.0)).abs() < 1e-9);
    }
}
