//! The OpenVINO speech worker: `vnotch.exe --speech-worker <runtime_dir> <model_dir> <cache_dir> <language>`.
//!
//! It is a separate process so a failing Intel driver cannot take the notch down, and so it can load the model while
//! the user is still talking. Protocol: it prints `ready <DEVICE>\n` once the pipeline is loaded, then serves
//! requests from stdin: a kind byte (0 partial, 1 final), a `u32` LE sample count and that many `f32` LE samples
//! (16 kHz mono). Each is answered with the UTF-8 transcript as one line; a partial keeps the worker waiting, the
//! final one makes it exit 0.
//! End of input before a request (dictation discarded, or the install's warm-up compile) exits 0 silently. Exit
//! codes: 2 bad arguments, 3 runtime or pipeline did not load, 4 reading the audio, transcribing or writing failed.

use std::ffi::{CString, c_char, c_void};
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::process::ExitCode;
use std::ptr::null_mut;

use vnotch_core::speech::{GENAI_C_DLL, whisper_language_token};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LoadLibraryExW, SetDllDirectoryW,
};

use super::transcribe::KIND_FINAL;

/// Command-line flag that makes the exe run as the worker instead of the shell.
pub(crate) const WORKER_FLAG: &str = "--speech-worker";
/// `ov_status_e::OK`.
const OV_OK: i32 = 0;

type Handle = *mut c_void;
/// `ov_genai_whisper_pipeline_create(models_path, device, property_args_size, &pipeline, key, value, ...)`.
type CreateFn = unsafe extern "C" fn(*const c_char, *const c_char, usize, *mut Handle, ...) -> i32;
type FreeFn = unsafe extern "C" fn(Handle);
type GenerateFn = unsafe extern "C" fn(Handle, *const f32, usize, Handle, *mut Handle) -> i32;
type GetConfigFn = unsafe extern "C" fn(Handle, *mut Handle) -> i32;
type SetStrFn = unsafe extern "C" fn(Handle, *const c_char) -> i32;
type GetStringFn = unsafe extern "C" fn(Handle, *mut c_char, *mut usize) -> i32;

/// The few `openvino_genai_c.dll` exports the worker calls.
struct Api {
    create: CreateFn,
    free_pipeline: FreeFn,
    generate: GenerateFn,
    get_config: GetConfigFn,
    free_config: FreeFn,
    set_language: SetStrFn,
    set_task: SetStrFn,
    free_results: FreeFn,
    results_string: GetStringFn,
}

/// Looks up the export `name` (NUL-terminated) in `lib` as a function pointer of type `T`.
///
/// # Safety
/// `T` must be the function pointer type matching the export's real signature.
unsafe fn symbol<T: Copy>(lib: HMODULE, name: &'static [u8]) -> Option<T> {
    debug_assert!(name.ends_with(b"\0"));
    // SAFETY: `name` is NUL-terminated and `lib` is a loaded module.
    let proc = unsafe { GetProcAddress(lib, name.as_ptr()) }?;
    // SAFETY: both are pointer-sized function pointers; the caller vouches for the signature.
    Some(unsafe { std::mem::transmute_copy::<_, T>(&proc) })
}

