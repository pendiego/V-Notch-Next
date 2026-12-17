//! The Whisper speech worker: `vnotch.exe --speech-worker-whisper <runtime_dir> <model_path> <language> <gpu|cpu> <threads>`.
//!
//! Runs in a separate process so a failing GPU driver cannot crash the shell, and so the model loads into RAM/VRAM
//! while the user is still talking. Protocol matches the `OpenVINO` worker: prints `ready <DEVICE>\n` once loaded,
//! then answers requests from stdin (a kind byte, 0 partial or 1 final, a `u32` LE sample count and that many `f32`
//! LE samples, 16 kHz mono) with the UTF-8 transcript as one line; the final request makes it exit 0. EOF before a
//! request exits 0 silently. Exit codes: 2 bad arguments, 3 runtime or model did not load, 4 transcription failed.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::process::ExitCode;
use std::ptr::null_mut;

use vnotch_core::speech::{WHISPER_DLL, normalize_language};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW, SetDllDirectoryW,
};

use super::openvino::read_request;

/// Command-line flag that starts the Whisper worker instead of the shell.
pub(crate) const WORKER_FLAG: &str = "--speech-worker-whisper";
const WHISPER_SAMPLING_GREEDY: c_int = 0;
/// Shortest request, in 16 kHz samples (3 s), whose detected language counts towards pinning it.
const LANG_PIN_MIN_SAMPLES: usize = 48_000;

