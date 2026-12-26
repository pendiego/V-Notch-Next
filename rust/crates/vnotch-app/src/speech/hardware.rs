//! Windows CPU topology and Vulkan GPU probing for voice typing.

use std::ffi::{c_char, c_void};
use std::io::{Read, Write};
use std::mem::{offset_of, size_of};
use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::ptr::{null, null_mut};
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::speech::topology::{CoreInfo, fallback_cpu_threads, optimal_cpu_threads};
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, FreeLibrary, GetLastError, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::SystemInformation::{
    GROUP_AFFINITY, GetLogicalProcessorInformationEx, RelationProcessorCore,
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows_sys::Win32::System::Threading::{
    IsProcessorFeaturePresent, PF_AVX2_INSTRUCTIONS_AVAILABLE,
};

use super::transcribe;
use crate::log;

/// A hardware Vulkan 1.2+ GPU adapter usable by `ggml-vulkan`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VulkanGpu {
    pub(super) name: String,
    pub(super) discrete: bool,
}

pub(super) fn cpu_threads(gpu_offload: bool) -> usize {
    if let Some(cores) = probe_cores() {
        optimal_cpu_threads(&cores, gpu_offload)
    } else {
        let logical = thread::available_parallelism().map_or(4, usize::from);
        fallback_cpu_threads(logical, gpu_offload)
    }
}

/// Whether the CPU supports AVX2, required by the prebuilt `Whisper.net.Runtime.Vulkan` CPU DLL.
pub(super) fn cpu_supports_avx2() -> bool {
    // SAFETY: `IsProcessorFeaturePresent` takes a constant feature identifier and has no preconditions.
    unsafe { IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE) != 0 }
}

/// The argument that makes this exe print its Vulkan GPU and exit.
pub(crate) const PROBE_FLAG: &str = "--speech-gpu-probe";
/// How long the probe process may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Best hardware Vulkan 1.2+ GPU when both a GPU and an AVX2-capable CPU are present, probed once in a process of its
/// own: loading Vulkan maps the GPU vendor's driver DLLs, which never unload.
pub(super) fn has_vulkan_gpu() -> Option<VulkanGpu> {
    static GPU: LazyLock<Option<VulkanGpu>> = LazyLock::new(|| {
        if !cpu_supports_avx2() {
            return None;
        }
        query_probe().unwrap_or_else(|e| {
            log::error("SPEECH", &format!("GPU probe failed: {e}"));
            None
        })
    });
    GPU.clone()
}

/// The probe process: prints `1<TAB>name` for a discrete GPU, `0<TAB>name` for another, nothing without one.
pub(crate) fn run_probe() -> ExitCode {
    if let Some(gpu) = detect_vulkan_gpu() {
        // A closed pipe only means nobody waits for the answer any more.
        let (kind, name) = (u8::from(gpu.discrete), gpu.name);
        let _ = writeln!(std::io::stdout(), "{kind}\t{name}");
    }
    ExitCode::SUCCESS
}

fn parse_probe(line: &str) -> Option<VulkanGpu> {
    let (discrete, name) = line.split_once('\t')?;
    let discrete = match discrete {
        "1" => true,
        "0" => false,
        _ => return None,
    };
    Some(VulkanGpu {
        name: name.to_owned(),
        discrete,
    })
}

fn query_probe() -> Result<Option<VulkanGpu>, String> {
    let mut child = Command::new(transcribe::worker_exe().map_err(str::to_owned)?)
        .arg(PROBE_FLAG)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("not started: {e}"))?;
    let deadline = Instant::now() + PROBE_TIMEOUT;
    // One short line fits the pipe buffer, so waiting before reading cannot block the child.
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            waited => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("no answer: {waited:?}"));
            }
        }
    };
    if !status.success() {
        return Err(format!("exited with {status}"));
    }
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout
            .read_to_string(&mut out)
            .map_err(|e| format!("unreadable: {e}"))?;
    }
    let line = out.trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        return Ok(None);
    }
    parse_probe(line)
        .map(Some)
        .ok_or_else(|| format!("unexpected output {line:?}"))
}

