//! Debug and performance HUD (C# `MainWindow.Debug.cs`, `DebugWindow.xaml.cs`, `SystemMonitorModule`).
//!
//! While `enable_debug_mode` is on, the open page is covered by a text panel: measured UI FPS and frame
//! time, the display refresh rate, Liquid Glass submissions, process and global CPU, RAM and GPU, network
//! I/O and the newest bottleneck alerts. While it is off, [`DebugHud::render`] is a plain `gfx.render`, and no
//! sampler, GPU thread or timer exists.

use std::cell::RefCell;
use std::time::Instant;

use vnotch_core::perf::{PerfHealthLevel, PerfSampleInput, PerfSnapshot, SystemMonitorState};
#[cfg(windows)]
use vnotch_rust::sys::m03::{PerfMonitorHost, find_best_gpu_adapter, sysmon_sample_network};
#[cfg(not(windows))]
use self::unavailable::{PerfMonitorHost, find_best_gpu_adapter, sysmon_sample_network};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

use crate::draw::Color;
#[cfg(windows)]
use crate::draw::{DrawCx, FitText, LocalTime, Weight, Widget};
#[cfg(windows)]
use crate::gfx::{Gfx, Scene};
use crate::i18n;
use crate::visualizer::primary_refresh_hz;

#[cfg(not(windows))]
/// Linux stand-ins for the Windows performance engine: no GPU, network or monitor counters are read
/// yet, so the panel shows zeros and no alerts.
mod unavailable {
    use vnotch_core::perf::{PerfSampleInput, PerfSnapshot, SystemMonitorState};

    pub fn find_best_gpu_adapter() -> Option<(String, u64)> {
        None
    }

    pub fn sysmon_sample_network(_state: &mut SystemMonitorState) -> Result<(f64, f64), &'static str> {
        Err("unsupported on this platform")
    }

    #[derive(Default)]
    pub struct PerfMonitorHost;

    impl PerfMonitorHost {
        pub fn new(_enabled: bool) -> Self {
            Self
        }

        pub fn tick(&mut self, _input: &PerfSampleInput) -> PerfSnapshot {
            PerfSnapshot::default()
        }

        pub fn get_logs(&self, _verbose: bool) -> Vec<LogEntry> {
            Vec::new()
        }
    }

    pub struct LogEntry {
        pub category: String,
        pub message: String,
    }
}

/// Panel repaint and resampling period, in ms (C# `DebugWindow._updateTimer`).
const PANEL_PERIOD_MS: u32 = 200;
/// Display refresh, network and alert reads, in ms (C# `SystemMonitorModule.TickInterval`).
const SECOND_MS: f64 = 1000.0;
/// Length of the UI FPS window, in ms (C# `UpdateMeasuredFpsMetrics`).
const FPS_WINDOW_MS: f64 = 400.0;
/// Longer frame gaps are idle time, not slow frames (C# `UpdateFrameTimeMetrics`).
const MAX_FRAME_GAP_MS: f64 = 100.0;
/// Length of the Liquid Glass sample window, in ms (C# `UpdateGlassMetrics`).
const GLASS_WINDOW_MS: f64 = 400.0;
/// Newest bottleneck alerts shown.
const ALERT_LINES: usize = 2;
#[cfg(windows)]
/// Content opacity above which the page, and so the panel, is drawn; the same threshold `gfx` uses.
const PANEL_VISIBLE_ALPHA: f32 = 0.01;
#[cfg(windows)]
/// Panel font size and line height, in DIPs.
const FONT_DIP: f32 = 10.0;
#[cfg(windows)]
const LINE_DIP: f32 = 13.0;
#[cfg(windows)]
/// Panel inset from the notch edges, in DIPs.
const INSET_DIP: f32 = 10.0;
/// Shown when no GPU adapter is found (C# `GpuMonitorService`).
const DEFAULT_GPU_NAME: &str = "DirectX Display Adapter";

#[cfg(windows)]
const BACKDROP: Color = Color(6, 6, 6, 232);
#[cfg(windows)]
const BODY: Color = Color(238, 238, 238, 255);
const NOMINAL: Color = Color(0x81, 0xC7, 0x84, 0xFF);
const WARNING: Color = Color(0xFF, 0xB7, 0x4D, 0xFF);
const CRITICAL: Color = Color(0xE5, 0x73, 0x73, 0xFF);
const MIB: f64 = 1024.0 * 1024.0;
const GIB: f64 = MIB * 1024.0;