type ContextHandle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct WhisperAheads {
    n_heads: usize,
    heads: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WhisperContextParams {
    use_gpu: bool,
    flash_attn: bool,
    gpu_device: c_int,
    dtw_token_timestamps: bool,
    dtw_aheads_preset: c_int,
    dtw_n_top: c_int,
    dtw_aheads: WhisperAheads,
    dtw_mem_size: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WhisperGreedyParams {
    best_of: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WhisperBeamSearchParams {
    beam_size: c_int,
    patience: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WhisperVadParams {
    threshold: f32,
    min_speech_duration_ms: c_int,
    min_silence_duration_ms: c_int,
    max_speech_duration_s: f32,
    speech_pad_ms: c_int,
    samples_overlap: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "C ABI mirror of whisper_full_params in whisper.h"
)]
struct WhisperFullParams {
    strategy: c_int,
    n_threads: c_int,
    n_max_text_ctx: c_int,
    offset_ms: c_int,
    duration_ms: c_int,
    translate: bool,
    no_context: bool,
    no_timestamps: bool,
    single_segment: bool,
    print_special: bool,
    print_progress: bool,
    print_realtime: bool,
    print_timestamps: bool,
    token_timestamps: bool,
    thold_pt: f32,
    thold_ptsum: f32,
    max_len: c_int,
    split_on_word: bool,
    max_tokens: c_int,
    debug_mode: bool,
    audio_ctx: c_int,
    tdrz_enable: bool,
    suppress_regex: *const c_char,
    initial_prompt: *const c_char,
    carry_initial_prompt: bool,
    prompt_tokens: *const c_int,
    prompt_n_tokens: c_int,
    language: *const c_char,
    detect_language: bool,
    suppress_blank: bool,
    suppress_nst: bool,
    temperature: f32,
    max_initial_ts: f32,
    length_penalty: f32,
    temperature_inc: f32,
    entropy_thold: f32,
    logprob_thold: f32,
    no_speech_thold: f32,
    greedy: WhisperGreedyParams,
    beam_search: WhisperBeamSearchParams,
    new_segment_callback: *const c_void,
    new_segment_callback_user_data: *mut c_void,
    progress_callback: *const c_void,
    progress_callback_user_data: *mut c_void,
    encoder_begin_callback: *const c_void,
    encoder_begin_callback_user_data: *mut c_void,
    abort_callback: *const c_void,
    abort_callback_user_data: *mut c_void,
    logits_filter_callback: *const c_void,
    logits_filter_callback_user_data: *mut c_void,
    grammar_rules: *const *const c_void,
    n_grammar_rules: usize,
    i_start_rule: usize,
    grammar_penalty: f32,
    vad: bool,
    vad_model_path: *const c_char,
    vad_params: WhisperVadParams,
}

type BackendLoadAllFromPathFn = unsafe extern "C" fn(*const c_char);
type ContextDefaultParamsByRefFn = unsafe extern "C" fn() -> *mut WhisperContextParams;
type FreeContextParamsFn = unsafe extern "C" fn(*mut WhisperContextParams);
type InitFromFileWithParamsFn =
    unsafe extern "C" fn(*const c_char, WhisperContextParams) -> ContextHandle;
type FreeContextFn = unsafe extern "C" fn(ContextHandle);
type FullDefaultParamsByRefFn = unsafe extern "C" fn(c_int) -> *mut WhisperFullParams;
type FreeFullParamsFn = unsafe extern "C" fn(*mut WhisperFullParams);
type FullFn =
    unsafe extern "C" fn(ContextHandle, WhisperFullParams, *const f32, c_int) -> c_int;
type FullNSegmentsFn = unsafe extern "C" fn(ContextHandle) -> c_int;
type FullGetSegmentTextFn = unsafe extern "C" fn(ContextHandle, c_int) -> *const c_char;
type FullLangIdFn = unsafe extern "C" fn(ContextHandle) -> c_int;
type LangStrFn = unsafe extern "C" fn(c_int) -> *const c_char;
type DevCountFn = unsafe extern "C" fn() -> usize;
type DevGetFn = unsafe extern "C" fn(usize) -> *mut c_void;
type DevTypeFn = unsafe extern "C" fn(*mut c_void) -> c_int;
/// `GGML_BACKEND_DEVICE_TYPE_CPU`; every other device this build loads is the Vulkan GPU.
const GGML_DEVICE_CPU: c_int = 0;

struct Api {
    context_default_params: ContextDefaultParamsByRefFn,
    free_context_params: FreeContextParamsFn,
    init_from_file: InitFromFileWithParamsFn,
    free_context: FreeContextFn,
    full_default_params: FullDefaultParamsByRefFn,
    free_full_params: FreeFullParamsFn,
    full: FullFn,
    n_segments: FullNSegmentsFn,
    segment_text: FullGetSegmentTextFn,
    full_lang_id: FullLangIdFn,
    lang_str: LangStrFn,
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn load_dll(path: &Path) -> Result<HMODULE, String> {
    let w = wide(path);
    // SAFETY: `w` is a NUL-terminated wide path; `null_mut()` file handle is required.
    let lib = unsafe {
        LoadLibraryExW(
            w.as_ptr(),
            null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        )
    };
    if lib.is_null() {
        Err(format!(
            "cannot load {}: {}",
            path.display(),
            io::Error::last_os_error()
        ))
    } else {
        Ok(lib)
    }
}

/// Looks up the export `name` (NUL-terminated) in `lib` as function pointer `T`.
///
/// # Safety
/// `T` must match the export's real C signature.
unsafe fn symbol<T: Copy>(lib: HMODULE, name: &'static [u8]) -> Option<T> {
    debug_assert!(name.ends_with(b"\0"));
    // SAFETY: `name` is NUL-terminated and `lib` is a loaded module.
    let proc = unsafe { GetProcAddress(lib, name.as_ptr()) }?;
    // SAFETY: Both are pointer-sized function pointers; caller guarantees signature match.
    Some(unsafe { std::mem::transmute_copy::<_, T>(&proc) })
}

impl Api {
    /// Loads the Whisper DLLs from `runtime` (`backend_dir` is passed to `ggml_backend_load_all_from_path` when
    /// using the dynamically-loaded `b5907` build).
    fn load(runtime: &Path, backend_dir: &CStr) -> Result<Self, String> {
        let dir_w = wide(runtime);
        // SAFETY: `dir_w` is NUL-terminated.
        unsafe { SetDllDirectoryW(dir_w.as_ptr()) };
        preload_backends(runtime, backend_dir)?;

        let lib = load_dll(&runtime.join(WHISPER_DLL))?;
        macro_rules! bind {
            ($name:literal) => {
                // SAFETY: The field type matches the export's C signature in `whisper.h`.
                unsafe { symbol(lib, concat!($name, "\0").as_bytes()) }
                    .ok_or(concat!("missing export ", $name))?
            };
        }
        Ok(Self {
            context_default_params: bind!("whisper_context_default_params_by_ref"),
            free_context_params: bind!("whisper_free_context_params"),
            init_from_file: bind!("whisper_init_from_file_with_params"),
            free_context: bind!("whisper_free"),
            full_default_params: bind!("whisper_full_default_params_by_ref"),
            free_full_params: bind!("whisper_free_params"),
            full: bind!("whisper_full"),
            n_segments: bind!("whisper_full_n_segments"),
            segment_text: bind!("whisper_full_get_segment_text"),
            full_lang_id: bind!("whisper_full_lang_id"),
            lang_str: bind!("whisper_lang_str"),
        })
    }

    fn init_context(&self, model: &CStr, use_gpu: bool) -> Result<ContextHandle, ()> {
        // SAFETY: Allocates default context params owned until `free_context_params`.
        let params_ptr = unsafe { (self.context_default_params)() };
        if params_ptr.is_null() {
            return Err(());
        }
        // SAFETY: `params_ptr` is non-null and initialized by `whisper.dll`.
        let params = unsafe {
            (*params_ptr).use_gpu = use_gpu;
            (*params_ptr).flash_attn = true;
            (*params_ptr).gpu_device = 0;
            *params_ptr
        };
        // SAFETY: `params_ptr` came from `whisper_context_default_params_by_ref`.
        unsafe { (self.free_context_params)(params_ptr) };

        // SAFETY: `model` is NUL-terminated; `params` was initialized from `whisper.dll`.
        let ctx = unsafe { (self.init_from_file)(model.as_ptr(), params) };
        if ctx.is_null() { Err(()) } else { Ok(ctx) }
    }

    /// Transcribes 16 kHz mono `samples` using `job` settings.
    fn transcribe(&self, ctx: ContextHandle, job: &TranscribeJob<'_>) -> Result<String, String> {
        let Ok(n_samples) = c_int::try_from(job.samples.len()) else {
            return Err("audio too long".to_owned());
        };
        // SAFETY: Allocates default full params owned until `free_full_params`.
        let params_ptr = unsafe { (self.full_default_params)(WHISPER_SAMPLING_GREEDY) };
        if params_ptr.is_null() {
            return Err("whisper_full_default_params_by_ref returned null".to_owned());
        }
        // SAFETY: `params_ptr` is non-null and initialized by `whisper.dll`; `job.language` outlives `whisper_full`.
        let params = unsafe {
            (*params_ptr).n_threads = job.threads.max(1);
            (*params_ptr).no_timestamps = true;
            (*params_ptr).print_special = false;
            (*params_ptr).print_progress = false;
            (*params_ptr).print_realtime = false;
            (*params_ptr).print_timestamps = false;
            (*params_ptr).language = job.language.as_ptr();
            *params_ptr
        };
        // SAFETY: `ctx` is live, `samples` is valid for `n_samples` elements, `language` outlives the call.
        let rc = unsafe { (self.full)(ctx, params, job.samples.as_ptr(), n_samples) };
        // SAFETY: `params_ptr` came from `whisper_full_default_params_by_ref`.
        unsafe { (self.free_full_params)(params_ptr) };
        if rc != 0 {
            return Err(format!("whisper_full failed: {rc}"));
        }
        Ok(self.collect_segments(ctx))
    }

    fn collect_segments(&self, ctx: ContextHandle) -> String {
        // SAFETY: `ctx` is live after a successful `whisper_full`.
        let count = unsafe { (self.n_segments)(ctx) };
        let mut out = String::new();
        for i in 0..count {
            // SAFETY: `i < count` and `ctx` is live.
            let ptr = unsafe { (self.segment_text)(ctx, i) };
            if ptr.is_null() {
                continue;
            }
            // SAFETY: Segment text pointer is valid NUL-terminated UTF-8 while `ctx` lives.
            let seg = unsafe { CStr::from_ptr(ptr) }.to_string_lossy();
            if !out.is_empty() && !seg.is_empty() {
                out.push(' ');
            }
            out.push_str(&seg);
        }
        out
    }

    /// The language code of `id`, a static string inside `whisper.dll`.
    fn language(&self, id: c_int) -> Option<&'static CStr> {
        // SAFETY: `whisper_lang_str` takes any id and returns a static NUL-terminated string or null.
        let ptr = unsafe { (self.lang_str)(id) };
        // SAFETY: non-null pointers from `whisper_lang_str` point to static NUL-terminated strings.
        (!ptr.is_null()).then(|| unsafe { CStr::from_ptr(ptr) })
    }
}

/// With `auto` language, whisper detects the language on every request, which runs the encoder a second time.
/// Once two requests in a row with speech and at least [`LANG_PIN_MIN_SAMPLES`] agree, the rest of the dictation
/// uses that language.
#[derive(Default)]
struct LangPin {
    last: Option<c_int>,
    pinned: Option<c_int>,
}

impl LangPin {
    fn observe(&mut self, id: c_int, samples: usize, text: &str) {
        if samples < LANG_PIN_MIN_SAMPLES || text.trim().is_empty() || id < 0 {
            self.last = None;
            return;
        }
        if self.last == Some(id) {
            self.pinned = Some(id);
        }
        self.last = Some(id);
    }
}

/// Whether ggml's device registry, loaded with `whisper.dll`, lists a device other than the CPU: the one a
/// `use_gpu` context runs on.
fn has_gpu_device() -> bool {
    // SAFETY: the types match `ggml_backend_dev_count`, `ggml_backend_dev_get` and `ggml_backend_dev_type`.
    let found = unsafe {
        (
            ggml_symbol::<DevCountFn>(b"ggml_backend_dev_count\0"),
            ggml_symbol::<DevGetFn>(b"ggml_backend_dev_get\0"),
            ggml_symbol::<DevTypeFn>(b"ggml_backend_dev_type\0"),
        )
    };
    let (Some(count), Some(get), Some(kind)) = found else {
        return false;
    };
    // SAFETY: indexes below the registry's count give live device handles.
    (0..unsafe { count() }).any(|i| unsafe { kind(get(i)) } != GGML_DEVICE_CPU)
}

/// Looks up `name` in the ggml DLLs already loaded with `whisper.dll` (the Whisper.net or the whisper.cpp names).
///
/// # Safety
/// `T` must be the function pointer type matching the export's real signature.
unsafe fn ggml_symbol<T: Copy>(name: &'static [u8]) -> Option<T> {
    ["ggml-whisper.dll", "ggml-base-whisper.dll", "ggml.dll", "ggml-base.dll"]
        .iter()
        .find_map(|module| {
            let module: Vec<u16> = module.encode_utf16().chain([0]).collect();
            // SAFETY: NUL-terminated wide name; only looks up an already loaded module.
            let lib = unsafe { GetModuleHandleW(module.as_ptr()) };
            // SAFETY: the caller vouches for `T`.
            (!lib.is_null()).then(|| unsafe { symbol::<T>(lib, name) }).flatten()
        })
}

struct TranscribeJob<'a> {
    samples: &'a [f32],
    language: &'a CStr,
    threads: c_int,
}

fn preload_backends(runtime: &Path, backend_dir: &CStr) -> Result<(), String> {
    let ggml_dl = runtime.join("ggml.dll");
    if ggml_dl.is_file() {
        let ggml = load_dll(&ggml_dl)?;
        // SAFETY: Matches `ggml_backend_load_all_from_path(const char *)`.
        let load_all: BackendLoadAllFromPathFn =
            unsafe { symbol(ggml, b"ggml_backend_load_all_from_path\0") }
                .ok_or("missing export ggml_backend_load_all_from_path")?;
        // SAFETY: `backend_dir` is a valid NUL-terminated C string.
        unsafe { load_all(backend_dir.as_ptr()) };
        return Ok(());
    }
    for dep in [
        "ggml-base-whisper.dll",
        "ggml-cpu-whisper.dll",
        "ggml-vulkan-whisper.dll",
        "ggml-whisper.dll",
    ] {
        let dep_path = runtime.join(dep);
        if dep_path.is_file() {
            load_dll(&dep_path)?;
        }
    }
    Ok(())
}

fn log_err(msg: &str) {
    let _ = writeln!(io::stderr(), "{msg}");
}

/// Entry point of the Whisper worker; `args` follow `--speech-worker-whisper`.
pub(crate) fn run(args: &[String]) -> ExitCode {
    let [runtime_arg, model_arg, language, mode, threads_arg] = args else {
        log_err(&format!(
            "usage: {WORKER_FLAG} <runtime_dir> <model_path> <language> <gpu|cpu> <threads>"
        ));
        return ExitCode::from(2);
    };
    let threads = threads_arg.parse::<c_int>().unwrap_or(4).max(1);
    let runtime = Path::new(runtime_arg);
    let (backend_dir_str, model_str) = relative_paths(runtime, Path::new(model_arg));
    let (Ok(backend_dir), Ok(model_c), Ok(lang_c)) = (
        CString::new(backend_dir_str),
        CString::new(model_str),
        CString::new(normalize_language(language)),
    ) else {
        return ExitCode::from(2);
    };
    let Ok(api) = Api::load(runtime, &backend_dir).map_err(|e| log_err(&e)) else {
        return ExitCode::from(3);
    };
    let Some((device, ctx)) = open_context(&api, &model_c, mode == "gpu") else {
        return ExitCode::from(3);
    };
    let mut out = io::stdout().lock();
    let cfg = ServeCfg {
        ctx,
        device,
        language: &lang_c,
        threads,
    };
    let code = serve(&api, &cfg, &mut out);
    // SAFETY: `ctx` came from `whisper_init_from_file_with_params` and is freed once.
    unsafe { (api.free_context)(ctx) };
    code
}

fn relative_paths(runtime: &Path, model: &Path) -> (String, String) {
    // `whisper.dll` and `ggml_backend_load_all_from_path` take narrow ANSI strings, so pass ASCII paths relative to
    // the shared speech folder whenever possible.
    match (
        runtime.parent(),
        model.parent(),
        runtime.file_name(),
        model.file_name(),
    ) {
        (Some(a), Some(b), Some(r), Some(m)) if a == b && std::env::set_current_dir(a).is_ok() => (
            r.to_string_lossy().into_owned(),
            m.to_string_lossy().into_owned(),
        ),
        _ => (
            runtime.to_string_lossy().into_owned(),
            model.to_string_lossy().into_owned(),
        ),
    }
}

fn open_context(api: &Api, model_c: &CStr, want_gpu: bool) -> Option<(&'static str, ContextHandle)> {
    if want_gpu {
        if let Ok(ctx) = api.init_context(model_c, true) {
            let label = if has_gpu_device() {
                "VULKAN"
            } else {
                "CPU"
            };
            return Some((label, ctx));
        }
        log_err("vulkan init failed, falling back to cpu");
    }
    if let Ok(ctx) = api.init_context(model_c, false) {
        return Some(("CPU", ctx));
    }
    log_err("whisper init failed");
    None
}

struct ServeCfg<'a> {
    ctx: ContextHandle,
    device: &'a str,
    language: &'a CStr,
    threads: c_int,
}

/// Transcribes one request, with the pinned language once [`LangPin`] has one.
fn answer(
    api: &Api,
    cfg: &ServeCfg<'_>,
    pin: &mut LangPin,
    samples: &[f32],
) -> Result<String, String> {
    let job = TranscribeJob {
        samples,
        language: pin
            .pinned
            .and_then(|id| api.language(id))
            .unwrap_or(cfg.language),
        threads: cfg.threads,
    };
    let text = api.transcribe(cfg.ctx, &job)?;
    if pin.pinned.is_none() && cfg.language.to_bytes() == b"auto" {
        // SAFETY: `ctx` is live after a successful `whisper_full`.
        pin.observe(unsafe { (api.full_lang_id)(cfg.ctx) }, samples.len(), &text);
    }
    Ok(text)
}

fn serve(api: &Api, cfg: &ServeCfg<'_>, out: &mut impl Write) -> ExitCode {
    if writeln!(out, "ready {}", cfg.device)
        .and_then(|()| out.flush())
        .is_err()
    {
        return ExitCode::SUCCESS;
    }
    let mut pin = LangPin::default();
    loop {
        let (last, samples) = match read_request() {
            Ok(Some(request)) => request,
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => {
                log_err(&format!("audio: {e}"));
                return ExitCode::from(4);
            }
        };
        let line = match answer(api, cfg, &mut pin, &samples) {
            Ok(text) => text.replace(['\r', '\n'], " "),
            // A failed partial is answered with an empty line: the final request still gets its chance.
            Err(e) if !last => {
                log_err(&e);
                String::new()
            }
            Err(e) => {
                log_err(&e);
                return ExitCode::from(4);
            }
        };
        if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
            return ExitCode::from(4);
        }
        if last {
            return ExitCode::SUCCESS;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_pins_after_two_agreeing_requests_with_speech() {
        let mut pin = LangPin::default();
        pin.observe(1, LANG_PIN_MIN_SAMPLES - 1, "oi");
        pin.observe(1, LANG_PIN_MIN_SAMPLES, "oi");
        assert_eq!(pin.pinned, None, "a short request does not count");
        pin.observe(1, LANG_PIN_MIN_SAMPLES, " ");
        pin.observe(1, LANG_PIN_MIN_SAMPLES, "oi");
        assert_eq!(pin.pinned, None, "silence breaks the streak");
        pin.observe(0, LANG_PIN_MIN_SAMPLES, "hi");
        assert_eq!(pin.pinned, None, "a different language restarts the streak");
        pin.observe(0, LANG_PIN_MIN_SAMPLES, "hi there");
        assert_eq!(pin.pinned, Some(0));
    }
}