fn probe_cores() -> Option<Vec<CoreInfo>> {
    let mut bytes = 0u32;
    // SAFETY: Null buffer queries the required byte length into `bytes`.
    let first = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, null_mut(), &raw mut bytes) };
    // SAFETY: `GetLastError` reads thread-local last error set by the Win32 call above.
    if first != 0 || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER || bytes == 0 {
        return None;
    }
    let words = (bytes as usize).div_ceil(size_of::<u64>());
    let mut buf = vec![0u64; words];
    let mut len = u32::try_from(buf.len() * size_of::<u64>()).ok()?;
    // SAFETY: `buf` is 8-byte aligned and writable for `len` bytes.
    let ok = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buf.as_mut_ptr().cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>(),
            &raw mut len,
        )
    };
    if ok == 0 {
        return None;
    }
    let valid_bytes = (len as usize).min(buf.len() * size_of::<u64>());
    // SAFETY: `buf` is initialized for `valid_bytes` bytes.
    let valid = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), valid_bytes) };
    parse_cores_buffer(valid)
}

fn parse_cores_buffer(valid: &[u8]) -> Option<Vec<CoreInfo>> {
    let raw = valid.as_ptr();
    let header_size = size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    let mask_base_offset = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous)
        + offset_of!(
            windows_sys::Win32::System::SystemInformation::PROCESSOR_RELATIONSHIP,
            GroupMask
        );

    let mut cores = Vec::new();
    let mut offset = 0usize;
    while offset + header_size <= valid.len() {
        // SAFETY: `offset + header_size <= valid.len()` and `read_unaligned` handles arbitrary record sizes.
        let record = unsafe {
            raw.add(offset)
                .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()
                .read_unaligned()
        };
        let record_size = record.Size as usize;
        if record_size < header_size || offset + record_size > valid.len() {
            break;
        }
        if record.Relationship == RelationProcessorCore {
            cores.push(parse_processor_record(
                &valid[offset..offset + record_size],
                mask_base_offset,
                record,
            ));
        }
        offset += record_size;
    }
    (!cores.is_empty()).then_some(cores)
}

fn parse_processor_record(
    record_bytes: &[u8],
    mask_base_offset: usize,
    record: SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
) -> CoreInfo {
    // SAFETY: `Relationship == RelationProcessorCore` selects the `Processor` union variant.
    let proc_info = unsafe { record.Anonymous.Processor };
    let group_count = usize::from(proc_info.GroupCount);
    let masks_bytes = group_count.saturating_mul(size_of::<GROUP_AFFINITY>());
    let mut logical = 0u32;
    if mask_base_offset + masks_bytes <= record_bytes.len() {
        let base = record_bytes.as_ptr();
        for g in 0..group_count {
            let g_off = mask_base_offset + g * size_of::<GROUP_AFFINITY>();
            // SAFETY: `g_off + size_of::<GROUP_AFFINITY>() <= record_bytes.len()`.
            let affinity = unsafe { base.add(g_off).cast::<GROUP_AFFINITY>().read_unaligned() };
            logical = logical.saturating_add(affinity.Mask.count_ones());
        }
    }
    CoreInfo {
        efficiency_class: proc_info.EfficiencyClass,
        logical_count: u8::try_from(logical.max(1)).unwrap_or(u8::MAX),
    }
}

const VK_SUCCESS: i32 = 0;
const VK_INCOMPLETE: i32 = 5;
const VK_STRUCTURE_TYPE_APPLICATION_INFO: u32 = 0;
const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: u32 = 1;
const VK_API_VERSION_1_2: u32 = (1 << 22) | (2 << 12);
const VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU: u32 = 1;
const VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU: u32 = 2;

#[repr(C)]
struct VkApplicationInfo {
    s_type: u32,
    p_next: *const c_void,
    p_application_name: *const c_char,
    application_version: u32,
    p_engine_name: *const c_char,
    engine_version: u32,
    api_version: u32,
}

#[repr(C)]
struct VkInstanceCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: u32,
    p_application_info: *const VkApplicationInfo,
    enabled_layer_count: u32,
    pp_enabled_layer_names: *const *const c_char,
    enabled_extension_count: u32,
    pp_enabled_extension_names: *const *const c_char,
}

#[repr(C)]
struct VkPhysicalDevicePropertiesBuf {
    api_version: u32,
    driver_version: u32,
    vendor_id: u32,
    device_id: u32,
    device_type: u32,
    device_name: [u8; 256],
    _tail: [u64; 100],
}

type VkGetInstanceProcAddrFn =
    unsafe extern "system" fn(*mut c_void, *const c_char) -> *const c_void;
type VkCreateInstanceFn =
    unsafe extern "system" fn(*const VkInstanceCreateInfo, *const c_void, *mut *mut c_void) -> i32;