/// The debug and performance HUD of one notch window. Holds its sampler only while it is on.
pub struct DebugHud {
    session: RefCell<Option<Session>>,
    /// Origin of the HUD's clock, so frame timestamps need no caller-supplied time.
    epoch: Instant,
}

impl DebugHud {
    /// A HUD that is on when `enabled` is set.
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        let hud = Self {
            session: RefCell::new(None),
            epoch: Instant::now(),
        };
        hud.set_enabled(enabled);
        hud
    }

    /// Starts or stops the HUD for the live `enable_debug_mode` setting. Stopping drops the sampler,
    /// which stops its GPU thread.
    pub fn set_enabled(&self, on: bool) {
        let mut slot = self.session.borrow_mut();
        match (on, slot.is_some()) {
            (true, false) => *slot = Some(Session::start()),
            (false, true) => *slot = None,
            _ => {}
        }
    }

    /// The timer period the notch needs next: the panel's period while the page is open, or the shell's
    /// `ambient_ms` when that is shorter. `None` when the HUD needs no timer.
    #[must_use]
    pub fn pace(&self, ambient_ms: Option<u32>, open: bool) -> Option<u32> {
        let panel_ms = (open && self.session.borrow().is_some()).then_some(PANEL_PERIOD_MS);
        match (ambient_ms, panel_ms) {
            (Some(ambient), Some(panel)) => Some(ambient.min(panel)),
            (ambient, panel) => ambient.or(panel),
        }
    }

    #[cfg(windows)]
    /// Draws one frame through `gfx`, with the panel over `page` while the HUD is on. Measures the frame
    /// and the Liquid Glass submission when it is on.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call from `gfx`.
    pub fn render(&self, gfx: &Gfx, scene: &Scene, page: &dyn Widget) -> Result<()> {
        let mut slot = self.session.borrow_mut();
        let Some(session) = slot.as_mut() else {
            return gfx.render(scene, page);
        };
        let now = self.clock_ms();
        session.record_frame(now, scene.glass.is_some());
        if scene.content_alpha > PANEL_VISIBLE_ALPHA {
            session.sample(now);
        }
        let started = Instant::now();
        let drawn = gfx.render(
            scene,
            &Layer {
                page,
                session: &*session,
            },
        );
        if scene.glass.is_some() && drawn.is_ok() {
            session.record_glass(now, started.elapsed().as_secs_f64() * 1000.0);
        }
        drawn
    }

    /// One tick of the Slint notch, which draws no `gfx` frame: counts the frame (the Slint notch has no glass skin yet), resamples the OS counters once per
    /// panel period while the page `visible`, and returns the panel's text. `None` while the HUD is off or nothing
    /// has been sampled yet.
    pub fn tick(&self, visible: bool) -> Option<PanelText> {
        let mut slot = self.session.borrow_mut();
        let session = slot.as_mut()?;
        let now = self.clock_ms();
        session.record_frame(now, false);
        if visible {
            session.sample(now);
        }
        session.panel.as_ref().map(|p| PanelText {
            left: p.left.clone(),
            right: p.right.clone(),
            badge: p.badge.clone(),
            badge_rgb: (p.badge_color.0, p.badge_color.1, p.badge_color.2),
        })
    }

    /// Milliseconds since the HUD was created.
    fn clock_ms(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64() * 1000.0
    }
}

/// The panel's text as the Slint notch paints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelText {
    /// The left column.
    pub left: String,
    /// The right column below the badge.
    pub right: String,
    /// The health badge text.
    pub badge: String,
    /// The badge's colour.
    pub badge_rgb: (u8, u8, u8),
}

