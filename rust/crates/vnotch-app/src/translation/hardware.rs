//! The PC's RAM, dedicated video memory and processor count, for the recommended model and the
//! low-memory hint of the model list (C# `TranslationHardware`).

use std::sync::OnceLock;

use vnotch_core::translation::{hardware_fits, recommended_model_id};
#[cfg(windows)]
use vnotch_rust::sys::m03::perf::find_best_gpu_adapter;
#[cfg(windows)]
use vnotch_rust::sys::m11::detect_system_ram_gib;

const BYTES_PER_GIB: f64 = 1_073_741_824.0;

/// What the translation models are sized against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hardware {
    /// Installed physical memory in GiB.
    pub ram_gib: f64,
    /// Dedicated video memory of the best adapter in GiB; `0` without a hardware adapter.
    pub vram_gib: f64,
    /// Logical processors.
    pub logical_processors: i32,
}

impl Hardware {
    #[cfg(windows)]
    fn detect() -> Self {
        let vram = find_best_gpu_adapter().map_or(0, |(_, bytes)| bytes);
        Self {
            ram_gib: detect_system_ram_gib(),
            vram_gib: vram as f64 / BYTES_PER_GIB,
            logical_processors: std::thread::available_parallelism()
                .map_or(1, |n| i32::try_from(n.get()).unwrap_or(i32::MAX)),
        }
    }

    /// Linux: the hardware probe is not ported, so no memory is reported and no model is recommended.
    #[cfg(not(windows))]
    fn detect() -> Self {
        Self {
            ram_gib: 0.0,
            vram_gib: 0.0,
            logical_processors: std::thread::available_parallelism()
                .map_or(1, |n| i32::try_from(n.get()).unwrap_or(i32::MAX)),
        }
    }

    /// The catalog model suited to this PC, `None` below the smallest model's memory.
    #[must_use]
    pub fn recommended(&self) -> Option<&'static str> {
        recommended_model_id(self.ram_gib, self.vram_gib, self.logical_processors)
    }

    /// Whether the installed RAM meets a model's suggested minimum.
    #[must_use]
    pub fn fits(&self, minimum_ram_gib: i32) -> bool {
        hardware_fits(self.ram_gib, minimum_ram_gib)
    }
}

/// The hardware of this PC, probed on first use.
#[must_use]
pub fn current() -> Hardware {
    static DETECTED: OnceLock<Hardware> = OnceLock::new();
    *DETECTED.get_or_init(Hardware::detect)
}