impl Api {
    /// Loads the DLL from `runtime` and binds the exports.
    fn load(runtime: &Path) -> Result<Self, String> {
        let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
        // Plugins the runtime loads later find their neighbours (TBB, the NPU compiler) through this folder.
        // SAFETY: NUL-terminated wide string.
        unsafe { SetDllDirectoryW(wide(runtime).as_ptr()) };
        let dll = wide(&runtime.join(GENAI_C_DLL));
        // SAFETY: NUL-terminated wide path; a null file handle is required.
        let lib = unsafe {
            LoadLibraryExW(
                dll.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
        };
        if lib.is_null() {
            return Err(format!(
                "cannot load {GENAI_C_DLL}: {}",
                io::Error::last_os_error()
            ));
        }
        macro_rules! bind {
            ($name:literal) => {
                // SAFETY: the type of the field being initialised is the export's C signature.
                unsafe { symbol(lib, concat!($name, "\0").as_bytes()) }
                    .ok_or(concat!("missing export ", $name))?
            };
        }
        Ok(Self {
            create: bind!("ov_genai_whisper_pipeline_create"),
            free_pipeline: bind!("ov_genai_whisper_pipeline_free"),
            generate: bind!("ov_genai_whisper_pipeline_generate"),
            get_config: bind!("ov_genai_whisper_pipeline_get_generation_config"),
            free_config: bind!("ov_genai_whisper_generation_config_free"),
            set_language: bind!("ov_genai_whisper_generation_config_set_language"),
            set_task: bind!("ov_genai_whisper_generation_config_set_task"),
            free_results: bind!("ov_genai_whisper_decoded_results_free"),
            results_string: bind!("ov_genai_whisper_decoded_results_get_string"),
        })
    }

    /// Builds the pipeline on `device`, compiled blobs cached in `cache`.
    fn pipeline(&self, model: &CString, device: &str, cache: &CString) -> Result<Handle, i32> {
        let device = CString::new(device).map_err(|_| -1)?;
        let mut pipeline: Handle = null_mut();
        // SAFETY: C strings outlive the call; two property arguments (key, value) follow as promised.
        let status = unsafe {
            (self.create)(
                model.as_ptr(),
                device.as_ptr(),
                2,
                &raw mut pipeline,
                c"CACHE_DIR".as_ptr(),
                cache.as_ptr(),
            )
        };
        if status == OV_OK && !pipeline.is_null() {
            Ok(pipeline)
        } else {
            Err(status)
        }
    }

    /// Transcribes 16 kHz mono `samples`; `language` is a Whisper token like `<|pt|>`, or `None` to detect it.
    fn transcribe(
        &self,
        pipeline: Handle,
        samples: &[f32],
        language: Option<&CString>,
    ) -> Result<String, String> {
        let mut config: Handle = null_mut();
        // SAFETY: `pipeline` is live; `config` receives a new object that is freed below.
        let status = unsafe { (self.get_config)(pipeline, &raw mut config) };
        if status != OV_OK || config.is_null() {
            return Err(format!("generation config: status {status}"));
        }
        // SAFETY: `config` is live; the strings outlive the calls.
        unsafe {
            (self.set_task)(config, c"transcribe".as_ptr());
            if let Some(language) = language {
                (self.set_language)(config, language.as_ptr());
            }
        }
        let mut results: Handle = null_mut();
        // SAFETY: `samples` is valid for its length; `results` receives a new object that is freed below.
        let status = unsafe {
            (self.generate)(
                pipeline,
                samples.as_ptr(),
                samples.len(),
                config,
                &raw mut results,
            )
        };
        // SAFETY: `config` came from `get_config` and is freed once.
        unsafe { (self.free_config)(config) };
        if status != OV_OK || results.is_null() {
            return Err(format!("generate: status {status}"));
        }
        let text = self.text(results);
        // SAFETY: `results` came from `generate` and is freed once.
        unsafe { (self.free_results)(results) };
        text
    }

    /// Reads the joined transcript out of `results`.
    fn text(&self, results: Handle) -> Result<String, String> {
        let mut size = 0usize;
        // SAFETY: a null buffer asks for the required size, written to `size`.
        let status = unsafe { (self.results_string)(results, null_mut(), &raw mut size) };
        if status != OV_OK {
            return Err(format!("result size: status {status}"));
        }
        let mut buf = vec![0u8; size.max(1)];
        // SAFETY: `buf` is writable for `size` bytes.
        let status =
            unsafe { (self.results_string)(results, buf.as_mut_ptr().cast(), &raw mut size) };
        if status != OV_OK {
            return Err(format!("result text: status {status}"));
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Ok(String::from_utf8_lossy(&buf[..end]).into_owned())
    }
}

/// Reads one request from stdin: whether it is the final one, and its audio. `None` on end of input before it.
fn read_request() -> io::Result<Option<(bool, Vec<f32>)>> {
    let mut stdin = io::stdin().lock();
    let mut kind = [0u8; 1];
    let mut count = [0u8; 4];
    match stdin
        .read_exact(&mut kind)
        .and_then(|()| stdin.read_exact(&mut count))
    {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let bytes = u64::from(u32::from_le_bytes(count)) * 4;
    let mut raw = Vec::new();
    stdin.take(bytes).read_to_end(&mut raw)?;
    if raw.len() as u64 != bytes {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let samples = raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    Ok(Some((kind[0] == KIND_FINAL, samples)))
}

/// Entry point of the worker; `args` follow the flag. Returns the process exit code.
pub(crate) fn run(args: &[String]) -> ExitCode {
    let [runtime, model, cache, language] = args else {
        eprintln!("usage: {WORKER_FLAG} <runtime_dir> <model_dir> <cache_dir> <language>");
        return ExitCode::from(2);
    };
    // The runtime reads these paths in the ANSI code page, so they are passed relative to their folder: a profile
    // path outside that code page would not open.
    let (model, cache) = (Path::new(model), Path::new(cache));
    let relative = match (
        model.parent(),
        cache.parent(),
        model.file_name(),
        cache.file_name(),
    ) {
        (Some(a), Some(b), Some(m), Some(c)) if a == b && std::env::set_current_dir(a).is_ok() => {
            Some((
                m.to_string_lossy().into_owned(),
                c.to_string_lossy().into_owned(),
            ))
        }
        _ => None,
    };
    let (model, cache) = relative.unwrap_or_else(|| {
        (
            model.to_string_lossy().into_owned(),
            cache.to_string_lossy().into_owned(),
        )
    });
    let (Ok(model), Ok(cache)) = (CString::new(model), CString::new(cache)) else {
        return ExitCode::from(2);
    };
    let api = match Api::load(Path::new(runtime)) {
        Ok(api) => api,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(3);
        }
    };
    let Some((device, pipeline)) =
        ["NPU", "CPU"]
            .into_iter()
            .find_map(|device| match api.pipeline(&model, device, &cache) {
                Ok(pipeline) => Some((device, pipeline)),
                Err(status) => {
                    eprintln!("{device}: pipeline status {status}");
                    None
                }
            })
    else {
        return ExitCode::from(3);
    };
    let mut out = io::stdout().lock();
    let code = serve(&api, pipeline, device, language, &mut out);
    // SAFETY: `pipeline` came from `create` and is freed once.
    unsafe { (api.free_pipeline)(pipeline) };
    code
}

/// Announces the loaded device, then answers the requests that follow on stdin until the final one.
fn serve(
    api: &Api,
    pipeline: Handle,
    device: &str,
    language: &str,
    out: &mut impl Write,
) -> ExitCode {
    // The first inference of a fresh pipeline is ~0.2 s slower; pay it on a second of silence while the user talks.
    let _ = api.transcribe(pipeline, &[0.0; 16_000], None);
    if writeln!(out, "ready {device}")
        .and_then(|()| out.flush())
        .is_err()
    {
        return ExitCode::SUCCESS;
    }
    let language = whisper_language_token(language).and_then(|t| CString::new(t).ok());
    loop {
        let (last, samples) = match read_request() {
            Ok(Some(request)) => request,
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("audio: {e}");
                return ExitCode::from(4);
            }
        };
        let line = match api.transcribe(pipeline, &samples, language.as_ref()) {
            Ok(text) => text.replace(['\r', '\n'], " "),
            // A failed partial is answered with an empty line: the final request still gets its chance.
            Err(e) if !last => {
                eprintln!("{e}");
                String::new()
            }
            Err(e) => {
                eprintln!("{e}");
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