/// Everything the HUD keeps while it is on.
struct Session {
    frames: FrameMeter,
    glass: GlassMeter,
    /// Display refresh rate in Hz, `0` when unknown; re-read every second.
    hz: u32,
    hz_checked_ms: Option<f64>,
    monitor: PerfMonitorHost,
    gpu_name: String,
    vram_bytes: u64,
    net: SystemMonitorState,
    /// Latest `(down, up)` rates in bytes per second; `None` when the interface table could not be read.
    net_rates: Option<(f64, f64)>,
    net_ms: Option<f64>,
    /// The newest bottleneck alerts, newest first.
    alerts: Vec<String>,
    snapshot: PerfSnapshot,
    panel: Option<Panel>,
    panel_ms: Option<f64>,
}

impl Session {
    fn start() -> Self {
        let (name, vram_bytes) = find_best_gpu_adapter().unwrap_or_default();
        Self {
            frames: FrameMeter::default(),
            glass: GlassMeter::default(),
            hz: 0,
            hz_checked_ms: None,
            monitor: PerfMonitorHost::new(false),
            gpu_name: if name.is_empty() {
                DEFAULT_GPU_NAME.to_owned()
            } else {
                name
            },
            vram_bytes,
            net: SystemMonitorState::default(),
            net_rates: None,
            net_ms: None,
            alerts: Vec::new(),
            snapshot: PerfSnapshot::default(),
            panel: None,
            panel_ms: None,
        }
    }

    /// Counts one rendered frame; `glass_on` says whether the glass skin drew it.
    fn record_frame(&mut self, now: f64, glass_on: bool) {
        self.frames.record(now);
        if self.hz_checked_ms.is_none_or(|t| now - t >= SECOND_MS) {
            self.hz_checked_ms = Some(now);
            self.hz = primary_refresh_hz().unwrap_or(0);
        }
        if !glass_on {
            self.glass = GlassMeter::default();
        }
    }

    /// Counts one presented glass frame that took `latency_ms` to submit.
    fn record_glass(&mut self, now: f64, latency_ms: f64) {
        self.glass.record(now, latency_ms);
    }

    /// Resamples the OS counters and rebuilds the panel text, once per panel period.
    fn sample(&mut self, now: f64) {
        if self
            .panel_ms
            .is_some_and(|t| now - t < f64::from(PANEL_PERIOD_MS))
        {
            return;
        }
        self.panel_ms = Some(now);
        let slow = self.net_ms.is_none_or(|t| now - t >= SECOND_MS);
        if slow {
            self.net_ms = Some(now);
            self.net_rates = sysmon_sample_network(&mut self.net).ok();
        }
        let (down, up) = self.net_rates.unwrap_or_default();
        self.snapshot = self.monitor.tick(&PerfSampleInput {
            fps: self.frames.fps,
            frame_time_ms: self.frames.frame_time_ms,
            net_down_bytes_per_sec: down,
            net_up_bytes_per_sec: up,
            hz: i32::try_from(self.hz).unwrap_or(0),
            ..PerfSampleInput::default()
        });
        if slow {
            self.alerts = recent_alerts(&self.monitor);
        }
        self.panel = Some(self.build_panel());
    }

    fn build_panel(&self) -> Panel {
        let (badge, badge_color) = health_badge(self.snapshot.health_level);
        Panel {
            left: self.left_text(),
            right: self.right_text(),
            badge,
            badge_color,
        }
    }

    fn left_text(&self) -> String {
        let s = &self.snapshot;
        let hz = if self.hz > 0 {
            format!("{} Hz", self.hz)
        } else {
            "-- Hz".to_owned()
        };
        let threads = s.process_thread_count.to_string();
        let handles = s.process_handle_count.to_string();
        let ws = fmt_mb(s.process_working_set_bytes);
        let private = fmt_mb(s.process_private_bytes);
        let mut lines = vec![
            i18n::tr("debug.title"),
            format!(
                "UI {:.0} FPS ({hz}) • {:.1} ms",
                self.frames.fps, self.frames.frame_time_ms
            ),
        ];
        lines.extend(self.glass_line());
        lines.push(i18n::tr("debug.processUsage"));
        lines.push(format!(
            "{:.1}%  {}",
            s.process_cpu_percent,
            i18n::tr_with("debug.cpuThreads", &[threads.as_str(), handles.as_str()])
        ));
        lines.push(format!(
            "{ws} MB  {}",
            i18n::tr_with("debug.privateRam", &[private.as_str()])
        ));
        lines.push(format!("GPU {:.1}%", s.process_gpu_percent));
        lines.join("\n")
    }