type VkDestroyInstanceFn = unsafe extern "system" fn(*mut c_void, *const c_void);
type VkEnumeratePhysicalDevicesFn =
    unsafe extern "system" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
type VkGetPhysicalDevicePropertiesFn =
    unsafe extern "system" fn(*mut c_void, *mut VkPhysicalDevicePropertiesBuf);

struct LoadedDll(HMODULE);

impl Drop for LoadedDll {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a non-null handle returned by `LoadLibraryExW` and is freed once.
        unsafe { FreeLibrary(self.0) };
    }
}

struct VkInstanceGuard {
    handle: *mut c_void,
    destroy: VkDestroyInstanceFn,
}

impl Drop for VkInstanceGuard {
    fn drop(&mut self) {
        // SAFETY: `self.handle` was created by `vkCreateInstance` and has no live child objects.
        unsafe { (self.destroy)(self.handle, null()) };
    }
}

/// Looks up a NUL-terminated export in `lib` as function pointer `T`.
///
/// # Safety
/// `T` must match the real C ABI signature of `name`.
unsafe fn dll_sym<T: Copy>(lib: HMODULE, name: &'static [u8]) -> Option<T> {
    debug_assert!(name.ends_with(b"\0"));
    // SAFETY: `lib` is a live module handle and `name` is NUL-terminated.
    let proc = unsafe { GetProcAddress(lib, name.as_ptr()) }?;
    // SAFETY: Both are pointer-sized function pointers; caller guarantees signature match.
    Some(unsafe { std::mem::transmute_copy::<_, T>(&proc) })
}

/// Looks up a NUL-terminated Vulkan function via `vkGetInstanceProcAddr` as `T`.
///
/// # Safety
/// `T` must match the real Vulkan C ABI signature of `name`.
unsafe fn vk_sym<T: Copy>(
    get_proc: VkGetInstanceProcAddrFn,
    instance: *mut c_void,
    name: &'static [u8],
) -> Option<T> {
    debug_assert!(name.ends_with(b"\0"));
    // SAFETY: `name` is NUL-terminated; `instance` is null (global) or a live `VkInstance`.
    let proc = unsafe { get_proc(instance, name.as_ptr().cast()) };
    if proc.is_null() {
        return None;
    }
    // SAFETY: Both are pointer-sized function pointers; caller guarantees signature match.
    Some(unsafe { std::mem::transmute_copy::<_, T>(&proc) })
}

