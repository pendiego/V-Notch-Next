//! The system monitor in the media page's clock slot (C# `SystemMonitorWidgetContent`, `SystemMonitorPresenter` and
//! `SystemMonitorModule`): CPU and RAM values over 5 DIP bars, then the download and upload rates with their arrows.
//!
//! Sampling runs only while the widget is on screen (C# `UpdateSystemMonitorActivity`). The first sample primes the
//! CPU and network counters (C# `OnStart`), and a rate needs a second sample, so the values appear one second later.

use std::cell::{Cell, RefCell};

#[cfg(not(windows))]
use platform_stub::{sysmon_read_memory, sysmon_sample_cpu, sysmon_sample_network};
use vnotch_core::perf::SystemMonitorState;
#[cfg(windows)]
use vnotch_rust::sys::m03::{sysmon_read_memory, sysmon_sample_cpu, sysmon_sample_network};

use crate::easing::{Ease, Motion, now_ms};
use crate::flow::FlowText;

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

/// Sampling period in ms: under C#'s 1 s `SystemMonitorModule.TickInterval`, so a tick a moment early still samples.
const SAMPLE_MS: f64 = 900.0;
/// Bar change in ms: the C# `SetUsageBar` 550 ms cubic ease-out.
const BAR_MS: f64 = 550.0;
/// Smallest bar change, in percent, that animates.
const BAR_EPSILON: f64 = 0.05;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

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

    /// The texts `[cpu, ram, down, up]` and the CPU and RAM bar fills (0 to 1) at `now` (ms), for the Slint Media page.
    pub(crate) fn readout(&self, now: f64) -> ([String; 4], [f32; 2]) {
        let fill = |i: usize| narrow(self.bars[i].get().value(now).clamp(0.0, 100.0) / 100.0);
        (texts(self.stats.get()), [fill(0), fill(1)])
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
