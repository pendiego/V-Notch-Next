//! The system monitor in the media page's clock slot (C# `SystemMonitorWidgetContent`, `SystemMonitorPresenter` and
//! `SystemMonitorModule`): CPU and RAM values over 5 DIP bars, then the download and upload rates with their arrows.
//!
//! Sampling runs only while the widget is on screen (C# `UpdateSystemMonitorActivity`). The first sample primes the
//! CPU and network counters (C# `OnStart`), and a rate needs a second sample, so the values appear one second later.

use std::cell::{Cell, RefCell};

use vnotch_core::perf::SystemMonitorState;
#[cfg(windows)]
use vnotch_rust::sys::m03::{sysmon_read_memory, sysmon_sample_cpu, sysmon_sample_network};
#[cfg(not(windows))]
use platform_stub::{sysmon_read_memory, sysmon_sample_cpu, sysmon_sample_network};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

#[cfg(windows)]
use super::shell::text;
use crate::draw::{Color};
#[cfg(windows)]
use crate::draw::{Anchor};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::easing::{Ease, Motion, now_ms};
use crate::flow::{FlowText};
#[cfg(windows)]
use crate::flow::{Place};
#[cfg(windows)]
use crate::icons::Viewbox;
use crate::theme;

/// Linux stand-in for the Windows perf counters: no samples are available, so every read is unavailable.
#[cfg(not(windows))]
mod platform_stub {
    use vnotch_core::perf::{SystemMemoryInfo, SystemMonitorState};

    pub fn sysmon_sample_cpu(_state: &mut SystemMonitorState) -> f64 {
        0.0
    }

    pub fn sysmon_sample_network(_state: &mut SystemMonitorState) -> Result<(f64, f64), ()> {
        Err(())
    }

    pub fn sysmon_read_memory(_include_installed: bool) -> Result<SystemMemoryInfo, ()> {
        Err(())
    }
}

/// Sampling period in ms (C# `SystemMonitorModule.TickInterval`).
const SAMPLE_MS: f64 = 1000.0;
/// Bar change in ms: the C# `SetUsageBar` 550 ms cubic ease-out.
const BAR_MS: f64 = 550.0;
/// Smallest bar change, in percent, that animates.
const BAR_EPSILON: f64 = 0.05;
/// Column width in DIPs (C# `Grid Width="130"`).
const COLUMN: f32 = 130.0;
/// Height of a value row (13 pt value line) in DIPs.
const VALUE_LINE: f32 = 16.0;
/// Gap from the value row to the bar, and the bar's height.
const BAR_GAP: f32 = 5.0;
const BAR_HEIGHT: f32 = 4.0;
/// Gap under a value block (C# `StackPanel Margin="0,0,0,13"`).
const BLOCK_GAP: f32 = 13.0;
/// One value block: its row, bar and gap.
const BLOCK: f32 = VALUE_LINE + BAR_GAP + BAR_HEIGHT + BLOCK_GAP;
/// Height of the rate row.
const RATE_LINE: f32 = 13.0;
/// The whole column: two value blocks and the rate row.
const TOTAL: f32 = 2.0 * BLOCK + RATE_LINE;
/// Arrow side and the gap after it, in DIPs.
const ARROW: f32 = 11.0;
const ARROW_GAP: f32 = 4.0;
/// The download and upload arrows, on a 24 x 24 canvas (C# `Path` data).
const DOWN_ARROW: &str = "M12 21l-7-7h4V3h6v11h4z";
const UP_ARROW: &str = "M12 3l7 7h-4v11H9V10H5z";
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

const LABEL: Color = theme::INK_DIM;
const TRACK: Color = Color(255, 255, 255, 0x33);
const RATE: Color = Color(255, 255, 255, 0xE6);

/// What the Media page's widget slot tells its stats each tick: whether they are on screen, and whether motion is
/// reduced.
#[derive(Clone, Copy)]
pub struct Presence {
    /// Whether the widget is on screen.
    pub shown: bool,
    /// Whether motion is reduced (C# `AnimationConfig.ReduceMotion`).
    pub reduce_motion: bool,
}