    fn right_text(&self) -> String {
        let s = &self.snapshot;
        let used = fmt_gb(s.global_ram_used_bytes);
        let free = fmt_gb(s.global_ram_avail_bytes);
        let gpu = if self.vram_bytes > 0 {
            format!("{} ({} GB)", self.gpu_name, fmt_gb(self.vram_bytes))
        } else {
            self.gpu_name.clone()
        };
        let mut lines = vec![
            i18n::tr("debug.globalUsage"),
            format!(
                "{} {:.0}%",
                i18n::tr("debug.globalCpu"),
                s.global_cpu_percent
            ),
            format!(
                "{used} GB used ({:.0}%) • {}",
                s.global_ram_percent,
                i18n::tr_with("debug.availableRam", &[free.as_str()])
            ),
            format!("GPU {:.0}% • {gpu}", s.global_gpu_percent),
            format!("{} {}", i18n::tr("debug.network"), self.net_text()),
            i18n::tr("debug.alerts"),
        ];
        if self.alerts.is_empty() {
            lines.push(i18n::tr("debug.performanceNominal"));
        } else {
            lines.extend(self.alerts.iter().cloned());
        }
        lines.join("\n")
    }

    /// The glass line: `None` while the glass skin is off, "waiting" until a window completes.
    fn glass_line(&self) -> Option<String> {
        match (self.glass.reading, self.glass.count) {
            (Some((fps, latency)), _) => Some(i18n::tr_with(
                "debug.glassMetrics",
                &[
                    format!("{fps:.0}").as_str(),
                    format!("{latency:.1}").as_str(),
                ],
            )),
            (None, 0) => None,
            (None, _) => Some(i18n::tr("debug.glassWaiting")),
        }
    }

    fn net_text(&self) -> String {
        match self.net_rates {
            Some((down, up)) => format!("↓ {} ↑ {}", format_rate(down), format_rate(up)),
            None => "--".to_owned(),
        }
    }
}

/// Frame cadence from the render path (C# `UpdateFrameTimeMetrics`, `UpdateMeasuredFpsMetrics`).
#[derive(Default)]
struct FrameMeter {
    last_ms: Option<f64>,
    window_start_ms: Option<f64>,
    window_frames: u32,
    /// Smoothed frame interval in ms; `0` until the first interval.
    frame_time_ms: f64,
    /// Frames per second over the last complete window.
    fps: f64,
}

impl FrameMeter {
    fn record(&mut self, now: f64) {
        self.window_frames += 1;
        if let Some(last) = self.last_ms {
            let gap = now - last;
            if gap <= MAX_FRAME_GAP_MS {
                self.frame_time_ms = if self.frame_time_ms > 0.0 {
                    self.frame_time_ms * 0.8 + gap * 0.2
                } else {
                    gap
                };
            }
        }
        self.last_ms = Some(now);
        let start = *self.window_start_ms.get_or_insert(now);
        let elapsed = now - start;
        if elapsed >= FPS_WINDOW_MS {
            self.fps = (f64::from(self.window_frames) * SECOND_MS / elapsed).round();
            self.window_frames = 0;
            self.window_start_ms = Some(now);
        }
    }
}

/// Liquid Glass submissions and their latency (C# `UpdateGlassMetrics`).
#[derive(Default)]
struct GlassMeter {
    /// Submissions counted so far.
    count: u64,
    /// The open window: its start time and the submission count when it began.
    window: Option<(f64, u64)>,
    /// Latency of the newest submission in ms.
    latency_ms: f64,
    /// The last complete window as `(fps, latency_ms)`; `None` while waiting.
    reading: Option<(f64, f64)>,
}

impl GlassMeter {
    fn record(&mut self, now: f64, latency_ms: f64) {
        self.count += 1;
        self.latency_ms = latency_ms;
        let (start, base) = *self.window.get_or_insert((now, self.count - 1));
        let elapsed = now - start;
        if elapsed < GLASS_WINDOW_MS {
            return;
        }
        let fps = ((self.count - base) as f64 * SECOND_MS / elapsed).round();
        let latency = if fps > 0.0 {
            (self.latency_ms * 10.0).round() / 10.0
        } else {
            0.0
        };
        self.reading = Some((fps, latency));
        self.window = Some((now, self.count));
    }
}

