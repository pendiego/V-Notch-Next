//! CPU, memory, GPU and network readings for the Controls page. The readers are the ones the Media page's system
//! monitor uses (`sysmon_*` and the PDH GPU sampler); the first CPU and network samples only prime the counters, so a
//! rate appears on the second call.

#[cfg(windows)]
use vnotch_core::perf::SystemMonitorState;
#[cfg(windows)]
use vnotch_rust::sys::m03::{
    PdhGpuSampler, sysmon_read_memory, sysmon_sample_cpu, sysmon_sample_network,
};

/// One set of readings. Percentages are `0..=100`; rates are bytes per second.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Metrics {
    /// Processor utilisation in percent.
    pub cpu: f64,
    /// Physical memory in use, in percent.
    pub memory: f64,
    /// GPU utilisation in percent across the 3D, compute and VR engines.
    pub gpu: f64,
    /// Download rate in bytes per second.
    pub down: f64,
    /// Upload rate in bytes per second.
    pub up: f64,
}

/// Linux has no CPU, memory, GPU or network counters, so every reading is zero.
#[cfg(not(windows))]
pub struct Sampler;

#[cfg(not(windows))]
impl Sampler {
    /// Nothing to prime on this platform.
    #[must_use]
    pub fn start() -> Self {
        Self
    }

    /// Reads zeros for every metric.
    pub fn sample(&mut self) -> Metrics {
        Metrics::default()
    }
}

/// The counters a running sampler keeps; dropped when the page leaves the screen.
#[cfg(windows)]
pub struct Sampler {
    cpu: SystemMonitorState,
    net: SystemMonitorState,
    gpu: PdhGpuSampler,
}

#[cfg(windows)]
impl Sampler {
    /// Primes the CPU and network counters, so the first [`Self::sample`] has a previous reading to difference.
    #[must_use]
    pub fn start() -> Self {
        let mut cpu = SystemMonitorState::default();
        let _ = sysmon_sample_cpu(&mut cpu);
        let mut net = SystemMonitorState::default();
        let _ = sysmon_sample_network(&mut net);
        let mut gpu = PdhGpuSampler::new();
        let _ = gpu.sample();
        Self { cpu, net, gpu }
    }

    /// Reads every metric once.
    pub fn sample(&mut self) -> Metrics {
        let cpu = sysmon_sample_cpu(&mut self.cpu);
        let (down, up) = sysmon_sample_network(&mut self.net).unwrap_or_default();
        let memory = sysmon_read_memory(false).map_or(0.0, |m| f64::from(m.memory_load_percent));
        let (_, gpu) = self.gpu.sample();
        Metrics {
            cpu,
            memory,
            gpu,
            down,
            up,
        }
    }
}

/// A byte rate as `B/s`, `KB/s` or `MB/s` with one decimal past bytes.
#[must_use]
pub fn format_rate(bytes_per_second: f64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    if bytes_per_second < KIB {
        format!("{bytes_per_second:.0} B/s")
    } else if bytes_per_second < MIB {
        format!("{:.1} KB/s", bytes_per_second / KIB)
    } else {
        format!("{:.1} MB/s", bytes_per_second / MIB)
    }
}

#[cfg(test)]
mod tests {
    use super::format_rate;

    #[test]
    fn rates_pick_the_unit_by_size() {
        assert_eq!(format_rate(0.0), "0 B/s");
        assert_eq!(format_rate(900.0), "900 B/s");
        assert_eq!(format_rate(1536.0), "1.5 KB/s");
        assert_eq!(format_rate(3.0 * 1024.0 * 1024.0), "3.0 MB/s");
    }
}