/// The values of one sample (C# `SystemMonitorInfo`).
#[derive(Clone, Copy, Default)]
struct Stats {
    cpu: f64,
    ram_used: u64,
    ram_total: u64,
    ram_percent: f64,
    down: f64,
    up: f64,
}

/// The OS counters a shown widget keeps; dropped when the widget leaves the screen.
struct Sampler {
    cpu: SystemMonitorState,
    net: SystemMonitorState,
    /// Installed RAM in bytes, or the usable total when it is not reported (C# `_installedPhysicalBytes`).
    ram_total: u64,
    sampled_ms: f64,
}

impl Sampler {
    /// Primes the CPU and network counters, so the first rate has a previous sample (C# `OnStart`).
    fn start(now: f64) -> Self {
        let mut cpu = SystemMonitorState::default();
        let _ = sysmon_sample_cpu(&mut cpu);
        let mut net = SystemMonitorState::default();
        let _ = sysmon_sample_network(&mut net);
        let ram_total = sysmon_read_memory(true).map_or(0, |m| {
            if m.installed_physical > 0 {
                m.installed_physical
            } else {
                m.total_physical
            }
        });
        Self {
            cpu,
            net,
            ram_total,
            sampled_ms: now,
        }
    }

    fn sample(&mut self) -> Stats {
        let cpu = sysmon_sample_cpu(&mut self.cpu);
        let (down, up) = sysmon_sample_network(&mut self.net).unwrap_or_default();
        let (ram_used, ram_percent) = sysmon_read_memory(false).map_or((0, 0.0), |m| {
            (
                m.total_physical.saturating_sub(m.available_physical),
                f64::from(m.memory_load_percent),
            )
        });
        Stats {
            cpu,
            ram_used,
            ram_total: self.ram_total,
            ram_percent,
            down,
            up,
        }
    }
}

/// The system monitor widget: its sampler while it is on screen, and the values and motions it draws.
pub struct SystemMonitor {
    /// The counters; present only while the widget is on screen.
    sampler: RefCell<Option<Sampler>>,
    stats: Cell<Stats>,
    /// The CPU and RAM bar fills in percent, as `[cpu, ram]`.
    bars: [Cell<Motion>; 2],
    /// The rolling values, as `[cpu, ram, down, up]`.
    values: [FlowText; 4],
}

impl Default for SystemMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemMonitor {
    /// A widget with no sample yet: 0% CPU, no RAM figure and 0 B/s.
    #[must_use]
    pub fn new() -> Self {
        Self {
            sampler: RefCell::new(None),
            stats: Cell::new(Stats::default()),
            bars: std::array::from_fn(|_| Cell::new(Motion::at(0.0))),
            values: std::array::from_fn(|_| FlowText::default()),
        }
    }

    /// Samples when the widget is on screen and a second has passed (C# `SystemMonitorModule` tick). Off screen the
    /// counters are dropped, so nothing is sampled. Returns whether new values arrived.
    pub fn tick(&self, presence: Presence) -> bool {
        let Presence {
            shown: on_screen,
            reduce_motion,
        } = presence;
        if !on_screen {
            *self.sampler.borrow_mut() = None;
            return false;
        }
        let now = now_ms();
        let mut slot = self.sampler.borrow_mut();
        if slot.is_none() {
            *slot = Some(Sampler::start(now));
            return false;
        }
        let Some(sampler) = slot.as_mut() else {
            return false;
        };
        if now - sampler.sampled_ms < SAMPLE_MS {
            return false;
        }
        sampler.sampled_ms = now;
        let stats = sampler.sample();
        self.stats.set(stats);
        self.retarget(stats, now, reduce_motion);
        true
    }

