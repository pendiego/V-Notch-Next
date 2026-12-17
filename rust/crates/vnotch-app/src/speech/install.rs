//! Downloads, verifies and unpacks the speech engine and the chosen model, in the background.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::security::integrity::compute_file_sha256_hex;
use vnotch_core::speech::{Asset, Backend, Engine, Layout, SAMPLE_RATE, SpeechModel};

use super::backend::detect;
use super::{InstallState, layout, lock, notify, transcribe};
use crate::{i18n, log};

const FAILED: &str = "speech.install.failed";
const CHECKSUM: &str = "speech.install.checksum";
const REPAINT_EVERY: Duration = Duration::from_millis(200);
const CACHE_FOR: Duration = Duration::from_secs(1);
/// How long the warm-up compile of the NPU pipeline may run; the first compile takes about 75 s.
const WARM_UP_TIMEOUT: Duration = Duration::from_mins(10);

static RUNNING: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
static DONE: AtomicU64 = AtomicU64::new(0);
/// Bytes the running install downloads in all.
static TOTAL: AtomicU64 = AtomicU64::new(0);
/// Id of the model the running install fetches.
static INSTALLING: Mutex<Option<&'static str>> = Mutex::new(None);
/// The last failed install: its model id and the i18n key of the reason.
static FAILURE: Mutex<Option<(&'static str, &'static str)>> = Mutex::new(None);
/// The last disk check: when it ran, for which model, and whether the engine and that model are installed.
static CACHE: Mutex<Option<(Instant, &'static str, bool)>> = Mutex::new(None);

pub(super) fn state(model: &'static SpeechModel) -> InstallState {
    let running = if RUNNING.load(Ordering::Acquire) {
        lock(&INSTALLING).map(|id| {
            (
                id,
                DONE.load(Ordering::Relaxed),
                TOTAL.load(Ordering::Relaxed),
            )
        })
    } else {
        None
    };
    let failed = *lock(&FAILURE);
    vnotch_core::speech::resolve_state(model.id, running, failed, || {
        let mut cache = lock(&CACHE);
        match *cache {
            Some((at, id, installed)) if id == model.id && at.elapsed() < CACHE_FOR => installed,
            _ => {
                let installed = layout().is_some_and(|l| l.is_installed(model, detect()));
                *cache = Some((Instant::now(), model.id, installed));
                installed
            }
        }
    })
}

pub(super) fn start(model: &'static SpeechModel) -> Result<(), &'static str> {
    let layout = layout().ok_or(FAILED)?;
    if RUNNING.swap(true, Ordering::AcqRel) {
        return Err("speech.install.busy");
    }
    CANCEL.store(false, Ordering::Release);
    DONE.store(0, Ordering::Relaxed);
    let backend = detect();
    let total = if layout.engine_installed(backend) {
        vnotch_core::speech::model_bytes(model, backend)
    } else {
        vnotch_core::speech::download_bytes(model, backend)
    };
    TOTAL.store(total, Ordering::Relaxed);
    *lock(&INSTALLING) = Some(model.id);
    *lock(&FAILURE) = None;
    invalidate();
    let spawned = thread::Builder::new()
        .name("speech-install".to_owned())
        .spawn(move || worker(&layout, model));
    if let Err(e) = spawned {
        log::error("SPEECH", &format!("install thread: {e}"));
        RUNNING.store(false, Ordering::Release);
        return Err(FAILED);
    }
    crate::settings_ui::request_repaint();
    Ok(())
}

pub(super) fn cancel() {
    CANCEL.store(true, Ordering::Release);
}

/// Deletes `model`'s files only (the shared compiled-model cache stays for the others), and the whole speech
/// folder once no model is left.
pub(super) fn remove(model: &SpeechModel) -> Result<(), &'static str> {
    if RUNNING.load(Ordering::Acquire) {
        return Err("speech.install.busy");
    }
    let layout = layout().ok_or("speech.remove.failed")?;
    let removed = remove_files(&layout, model);
    *lock(&FAILURE) = None;
    invalidate();
    crate::settings_ui::live::refresh_subscribers();
    removed.map_err(|e| {
        log::error("SPEECH", &format!("remove failed: {e}"));
        "speech.remove.failed"
    })
}

fn remove_files(layout: &Layout, model: &SpeechModel) -> io::Result<()> {
    let ignore_missing = |r: io::Result<()>| match r {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    if detect().uses_ggml() {
        ignore_missing(fs::remove_file(layout.model_path(model)))?;
    } else {
        ignore_missing(fs::remove_dir_all(layout.ov_model_dir(model)))?;
    }
    if layout.any_model_installed() {
        Ok(())
    } else {
        ignore_missing(fs::remove_dir_all(layout.root()))
    }
}

fn invalidate() {
    *lock(&CACHE) = None;
}

fn worker(layout: &Layout, model: &'static SpeechModel) {
    let result = install(layout, model);
    RUNNING.store(false, Ordering::Release);
    invalidate();
    match result {
        Ok(()) => {
            log::info("SPEECH", "speech model installed");
            notify(
                &i18n::tr("speech.installed.title"),
                &i18n::tr("speech.installed.body"),
            );
            crate::settings_ui::live::refresh_subscribers();
        }
        Err(_) if CANCEL.load(Ordering::Acquire) => log::info("SPEECH", "install cancelled"),
        Err(key) => *lock(&FAILURE) = Some((model.id, key)),
    }
    crate::settings_ui::request_repaint();
}

fn install(layout: &Layout, model: &'static SpeechModel) -> Result<(), &'static str> {
    let backend = detect();
    fs::create_dir_all(layout.root()).map_err(|e| fail("create folder", &e))?;
    if !layout.engine_installed(backend) {
        let engine = backend.engine();
        let engine_zip = layout.root().join(engine.asset.file_name);
        fetch(&engine.asset, &engine_zip)?;
        cancelled()?;
        extract(&engine_zip, &layout.engine_dir(backend), engine)?;
        let _ = fs::remove_file(&engine_zip);
        cancelled()?;
        fs::write(layout.marker_path(backend), "installed")
            .map_err(|e| fail("write marker", &e))?;
    }
    if backend.uses_ggml() {
        fetch(&model.asset, &layout.model_path(model))?;
        if backend == Backend::WhisperVulkan {
            warm_up_gpu(layout, model);
        }
        Ok(())
    } else {
        let dir = layout.ov_model_dir(model);
        fs::create_dir_all(&dir).map_err(|e| fail("create model folder", &e))?;
        for file in model.ov.files {
            fetch(file, &dir.join(file.file_name))?;
        }
        warm_up(layout, model);
        Ok(())
    }
}

/// Runs one second of silence through the GPU worker, so the driver compiles and caches its shaders now: the
/// first dictation otherwise waits about 10 s for them. A failure is only logged.
fn warm_up_gpu(layout: &Layout, model: &'static SpeechModel) {
    let options = transcribe::Options {
        model,
        language: "auto".to_owned(),
    };
    let silence = vec![0.0; SAMPLE_RATE as usize];
    let pending = transcribe::prepare(layout, &options);
    if let Err(e) = transcribe::finish(layout, pending, &silence, SAMPLE_RATE, &options) {
        log::error("SPEECH", &format!("GPU warm-up failed: {e}"));
    }
}

/// Compiles the model for the NPU once, into the cache, so a dictation loads it in seconds. A failure is only
/// logged: the worker compiles on first use instead.
fn warm_up(layout: &Layout, model: &'static SpeechModel) {
    let options = transcribe::Options {
        model,
        language: "auto".to_owned(),
    };
    let Ok(mut worker) = transcribe::spawn_worker(layout, &options, false) else {
        return;
    };
    let started = Instant::now();
    loop {
        match worker.child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    log::error("SPEECH", &format!("warm-up worker exited with {status}"));
                }
                return;
            }
            Ok(None) if !CANCEL.load(Ordering::Acquire) && started.elapsed() < WARM_UP_TIMEOUT => {
                thread::sleep(Duration::from_millis(200));
            }
            other => {
                log::error("SPEECH", &format!("warm-up stopped: {other:?}"));
                return;
            }
        }
    }
}