/// The text the panel shows, built once per panel period.
struct Panel {
    left: String,
    right: String,
    badge: String,
    badge_color: Color,
}

#[cfg(windows)]
impl Panel {
    fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F) -> Result<()> {
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        cx.rounded_rect((area.left, area.top, width, height), 0.0, BACKDROP)?;
        let inset = INSET_DIP * cx.scale;
        let column = width / 2.0 - 2.0 * inset;
        let top = area.top + inset;
        let left_x = area.left + inset;
        let right_x = area.left + width / 2.0 + inset;
        wrapped(cx, &self.left, BODY, (left_x, top, column))?;
        let badge = wrapped(cx, &self.badge, self.badge_color, (right_x, top, column))?;
        wrapped(cx, &self.right, BODY, (right_x, top + badge, column))?;
        Ok(())
    }
}

#[cfg(windows)]
/// Draws `text` wrapped at `bounds` = `(x, y, width)` and returns the drawn height.
fn wrapped(cx: &DrawCx<'_>, text: &str, color: Color, bounds: (f32, f32, f32)) -> Result<f32> {
    let block = FitText {
        text,
        size: FONT_DIP * cx.scale,
        line_height: LINE_DIP * cx.scale,
        weight: Weight::Bold,
        color,
        centered: false,
    };
    cx.text_wrapped(&block, (bounds.0, bounds.1), bounds.2)
}

#[cfg(windows)]
/// The page with the HUD panel drawn over it.
struct Layer<'a> {
    page: &'a dyn Widget,
    session: &'a Session,
}

#[cfg(windows)]
impl Widget for Layer<'_> {
    fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<()> {
        self.page.draw(cx, area, time)?;
        match self.session.panel.as_ref() {
            Some(panel) => panel.draw(cx, area),
            None => Ok(()),
        }
    }

    fn draw_collapsed(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<()> {
        self.page.draw_collapsed(cx, area, time)
    }
}

fn health_badge(level: PerfHealthLevel) -> (String, Color) {
    match level {
        PerfHealthLevel::Nominal => (i18n::tr("debug.nominal"), NOMINAL),
        PerfHealthLevel::Warning => (i18n::tr("debug.warning"), WARNING),
        PerfHealthLevel::Critical => (i18n::tr("debug.critical"), CRITICAL),
    }
}

/// The newest alerts as `[CATEGORY] message`, newest first.
fn recent_alerts(monitor: &PerfMonitorHost) -> Vec<String> {
    monitor
        .get_logs(false)
        .iter()
        .rev()
        .take(ALERT_LINES)
        .map(|entry| format!("[{}] {}", entry.category, entry.message))
        .collect()
}

/// A byte rate in the largest unit that fits (C# `FormatRate`).
fn format_rate(bytes_per_sec: f64) -> String {
    const KIB: f64 = 1024.0;
    const MIB_RATE: f64 = KIB * 1024.0;
    let rate = bytes_per_sec.max(0.0);
    if rate >= MIB_RATE {
        format!("{:.1} MB/s", rate / MIB_RATE)
    } else if rate >= KIB {
        format!("{:.1} KB/s", rate / KIB)
    } else {
        format!("{rate:.0} B/s")
    }
}

fn fmt_mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / MIB)
}

fn fmt_gb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / GIB)
}

#[cfg(test)]
mod tests {
    use super::{FrameMeter, format_rate};

    #[test]
    fn rate_uses_the_largest_unit_that_fits() {
        assert_eq!(format_rate(512.0), "512 B/s");
        assert_eq!(format_rate(2048.0), "2.0 KB/s");
        assert_eq!(format_rate(3.0 * 1024.0 * 1024.0), "3.0 MB/s");
    }

    #[test]
    fn sixty_hertz_frames_measure_about_sixty_fps() {
        let mut meter = FrameMeter::default();
        for i in 0..=30 {
            meter.record(f64::from(i) * 1000.0 / 60.0);
        }
        assert!((meter.fps - 60.0).abs() <= 4.0, "fps {}", meter.fps);
        assert!((meter.frame_time_ms - 1000.0 / 60.0).abs() < 0.05);
    }
}
