//! Downloads, verifies and unpacks the speech engine and the chosen model, in the background.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use vnotch_core::security::integrity::compute_file_sha256_hex;
use vnotch_core::speech::{Asset, ENGINE, ENGINE_FILES, ENGINE_ZIP_PREFIX, Layout, SpeechModel};

use super::{InstallState, layout, lock, notify};
use crate::{i18n, log};

const FAILED: &str = "speech.install.failed";
const CHECKSUM: &str = "speech.install.checksum";
/// Least time between two repaints of the settings window while downloading.
const REPAINT_EVERY: Duration = Duration::from_millis(200);
/// How long a disk check is trusted.
const CACHE_FOR: Duration = Duration::from_secs(1);

/// Whether an install runs; only one runs at a time, whatever its model.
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
                let installed = layout().is_some_and(|l| l.is_installed(model));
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
    let engine = if layout.engine_installed() {
        0
    } else {
        ENGINE.size_bytes
    };
    TOTAL.store(engine + model.asset.size_bytes, Ordering::Relaxed);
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

/// Deletes `model`'s file, and the engine too once no model is left.
pub(super) fn remove(model: &SpeechModel) -> Result<(), &'static str> {
    if RUNNING.load(Ordering::Acquire) {
        return Err("speech.install.busy");
    }
    let layout = layout().ok_or("speech.remove.failed")?;
    let removed = match fs::remove_file(layout.model_path(model)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ if layout.any_model_installed() => Ok(()),
        _ => match fs::remove_dir_all(layout.root()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    };
    *lock(&FAILURE) = None;
    invalidate();
    crate::settings_ui::live::refresh_subscribers();
    removed.map_err(|e| {
        log::error("SPEECH", &format!("remove failed: {e}"));
        "speech.remove.failed"
    })
}

fn invalidate() {
    *CACHE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The install body: the engine when it is missing, then the model.
fn worker(layout: &Layout, model: &SpeechModel) {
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

fn install(layout: &Layout, model: &SpeechModel) -> Result<(), &'static str> {
    fs::create_dir_all(layout.root()).map_err(|e| fail("create folder", &e))?;
    if !layout.engine_installed() {
        let engine_zip = layout.root().join(ENGINE.file_name);
        fetch(&ENGINE, &engine_zip)?;
        cancelled()?;
        extract(&engine_zip, layout)?;
        let _ = fs::remove_file(&engine_zip);
        cancelled()?;
        fs::write(layout.marker_path(), "installed").map_err(|e| fail("write marker", &e))?;
    }
    fetch(&model.asset, &layout.model_path(model))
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

/// Makes `dest` a verified copy of `asset`: an existing good file is kept, otherwise it is downloaded.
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

/// Whether `path` has the size and SHA-256 of `asset`.
fn verified(asset: &Asset, path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() == asset.size_bytes)
        && compute_file_sha256_hex(path).is_ok_and(|h| h.eq_ignore_ascii_case(asset.sha256))
}

/// Opens the HTTP response for `asset`.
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

/// Streams `asset` to `part`, counting bytes into `DONE` and repainting the settings window.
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

/// Extracts the engine files from the downloaded zip into the engine folder.
fn extract(zip_path: &Path, layout: &Layout) -> Result<(), &'static str> {
    let dir = layout.engine_dir();
    fs::create_dir_all(&dir).map_err(|e| fail("create engine folder", &e))?;
    let file = File::open(zip_path).map_err(|e| fail("open engine zip", &e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| fail("read engine zip", &e))?;
    for name in ENGINE_FILES {
        let mut entry = archive
            .by_name(&format!("{ENGINE_ZIP_PREFIX}{name}"))
            .map_err(|e| fail(name, &e))?;
        let mut out = File::create(dir.join(name)).map_err(|e| fail(name, &e))?;
        io::copy(&mut entry, &mut out).map_err(|e| fail(name, &e))?;
    }
    Ok(())
}
