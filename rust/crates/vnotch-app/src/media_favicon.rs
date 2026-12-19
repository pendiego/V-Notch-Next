//! Site favicon lookup and the check that an SMTC thumbnail is only the browser's own icon.
//! The caller decides whether the network may be used (artwork lookup, never local-only).

use std::io::Read;
use std::time::Duration;

use reqwest::blocking::Client;

const TIMEOUT: Duration = Duration::from_secs(2);
const MAX_BYTES: u64 = 1024 * 1024;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) VNotch";
/// Side of the normalised comparison grid.
const GRID: u32 = 16;
/// Largest average per-channel difference (0..=1) that still counts as the browser icon.
const SAME_ICON: f32 = 0.14;

/// The result of fetching a site's favicon: bytes, a definitive miss (do not retry), or a temporary failure.
pub enum FetchOutcome {
    /// The favicon bytes.
    Found(Vec<u8>),
    /// The site has no usable favicon (missing or empty).
    Missing,
    /// The network failed or timed out; a later retry may succeed.
    Retry,
}

/// Fetches `<origin>/favicon.ico`. `origin` is already validated as HTTP(S) by the engine.
pub fn fetch(origin: &str) -> Option<Vec<u8>> {
    match fetch_outcome(origin) {
        FetchOutcome::Found(bytes) => Some(bytes),
        FetchOutcome::Missing | FetchOutcome::Retry => None,
    }
}

/// Fetches `<origin>/favicon.ico` and tells a definitive miss from a temporary failure.
pub fn fetch_outcome(origin: &str) -> FetchOutcome {
    let url = format!("{}/favicon.ico", origin.trim_end_matches('/'));
    let Ok(client) = Client::builder()
        .timeout(TIMEOUT)
        .user_agent(USER_AGENT)
        .build()
    else {
        return FetchOutcome::Retry;
    };
    let Ok(response) = client.get(url).send() else {
        return FetchOutcome::Retry;
    };
    let status = response.status();
    if status.is_client_error() {
        return FetchOutcome::Missing;
    }
    if !status.is_success() {
        return FetchOutcome::Retry;
    }
    if response.content_length().is_some_and(|n| n > MAX_BYTES) {
        return FetchOutcome::Missing;
    }
    let mut bytes = Vec::new();
    if response
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return FetchOutcome::Retry;
    }
    if bytes.is_empty() || bytes.len() as u64 > MAX_BYTES {
        FetchOutcome::Missing
    } else {
        FetchOutcome::Found(bytes)
    }
}

/// Whether `image_bytes` is the icon of the browser process identified by `source_app_id`.
#[cfg(windows)]
pub fn matches_browser_icon(image_bytes: &[u8], source_app_id: &str) -> bool {
    let Some(exec) = vnotch_rust::sys::m10::resolve_source_process_ids(source_app_id)
        .into_iter()
        .find_map(|pid| {
            vnotch_rust::sys::m04::process_startup::resolve_process_name_and_exec_utf8(pid)
                .map(|(_, exec)| exec)
        })
    else {
        crate::log::info("MEDIA", "browser-icon diff=none (no browser process)");
        return false;
    };
    let Some(icon) = crate::app_icon::extract(&exec) else {
        crate::log::info("MEDIA", "browser-icon diff=none (no executable icon)");
        return false;
    };
    let Some(diff) = icon_difference(image_bytes, icon.width, icon.height, &icon.bgra) else {
        crate::log::info("MEDIA", "browser-icon diff=none (undecodable image)");
        return false;
    };
    let matches = diff < SAME_ICON;
    crate::log::info(
        "MEDIA",
        &format!("browser-icon diff={diff:.3} match={matches}"),
    );
    matches
}

#[cfg(not(windows))]
pub fn matches_browser_icon(_image_bytes: &[u8], _source_app_id: &str) -> bool {
    false
}

/// The minimum average per-channel difference between a decoded image and a premultiplied BGRA icon,
/// compositing both over black and white; `None` when either image cannot be decoded.
fn icon_difference(image_bytes: &[u8], width: u32, height: u32, bgra: &[u8]) -> Option<f32> {
    let image = image::load_from_memory(image_bytes).ok()?;
    let smtc = image.to_rgba8();
    let smtc = image::imageops::resize(&smtc, GRID, GRID, image::imageops::FilterType::Triangle);
    let icon = icon_rgba(width, height, bgra)?;
    let icon = image::imageops::resize(&icon, GRID, GRID, image::imageops::FilterType::Triangle);
    Some(
        [0u8, 255]
            .into_iter()
            .map(|bg| mean_difference(&smtc, &icon, bg))
            .fold(f32::INFINITY, f32::min),
    )
}

fn similar_icon(image_bytes: &[u8], width: u32, height: u32, bgra: &[u8]) -> bool {
    icon_difference(image_bytes, width, height, bgra).is_some_and(|diff| diff < SAME_ICON)
}

fn icon_rgba(width: u32, height: u32, bgra: &[u8]) -> Option<image::RgbaImage> {
    if width == 0 || height == 0 || bgra.len() != (width * height * 4) as usize {
        return None;
    }
    let mut rgba = vec![0u8; bgra.len()];
    for (src, dst) in bgra.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
        let alpha = src[3];
        let straight = |channel: u8| {
            if alpha == 0 {
                0
            } else {
                u8::try_from(u32::from(channel) * 255 / u32::from(alpha)).unwrap_or(255)
            }
        };
        dst[0] = straight(src[2]);
        dst[1] = straight(src[1]);
        dst[2] = straight(src[0]);
        dst[3] = alpha;
    }
    image::RgbaImage::from_raw(width, height, rgba)
}

fn mean_difference(a: &image::RgbaImage, b: &image::RgbaImage, background: u8) -> f32 {
    let count = a.pixels().len().max(1) as f64;
    let sum: f64 = a
        .pixels()
        .zip(b.pixels())
        .map(|(a, b)| {
            let channel = |image: &image::Rgba<u8>, index: usize| {
                let alpha = f64::from(image[3]) / 255.0;
                f64::from(image[index]) * alpha + f64::from(background) * (1.0 - alpha)
            };
            (0..3)
                .map(|i| (channel(a, i) - channel(b, i)).abs())
                .sum::<f64>()
        })
        .sum();
    (sum / (count * 3.0 * 255.0)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_icons_match() {
        // 2x2 red icon as premultiplied BGRA.
        let bgra = [
            0u8, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255,
        ];
        let png = {
            let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            image.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        assert!(similar_icon(&png, 2, 2, &bgra));
        let blue = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 255, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        blue.write_to(&mut out, image::ImageFormat::Png).unwrap();
        assert!(!similar_icon(&out.into_inner(), 2, 2, &bgra));
    }
}
