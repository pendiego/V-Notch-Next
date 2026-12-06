//! Crop bounds of an app icon (C# `AppNotificationService.TryComputeIconCropBounds`).

/// Alpha at or above this value counts as icon content.
pub const ALPHA_THRESHOLD: u8 = 8;

/// A BGRA pixel buffer: `stride` bytes per row, four bytes per pixel.
#[derive(Debug, Clone, Copy)]
pub struct Pixels<'a> {
    /// Pixel bytes, `B G R A` per pixel.
    pub bgra: &'a [u8],
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// Bytes per row.
    pub stride: usize,
}

/// Where the icon content sits, padded by one pixel and clamped to the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropBounds {
    /// Left edge in pixels.
    pub x: usize,
    /// Top edge in pixels.
    pub y: usize,
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// The bounds differ from the whole image.
    pub should_crop: bool,
}

/// Bounds of the pixels whose alpha reaches [`ALPHA_THRESHOLD`]. `None` when no pixel does.
#[must_use]
pub fn crop_bounds(pixels: &Pixels<'_>) -> Option<CropBounds> {
    let (mut min_x, mut min_y) = (usize::MAX, usize::MAX);
    let (mut max_x, mut max_y) = (0, 0);
    for y in 0..pixels.height {
        let row_start = y * pixels.stride;
        for x in 0..pixels.width {
            let alpha = pixels.bgra.get(row_start + x * 4 + 3).copied().unwrap_or(0);
            if alpha >= ALPHA_THRESHOLD {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x == usize::MAX {
        return None;
    }
    let x = min_x.saturating_sub(1);
    let y = min_y.saturating_sub(1);
    let right = (max_x + 1).min(pixels.width - 1);
    let bottom = (max_y + 1).min(pixels.height - 1);
    let width = right - x + 1;
    let height = bottom - y + 1;
    let whole = x == 0 && y == 0 && width == pixels.width && height == pixels.height;
    Some(CropBounds {
        x,
        y,
        width,
        height,
        should_crop: !whole,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: usize, height: usize, opaque: &[(usize, usize)]) -> Vec<u8> {
        let mut bgra = vec![0u8; width * height * 4];
        for &(x, y) in opaque {
            let i = (y * width + x) * 4;
            bgra[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
        bgra
    }

    fn bounds(width: usize, height: usize, opaque: &[(usize, usize)]) -> Option<CropBounds> {
        let bgra = image(width, height, opaque);
        crop_bounds(&Pixels {
            bgra: &bgra,
            width,
            height,
            stride: width * 4,
        })
    }

    #[test]
    fn transparent_icon_has_no_bounds() {
        assert_eq!(bounds(4, 4, &[]), None);
    }

    #[test]
    fn padding_that_reaches_the_edge_does_not_crop() {
        let b = bounds(4, 4, &[(1, 1), (2, 2)]).expect("opaque");
        assert_eq!((b.x, b.y, b.width, b.height), (0, 0, 4, 4));
        assert!(!b.should_crop);
    }

    #[test]
    fn centred_icon_crops_with_one_pixel_margin() {
        let b = bounds(10, 10, &[(4, 4), (5, 5)]).expect("opaque");
        assert_eq!((b.x, b.y, b.width, b.height), (3, 3, 4, 4));
        assert!(b.should_crop);
    }
}