/// Probes `vulkan-1.dll` in `System32` for a Vulkan 1.2+ hardware GPU (preferring discrete over integrated).
pub(super) fn detect_vulkan_gpu() -> Option<VulkanGpu> {
    let dll_name: Vec<u16> = "vulkan-1.dll\0".encode_utf16().collect();
    // SAFETY: NUL-terminated wide string; `LOAD_LIBRARY_SEARCH_SYSTEM32` avoids DLL planting.
    let handle = unsafe { LoadLibraryExW(dll_name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if handle.is_null() {
        return None;
    }
    let _dll = LoadedDll(handle);
    // SAFETY: Signature matches Vulkan `vkGetInstanceProcAddr`.
    let get_proc: VkGetInstanceProcAddrFn = unsafe { dll_sym(handle, b"vkGetInstanceProcAddr\0") }?;
    let guard = create_vulkan_instance(get_proc)?;
    let devices = enumerate_vulkan_devices(get_proc, guard.handle)?;
    // SAFETY: Signature matches Vulkan 1.0 `vkGetPhysicalDeviceProperties`.
    let get_props: VkGetPhysicalDevicePropertiesFn =
        unsafe { vk_sym(get_proc, guard.handle, b"vkGetPhysicalDeviceProperties\0") }?;
    pick_vulkan_gpu(&devices, get_props)
}

fn create_vulkan_instance(get_proc: VkGetInstanceProcAddrFn) -> Option<VkInstanceGuard> {
    // SAFETY: Signature matches Vulkan 1.0 `vkCreateInstance`.
    let create_instance: VkCreateInstanceFn =
        unsafe { vk_sym(get_proc, null_mut(), b"vkCreateInstance\0") }?;
    let app_info = VkApplicationInfo {
        s_type: VK_STRUCTURE_TYPE_APPLICATION_INFO,
        p_next: null(),
        p_application_name: c"V-Notch".as_ptr(),
        application_version: 1,
        p_engine_name: c"V-Notch".as_ptr(),
        engine_version: 1,
        api_version: VK_API_VERSION_1_2,
    };
    let create_info = VkInstanceCreateInfo {
        s_type: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
        p_next: null(),
        flags: 0,
        p_application_info: &raw const app_info,
        enabled_layer_count: 0,
        pp_enabled_layer_names: null(),
        enabled_extension_count: 0,
        pp_enabled_extension_names: null(),
    };
    let mut instance: *mut c_void = null_mut();
    // SAFETY: `create_info` and `instance` are valid for the duration of the call.
    if unsafe { create_instance(&raw const create_info, null(), &raw mut instance) } != VK_SUCCESS
        || instance.is_null()
    {
        return None;
    }
    // SAFETY: Signature matches Vulkan 1.0 `vkDestroyInstance`.
    let destroy = unsafe { vk_sym::<VkDestroyInstanceFn>(get_proc, instance, b"vkDestroyInstance\0") }?;
    Some(VkInstanceGuard {
        handle: instance,
        destroy,
    })
}

fn enumerate_vulkan_devices(
    get_proc: VkGetInstanceProcAddrFn,
    instance: *mut c_void,
) -> Option<Vec<*mut c_void>> {
    // SAFETY: Signature matches Vulkan 1.0 `vkEnumeratePhysicalDevices`.
    let enumerate: VkEnumeratePhysicalDevicesFn =
        unsafe { vk_sym(get_proc, instance, b"vkEnumeratePhysicalDevices\0") }?;
    let mut count = 0u32;
    // SAFETY: Null devices array queries device count.
    let res = unsafe { enumerate(instance, &raw mut count, null_mut()) };
    if (res != VK_SUCCESS && res != VK_INCOMPLETE) || count == 0 {
        return None;
    }
    let mut devices = vec![null_mut(); count as usize];
    // SAFETY: `devices` has capacity for `count` handles.
    let res = unsafe { enumerate(instance, &raw mut count, devices.as_mut_ptr()) };
    if res != VK_SUCCESS && res != VK_INCOMPLETE {
        return None;
    }
    devices.truncate(count as usize);
    Some(devices)
}

fn pick_vulkan_gpu(
    devices: &[*mut c_void],
    get_props: VkGetPhysicalDevicePropertiesFn,
) -> Option<VulkanGpu> {
    let mut best: Option<VulkanGpu> = None;
    for &dev in devices {
        let Some(candidate) = inspect_vulkan_device(dev, get_props) else {
            continue;
        };
        if best.as_ref().is_none_or(|b| candidate.discrete && !b.discrete) {
            best = Some(candidate);
        }
    }
    best
}

fn inspect_vulkan_device(
    dev: *mut c_void,
    get_props: VkGetPhysicalDevicePropertiesFn,
) -> Option<VulkanGpu> {
    if dev.is_null() {
        return None;
    }
    // SAFETY: `VkPhysicalDevicePropertiesBuf` is plain-data and larger than `VkPhysicalDeviceProperties`.
    let mut props: VkPhysicalDevicePropertiesBuf = unsafe { std::mem::zeroed() };
    // SAFETY: `dev` is a live physical device from `instance`.
    unsafe { get_props(dev, &raw mut props) };
    if props.api_version < VK_API_VERSION_1_2 {
        return None;
    }
    let discrete = match props.device_type {
        VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU => true,
        VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU => false,
        _ => return None,
    };
    let end = props
        .device_name
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(props.device_name.len());
    let name = String::from_utf8_lossy(&props.device_name[..end])
        .trim()
        .to_owned();
    let lower = name.to_ascii_lowercase();
    if lower.contains("llvmpipe")
        || lower.contains("swiftshader")
        || lower.contains("microsoft basic")
    {
        return None;
    }
    Some(VulkanGpu { name, discrete })
}

#[cfg(test)]
mod probe_tests {
    use super::*;

    #[test]
    fn the_probe_line_names_the_gpu_and_its_kind() {
        let gpu = parse_probe("1\tNVIDIA GeForce RTX 5060").unwrap();
        assert_eq!(gpu.name, "NVIDIA GeForce RTX 5060");
        assert!(gpu.discrete);
        assert!(!parse_probe("0\tIntel Arc").unwrap().discrete);
        assert_eq!(parse_probe(""), None);
        assert_eq!(parse_probe("x"), None);
    }
}
