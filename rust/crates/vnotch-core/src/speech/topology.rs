//! Pure CPU topology thread-count selection for on-device Whisper inference.

/// One physical processor core reported by the OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoreInfo {
    /// Higher values denote higher-performance cores on hybrid CPUs (for example, Intel P-cores vs E-cores).
    pub efficiency_class: u8,
    /// Number of logical processors (hardware threads) sharing this core.
    pub logical_count: u8,
}

/// Picks the optimal Whisper thread count for the physical CPU topology.
///
/// On homogeneous CPUs, one thread per physical core (capped at 12) avoids SMT contention and cross-CCD barrier
/// overhead. On hybrid CPUs (P+E cores), prefers P-cores when at least four are available so slower E-cores do
/// not stall ggml's parallel barriers. When `gpu_offload` is active, caps threads at 4 P-cores for mel spectrogram
/// and host scheduling overhead.
#[must_use]
pub fn optimal_cpu_threads(cores: &[CoreInfo], gpu_offload: bool) -> usize {
    if cores.is_empty() {
        return 4;
    }
    let max_class = cores.iter().map(|c| c.efficiency_class).max().unwrap_or(0);
    let min_class = cores.iter().map(|c| c.efficiency_class).min().unwrap_or(0);
    let physical = cores.len();
    let p_cores = cores
        .iter()
        .filter(|c| c.efficiency_class == max_class)
        .count();

    if gpu_offload {
        return p_cores.clamp(1, 4);
    }
    if max_class > min_class {
        if p_cores >= 4 {
            return p_cores.min(12);
        }
        return physical.min(8);
    }
    physical.clamp(1, 12)
}

/// Fallback thread count when per-core topology cannot be probed, given total logical processors.
#[must_use]
pub const fn fallback_cpu_threads(logical_processors: usize, gpu_offload: bool) -> usize {
    if gpu_offload {
        if logical_processors <= 1 {
            return 1;
        }
        if logical_processors >= 4 {
            return 4;
        }
        return logical_processors;
    }
    if logical_processors <= 1 {
        return 1;
    }
    let half = logical_processors / 2;
    if half < 1 {
        1
    } else if half > 8 {
        8
    } else {
        half
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn homogeneous(physical: usize, threads_per_core: u8) -> Vec<CoreInfo> {
        vec![
            CoreInfo {
                efficiency_class: 0,
                logical_count: threads_per_core,
            };
            physical
        ]
    }

    fn hybrid(p_cores: usize, e_cores: usize) -> Vec<CoreInfo> {
        let mut out = vec![
            CoreInfo {
                efficiency_class: 1,
                logical_count: 2,
            };
            p_cores
        ];
        out.extend(vec![
            CoreInfo {
                efficiency_class: 0,
                logical_count: 1,
            };
            e_cores
        ]);
        out
    }

    #[test]
    fn homogeneous_cpus_use_physical_cores_capped_at_twelve() {
        assert_eq!(optimal_cpu_threads(&homogeneous(4, 2), false), 4);
        assert_eq!(optimal_cpu_threads(&homogeneous(8, 2), false), 8);
        assert_eq!(optimal_cpu_threads(&homogeneous(16, 2), false), 12);
        assert_eq!(optimal_cpu_threads(&homogeneous(1, 1), false), 1);
        assert_eq!(optimal_cpu_threads(&[], false), 4);
    }

    #[test]
    fn hybrid_cpus_prefer_p_cores_unless_fewer_than_four() {
        assert_eq!(optimal_cpu_threads(&hybrid(6, 8), false), 6);
        assert_eq!(optimal_cpu_threads(&hybrid(8, 16), false), 8);
        assert_eq!(optimal_cpu_threads(&hybrid(2, 8), false), 8);
        assert_eq!(optimal_cpu_threads(&hybrid(2, 4), false), 6);
    }

    #[test]
    fn gpu_offload_caps_threads_at_four_p_cores() {
        assert_eq!(optimal_cpu_threads(&homogeneous(8, 2), true), 4);
        assert_eq!(optimal_cpu_threads(&hybrid(6, 8), true), 4);
        assert_eq!(optimal_cpu_threads(&hybrid(2, 8), true), 2);
        assert_eq!(optimal_cpu_threads(&homogeneous(1, 1), true), 1);
    }

    #[test]
    fn fallback_handles_small_and_large_counts() {
        assert_eq!(fallback_cpu_threads(0, false), 1);
        assert_eq!(fallback_cpu_threads(1, false), 1);
        assert_eq!(fallback_cpu_threads(8, false), 4);
        assert_eq!(fallback_cpu_threads(32, false), 8);
        assert_eq!(fallback_cpu_threads(1, true), 1);
        assert_eq!(fallback_cpu_threads(2, true), 2);
        assert_eq!(fallback_cpu_threads(16, true), 4);
    }
}
