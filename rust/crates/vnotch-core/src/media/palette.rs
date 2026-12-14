//! Dominant colour of album art, kept legible as an accent on the near-black notch.

/// Pixels sampled at most.
const MAX_SAMPLES: usize = 4096;
/// Total saturation weight below which the image counts as colourless.
const MIN_WEIGHT: f32 = 0.5;
/// Saturation range of the result.
const SAT_RANGE: (f32, f32) = (0.45, 1.0);
/// Brightness range of the result.
const VAL_RANGE: (f32, f32) = (0.65, 0.95);

/// The dominant colour of straight (non-premultiplied) `rgba` pixels as `[r, g, b]`: a saturation-weighted average of a
/// subsample, with saturation and brightness clamped so it reads on black. `None` for empty, transparent or grayscale art.
#[must_use]
pub fn dominant_color(rgba: &[u8]) -> Option<[u8; 3]> {
    let pixels = rgba.as_chunks::<4>().0;
    let step = (pixels.len() / MAX_SAMPLES).max(1);
    let (mut sum, mut weight) = ([0.0_f32; 3], 0.0_f32);
    for p in pixels.iter().step_by(step).filter(|p| p[3] >= 128) {
        let c = [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])];
        let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        if max < 24.0 {
            continue;
        }
        let sat = (max - min) / max;
        // Squared so vivid pixels outvote a wide dull background.
        let w = sat * sat * (max / 255.0);
        for (s, v) in sum.iter_mut().zip(c) {
            *s += v * w;
        }
        weight += w;
    }
    if weight < MIN_WEIGHT {
        return None;
    }
    let avg = sum.map(|s| s / weight / 255.0);
    let (max, min) = (avg[0].max(avg[1]).max(avg[2]), avg[0].min(avg[1]).min(avg[2]));
    if max <= f32::EPSILON || max - min <= f32::EPSILON {
        return None;
    }
    let sat = ((max - min) / max).clamp(SAT_RANGE.0, SAT_RANGE.1);
    let val = max.clamp(VAL_RANGE.0, VAL_RANGE.1);
    // Same hue, new saturation and brightness: the new max is `val`, the new min `val * (1 - sat)`.
    let scale = |c: f32| {
        let t = (c - min) / (max - min);
        let v = val * (1.0 - sat) + val * sat * t;
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    Some(avg.map(scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(px: [u8; 4], n: usize) -> Vec<u8> {
        px.iter().copied().cycle().take(n * 4).collect()
    }

    #[test]
    fn red_image_is_reddish() {
        let [r, g, b] = dominant_color(&flat([200, 20, 30, 255], 1000)).unwrap();
        assert!(r > 150 && r > g * 2 && r > b * 2, "{r} {g} {b}");
    }

    #[test]
    fn dark_color_is_lifted_to_stay_legible() {
        let [r, ..] = dominant_color(&flat([60, 0, 0, 255], 100)).unwrap();
        assert!(r >= 160);
    }

    #[test]
    fn vivid_minority_beats_gray_majority() {
        let mut px = flat([128, 128, 128, 255], 900);
        px.extend(flat([0, 0, 255, 255], 100));
        let [r, _, b] = dominant_color(&px).unwrap();
        assert!(b > r * 2);
    }

    #[test]
    fn grayscale_transparent_and_empty_have_no_color() {
        assert_eq!(dominant_color(&flat([90, 90, 90, 255], 100)), None);
        assert_eq!(dominant_color(&flat([255, 0, 0, 0], 100)), None);
        assert_eq!(dominant_color(&[]), None);
    }
}