/// Fails once the user cancelled, so a cancel during hashing or unpacking still stops before the marker.
fn cancelled() -> Result<(), &'static str> {
    if CANCEL.load(Ordering::Acquire) {
        Err(FAILED)
    } else {
        Ok(())
    }
}

fn fail(what: &str, e: &dyn std::fmt::Display) -> &'static str {
    log::error("SPEECH", &format!("{what}: {e}"));
    FAILED
}

fn fetch(asset: &Asset, dest: &Path) -> Result<(), &'static str> {
    if verified(asset, dest) {
        DONE.fetch_add(asset.size_bytes, Ordering::Relaxed);
        return Ok(());
    }
    let part = dest.with_extension("part");
    let result = download(asset, &part).and_then(|()| {
        if verified(asset, &part) {
            fs::rename(&part, dest).map_err(|e| fail("rename", &e))
        } else {
            log::error(
                "SPEECH",
                &format!("{} failed verification", asset.file_name),
            );
            Err(CHECKSUM)
        }
    });
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

fn verified(asset: &Asset, path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() == asset.size_bytes)
        && compute_file_sha256_hex(path).is_ok_and(|h| h.eq_ignore_ascii_case(asset.sha256))
}

fn request(asset: &Asset) -> Result<reqwest::blocking::Response, &'static str> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("V-Notch/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(3600))
        .build()
        .map_err(|e| fail("http client", &e))?;
    client
        .get(asset.url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|e| fail("download", &e))
}

fn download(asset: &Asset, part: &Path) -> Result<(), &'static str> {
    let mut response = request(asset)?;
    let mut file = File::create(part).map_err(|e| fail("create part", &e))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut repainted = Instant::now();
    let mut written = 0u64;
    loop {
        if CANCEL.load(Ordering::Acquire) {
            return Err(FAILED);
        }
        let n = response.read(&mut buf).map_err(|e| fail("download", &e))?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if written > asset.size_bytes {
            log::error(
                "SPEECH",
                &format!("{} is larger than pinned", asset.file_name),
            );
            return Err(CHECKSUM);
        }
        file.write_all(&buf[..n]).map_err(|e| fail("write", &e))?;
        DONE.fetch_add(n as u64, Ordering::Relaxed);
        if repainted.elapsed() >= REPAINT_EVERY {
            repainted = Instant::now();
            crate::settings_ui::request_repaint();
        }
    }
    file.flush().map_err(|e| fail("write", &e))
}

/// Unpacks the engine's files from the zip, each flat under its base name.
fn extract(zip_path: &Path, dir: &Path, engine: &Engine) -> Result<(), &'static str> {
    fs::create_dir_all(dir).map_err(|e| fail("create engine folder", &e))?;
    let file = File::open(zip_path).map_err(|e| fail("open engine zip", &e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| fail("read engine zip", &e))?;
    for name in engine.files {
        let mut entry = archive.by_name(name).map_err(|e| fail(name, &e))?;
        let mut out = File::create(dir.join(vnotch_core::speech::zip_base_name(name)))
            .map_err(|e| fail(name, &e))?;
        io::copy(&mut entry, &mut out).map_err(|e| fail(name, &e))?;
        cancelled()?;
    }
    Ok(())
}