    /// Moves the bars to the new values; a change under [`BAR_EPSILON`] keeps its bar still.
    fn retarget(&self, stats: Stats, now: f64, reduce_motion: bool) {
        for (cell, target) in self.bars.iter().zip([stats.cpu, stats.ram_percent]) {
            let target = target.clamp(0.0, 100.0);
            let mut bar = cell.get();
            if (bar.target() - target).abs() < BAR_EPSILON {
                continue;
            }
            if reduce_motion {
                bar.set(target);
            } else {
                bar.retarget(now, target, (BAR_MS, Ease::CubicOut));
            }
            cell.set(bar);
        }
    }

    /// Whether a bar or a rolling value is still moving at `now` (ms), so the owner keeps drawing frames.
    #[must_use]
    pub fn busy(&self, now: f64) -> bool {
        self.bars.iter().any(|bar| !bar.get().done(now)) || self.values.iter().any(FlowText::busy)
    }

    /// The texts `[cpu, ram, down, up]` and the CPU and RAM bar fills (0 to 1) at `now` (ms), for the Slint Media page.
    pub(crate) fn readout(&self, now: f64) -> ([String; 4], [f32; 2]) {
        let fill = |i: usize| narrow(self.bars[i].get().value(now).clamp(0.0, 100.0) / 100.0);
        (texts(self.stats.get()), [fill(0), fill(1)])
    }

    /// Draws the widget into `column` (window pixels), centred vertically.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    #[cfg(windows)]
    pub fn draw(&self, cx: &DrawCx<'_>, column: D2D_RECT_F) -> Result<()> {
        let frame = Frame::centered(cx, column, TOTAL);
        let [cpu, ram, down, up] = texts(self.stats.get());
        self.value_block(
            cx,
            frame,
            &Block {
                top: 0.0,
                index: 0,
                label: "CPU",
                value: &cpu,
            },
        )?;
        self.value_block(
            cx,
            frame,
            &Block {
                top: BLOCK,
                index: 1,
                label: "RAM",
                value: &ram,
            },
        )?;
        self.draw_rates(cx, frame, (&down, &up))
    }

    /// The two rates on the bottom row: download under the left column, upload under the right.
    #[cfg(windows)]
    fn draw_rates(&self, cx: &DrawCx<'_>, frame: Frame, (down, up): (&str, &str)) -> Result<()> {
        let y = 2.0 * BLOCK + RATE_LINE / 2.0;
        self.rate(
            cx,
            frame,
            &Rate {
                x: 0.0,
                y,
                arrow: DOWN_ARROW,
                index: 2,
                text: down,
            },
        )?;
        self.rate(
            cx,
            frame,
            &Rate {
                x: COLUMN / 2.0,
                y,
                arrow: UP_ARROW,
                index: 3,
                text: up,
            },
        )
    }

    /// One value block: the label and value on the top row, and the bar under them.
    #[cfg(windows)]
    fn value_block(&self, cx: &DrawCx<'_>, frame: Frame, block: &Block<'_>) -> Result<()> {
        let label = text(block.label, 10.5, LABEL, cx);
        cx.text_anchored(
            &label,
            frame.px(0.0, block.top + VALUE_LINE - 6.3),
            Anchor::Left,
        )?;
        let value = text(block.value, 13.0, Color::WHITE, cx);
        let at = frame.px(COLUMN, block.top + VALUE_LINE - 8.0);
        self.values[block.index].show(
            cx,
            &value,
            Place {
                at,
                anchor: Anchor::Right,
            },
        )?;
        let bar_top = block.top + VALUE_LINE + BAR_GAP;
        let radius = frame.dip(BAR_HEIGHT / 2.0);
        cx.rounded_rect(
            frame.rect(0.0, bar_top, (COLUMN, BAR_HEIGHT)),
            radius,
            TRACK,
        )?;
        let shown = self.bars[block.index]
            .get()
            .value(now_ms())
            .clamp(0.0, 100.0);
        let width = narrow(f64::from(COLUMN) * shown / 100.0);
        if width > 0.0 {
            let fill = frame.rect(0.0, bar_top, (width, BAR_HEIGHT));
            cx.rounded_rect(fill, radius, theme::accent())?;
        }
        Ok(())
    }

