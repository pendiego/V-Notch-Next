//! Picks the speech engine: `OpenVINO` on an Intel NPU, Vulkan on a hardware GPU, or whisper.cpp on the CPU.

use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use vnotch_core::speech::Backend;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_PRESENT, SP_DEVINFO_DATA, SPDRP_HARDWAREID, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceRegistryPropertyW,
};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::core::GUID;

use super::hardware;
use crate::log;

/// Setup class of compute accelerators, where Windows lists the Intel NPU ("Intel(R) AI Boost").
const COMPUTE_ACCELERATOR: GUID = GUID {
    data1: 0xf01a_9d53,
    data2: 0x3ff6,
    data3: 0x48d2,
    data4: [0x9f, 0x97, 0xc8, 0xa7, 0x00, 0x4b, 0xe1, 0x0c],
};
/// PCI vendor id of Intel inside a hardware id.
const INTEL: &str = "VEN_8086";

/// The engine voice typing uses on this PC, decided once.
/// `VNOTCH_SPEECH_BACKEND=openvino|vulkan|whisper|cpu` overrides it.
pub(super) fn detect() -> Backend {
    static BACKEND: OnceLock<Backend> = OnceLock::new();
    *BACKEND.get_or_init(|| {
        let picked = match std::env::var("VNOTCH_SPEECH_BACKEND").as_deref() {
            Ok("whisper" | "cpu") => Backend::WhisperCpp,
            Ok("vulkan") => Backend::WhisperVulkan,
            Ok("openvino") => Backend::OpenVino,
            _ if has_intel_npu() => Backend::OpenVino,
            _ if let Some(gpu) = hardware::has_vulkan_gpu() => {
                log::info(
                    "SPEECH",
                    &format!(
                        "selected WhisperVulkan backend for {} (discrete={})",
                        gpu.name, gpu.discrete
                    ),
                );
                return Backend::WhisperVulkan;
            }
            _ => Backend::WhisperCpp,
        };
        log::info("SPEECH", &format!("selected speech backend: {picked:?}"));
        picked
    })
}

/// The ggml engine for a user-provided model file: Vulkan on a hardware GPU, else whisper.cpp on the CPU;
/// never OpenVINO, which only runs its own converted models.
pub(super) fn ggml() -> Backend {
    match detect() {
        Backend::OpenVino if hardware::has_vulkan_gpu().is_some() => Backend::WhisperVulkan,
        Backend::OpenVino => Backend::WhisperCpp,
        other => other,
    }
}

/// Whether a present compute accelerator has an Intel hardware id.
fn has_intel_npu() -> bool {
    let class = COMPUTE_ACCELERATOR;
    // SAFETY: valid class GUID pointer; null enumerator and parent window are allowed by the API.
    let set = unsafe { SetupDiGetClassDevsW(&raw const class, null(), null_mut(), DIGCF_PRESENT) };
    if set == INVALID_HANDLE_VALUE as isize {
        return false;
    }
    let mut found = false;
    let mut index = 0;
    loop {
        // SAFETY: zeroed plain-data struct whose `cbSize` is set as the API requires.
        let mut info: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
        info.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        // SAFETY: `set` is a live device info set and `info` is initialised.
        if unsafe { SetupDiEnumDeviceInfo(set, index, &raw mut info) } == 0 {
            break;
        }
        index += 1;
        let mut buf = vec![0u8; 2048];
        // SAFETY: `buf` is writable for the length passed; the optional type and size outputs may be null.
        let ok = unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                set,
                &raw const info,
                SPDRP_HARDWAREID,
                null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                null_mut(),
            )
        };
        if ok != 0 {
            let wide: Vec<u16> = buf
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            if String::from_utf16_lossy(&wide).contains(INTEL) {
                found = true;
                break;
            }
        }
    }
    // SAFETY: `set` was returned by `SetupDiGetClassDevsW` and is destroyed once.
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    found
}
