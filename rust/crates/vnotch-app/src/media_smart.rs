//! Smart crop and dominant-subject bounds for album art, from the `yolox_nano` model through the same
//! `SmartCropEngine` the C# `SmartThumbnailCropService` drives (`Models/yolox_nano.onnx` beside the executable).

#[cfg(windows)]
use std::sync::LazyLock;
#[cfg(windows)]
use std::time::Duration;

use image::RgbaImage;
#[cfg(windows)]
use vnotch_core::imaging::CoreRect;
use vnotch_core::imaging::SubjectBounds;
use vnotch_core::imaging::artwork::artwork_fingerprint_fnv1a;
#[cfg(windows)]
use vnotch_core::imaging::smartcrop::CropRequestParams;
use vnotch_core::imaging::smartcrop::ParentCropInfo;
#[cfg(windows)]
use vnotch_rust::ml::ort_dml::{SmartCropEngine, SmartCropEngineConfig};

#[cfg(windows)]
use crate::media_art::bgra_bytes;

/// Idle time before the ONNX session is unloaded (C# `IdleTimeoutMs`).
#[cfg(windows)]
const IDLE_TIMEOUT: Duration = Duration::from_secs(5);
/// Analyses kept by the engine (C# `MaxCacheEntries`).
#[cfg(windows)]
const MAX_CACHE_ENTRIES: usize = 24;

/// The engine, or `None` when the model file is missing (C# `TryInitialize` returning false).
#[cfg(windows)]
static ENGINE: LazyLock<Option<SmartCropEngine>> = LazyLock::new(create_engine);

#[cfg(windows)]
fn engine() -> Option<&'static SmartCropEngine> {
    ENGINE.as_ref()
}

#[cfg(windows)]
fn create_engine() -> Option<SmartCropEngine> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let model_path = exe_dir.join("Models").join("yolox_nano.onnx");
    if !model_path.is_file() {
        crate::log::info(
            "MEDIA",
            &format!("smart crop model not found at {}", model_path.display()),
        );
        return None;
    }
    Some(SmartCropEngine::new(
        0,
        SmartCropEngineConfig {
            model_path,
            runtime_dir: Some(exe_dir),
            idle_timeout: IDLE_TIMEOUT,
            max_cache_entries: MAX_CACHE_ENTRIES,
            prefer_dml: false,
        },
    ))
}

/// Dominant subject of `image`, or `None` when the engine finds none (C# `GetDominantSubjectBounds`).
#[cfg(windows)]
#[must_use]
pub fn subject_bounds(image: &RgbaImage) -> Option<SubjectBounds> {
    let engine = engine()?;
    let (w, h) = dims(image)?;
    let stride = w.checked_mul(4)?;
    engine
        .analyze_bgra32(
            &bgra_bytes(image),
            [w, h, stride],
            (fingerprint(image), None),
        )
        .ok()
        .flatten()
}

/// The Linux build has no smart-crop engine, so no dominant subject is found.
#[cfg(not(windows))]
#[must_use]
pub fn subject_bounds(_image: &RgbaImage) -> Option<SubjectBounds> {
    None
}

/// Square `side` crop of `image` chosen by the engine, as `(x, y, side, side)`; `None` when the engine has no
/// answer (C# `GetSmartCropRect` returning null, which falls back to the centred square). `parent` is set when
/// `image` is a trimmed view of a larger artwork.
#[cfg(windows)]
#[must_use]
pub fn smart_square(
    image: &RgbaImage,
    side: u32,
    parent: Option<ParentCropInfo>,
) -> Option<(u32, u32, u32, u32)> {
    let engine = engine()?;
    let (w, h) = dims(image)?;
    let params = CropRequestParams {
        width: w,
        height: h,
        stride: w.checked_mul(4)?,
        target_square_size: i32::try_from(side).ok()?,
        use_object_detection: true,
        mode: 0,
    };
    let rect = engine
        .crop_bgra32(&bgra_bytes(image), params, (fingerprint(image), parent))
        .ok()??;
    inside(rect, image.dimensions())
}

/// The Linux build has no smart-crop engine, so the centred square is always used.
#[cfg(not(windows))]
#[must_use]
pub fn smart_square(
    _image: &RgbaImage,
    _side: u32,
    _parent: Option<ParentCropInfo>,
) -> Option<(u32, u32, u32, u32)> {
    None
}

/// Content fingerprint of `image`, the engine's cache key (C# `ArtworkFingerprint`).
#[must_use]
pub fn fingerprint(image: &RgbaImage) -> u64 {
    let Some((w, h)) = dims(image) else {
        return 0;
    };
    artwork_fingerprint_fnv1a(image.as_raw(), [w, h], [w, h])
}

fn dims(image: &RgbaImage) -> Option<(i32, i32)> {
    let (w, h) = image.dimensions();
    Some((i32::try_from(w).ok()?, i32::try_from(h).ok()?))
}

/// `rect` as unsigned pixels, when it lies inside `bounds`.
#[cfg(windows)]
fn inside(rect: CoreRect, (width, height): (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let x = u32::try_from(rect.x).ok()?;
    let y = u32::try_from(rect.y).ok()?;
    let w = u32::try_from(rect.width).ok()?;
    let h = u32::try_from(rect.height).ok()?;
    let fits = w > 0 && h > 0 && x.checked_add(w)? <= width && y.checked_add(h)? <= height;
    fits.then_some((x, y, w, h))
}