    /// One rate: its arrow, then its value.
    #[cfg(windows)]
    fn rate(&self, cx: &DrawCx<'_>, frame: Frame, rate: &Rate<'_>) -> Result<()> {
        let arrow = Viewbox {
            canvas: (24.0, 24.0),
            dest: frame.rect(rate.x, rate.y - ARROW / 2.0, (ARROW, ARROW)),
        };
        cx.icon_canvas(rate.arrow, &arrow, RATE)?;
        let value = text(rate.text, 10.5, RATE, cx);
        let at = frame.px(rate.x + ARROW + ARROW_GAP, rate.y);
        self.values[rate.index].show(
            cx,
            &value,
            Place {
                at,
                anchor: Anchor::Left,
            },
        )
    }
}

/// The texts `[cpu, ram, down, up]` of `stats`: `12%`, `7.9 / 31.9 GB` (a dash before the first sample), and the rates.
fn texts(stats: Stats) -> [String; 4] {
    let ram = if stats.ram_total > 0 {
        format!(
            "{} / {} GB",
            gigabytes(stats.ram_used),
            gigabytes(stats.ram_total)
        )
    } else {
        "\u{2014}".to_owned()
    };
    [
        format!("{}%", stats.cpu.round_ties_even()),
        ram,
        rate_text(stats.down),
        rate_text(stats.up),
    ]
}

/// One value block: `top` DIPs down the column, showing `value` under `label`; `index` picks its bar and value.
struct Block<'a> {
    top: f32,
    index: usize,
    label: &'static str,
    value: &'a str,
}

/// One rate, centred at `(x, y)` DIPs with its arrow before the text.
struct Rate<'a> {
    x: f32,
    y: f32,
    arrow: &'static str,
    index: usize,
    text: &'a str,
}

/// Top-left and scale of the widget's content, in window pixels.
#[derive(Clone, Copy)]
struct Frame {
    x: f32,
    y: f32,
    scale: f32,
}

impl Frame {
    /// The frame whose `height` DIPs of content are centred vertically in `column`.
    #[cfg(windows)]
    fn centered(cx: &DrawCx<'_>, column: D2D_RECT_F, height: f32) -> Self {
        let y = column.top + (column.bottom - column.top - height * cx.scale) / 2.0;
        Self {
            x: column.left,
            y,
            scale: cx.scale,
        }
    }

    /// Window pixels of the DIP point `(x, y)`.
    fn px(self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.scale, self.y + y * self.scale)
    }

    /// Window pixels of the DIP rectangle `(x, y, width, height)`, as `(left, top, width, height)`.
    fn rect(self, x: f32, y: f32, (width, height): (f32, f32)) -> (f32, f32, f32, f32) {
        let (left, top) = self.px(x, y);
        (left, top, width * self.scale, height * self.scale)
    }

    /// A DIP length in window pixels.
    fn dip(self, value: f32) -> f32 {
        value * self.scale
    }
}

/// Narrows a computed geometry value to `f32`; widths here are bounded by the column.
#[allow(
    clippy::cast_possible_truncation,
    reason = "geometry in DIPs is bounded by the column and fits in f32"
)]
fn narrow(value: f64) -> f32 {
    value as f32
}

/// `FormatGb`: a byte count as GiB with one decimal.
#[allow(
    clippy::cast_precision_loss,
    reason = "RAM byte counts keep the precision one decimal of GiB needs"
)]
fn gigabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / GIB)
}

/// `FormatRate`: bytes per second in the largest unit that keeps the value at or above one.
fn rate_text(bytes_per_sec: f64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    let bytes = bytes_per_sec.max(0.0);
    if bytes >= MB {
        format!("{:.1} MB/s", bytes / MB)
    } else if bytes >= KB {
        format!("{:.1} KB/s", bytes / KB)
    } else {
        format!("{bytes:.0} B/s")
    }
}
