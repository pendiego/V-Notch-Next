//! Pixel buffers of captures: top-down 32-bit BGRA rows, as GDI hands them over, with the conversions the
//! encoders and the recognisers need.

use std::io::Cursor;

use image::{ImageFormat, RgbaImage};

use super::geometry::Rect;

/// Bytes per pixel of a BGRA buffer.
const BPP: usize = 4;

/// A top-down image of `width` x `height` pixels in BGRA byte order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

impl Bitmap {
    /// Wraps a BGRA buffer; `None` when its length is not `width * height * 4`.
    #[must_use]
    pub fn from_bgra(width: u32, height: u32, bgra: Vec<u8>) -> Option<Self> {
        let expected = pixel_count(width, height)?.checked_mul(BPP)?;
        (bgra.len() == expected).then_some(Self {
            width,
            height,
            bgra,
        })
    }

    /// Converts an RGBA image; the alpha channel is dropped and the result is opaque.
    #[must_use]
    pub fn from_rgba(image: &RgbaImage) -> Self {
        let bgra = image
            .as_raw()
            .as_chunks::<BPP>()
            .0
            .iter()
            .flat_map(|px| [px[2], px[1], px[0], u8::MAX])
            .collect();
        Self {
            width: image.width(),
            height: image.height(),
            bgra,
        }
    }

    /// Width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The BGRA rows, top to bottom.
    #[must_use]
    pub fn bgra(&self) -> &[u8] {
        &self.bgra
    }

    /// Sets the alpha byte of every pixel to opaque; GDI leaves it zero for `BI_RGB` images.
    pub fn make_opaque(&mut self) {
        for px in self.bgra.as_chunks_mut::<BPP>().0 {
            px[3] = u8::MAX;
        }
    }

    /// The `[r, g, b]` of the pixel at (`x`, `y`), or `None` outside the image.
    #[must_use]
    pub fn pixel(&self, x: i32, y: i32) -> Option<[u8; 3]> {
        let index = self.index(x, y)?;
        let px = self.bgra.get(index..index + BPP)?;
        Some([px[2], px[1], px[0]])
    }

    /// Luma of the pixel at (`x`, `y`) with the integer Rec. 601 weights; 0 outside the image.
    #[must_use]
    pub fn luma(&self, x: usize, y: usize) -> u8 {
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
            return 0;
        };
        self.pixel(x, y).map_or(0, |[r, g, b]| {
            let weighted = 77 * u32::from(r) + 150 * u32::from(g) + 29 * u32::from(b);
            u8::try_from(weighted >> 8).unwrap_or(u8::MAX)
        })
    }

    /// The part of the image inside `area`, given in this image's pixels; `None` when they do not overlap.
    #[must_use]
    pub fn crop(&self, area: Rect) -> Option<Self> {
        let whole = Rect {
            x: 0,
            y: 0,
            width: i32::try_from(self.width).ok()?,
            height: i32::try_from(self.height).ok()?,
        };
        let r = area.clip(whole)?;
        let row = usize::try_from(r.width).ok()? * BPP;
        let mut bgra = Vec::with_capacity(row * usize::try_from(r.height).ok()?);
        for y in r.y..r.y + r.height {
            let start = self.index(r.x, y)?;
            bgra.extend_from_slice(self.bgra.get(start..start + row)?);
        }
        Self::from_bgra(
            u32::try_from(r.width).ok()?,
            u32::try_from(r.height).ok()?,
            bgra,
        )
    }

    /// The same image at half brightness, alpha unchanged, for the dimmed backdrop of an area selection.
    #[must_use]
    pub fn dimmed(&self) -> Vec<u8> {
        self.bgra
            .as_chunks::<BPP>()
            .0
            .iter()
            .flat_map(|px| [px[0] >> 1, px[1] >> 1, px[2] >> 1, px[3]])
            .collect()
    }

    /// The image as a PNG file.
    ///
    /// # Errors
    /// Returns a message when the encoder rejects the image.
    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        let rgba: Vec<u8> = self
            .bgra
            .as_chunks::<BPP>()
            .0
            .iter()
            .flat_map(|px| [px[2], px[1], px[0], u8::MAX])
            .collect();
        let image = RgbaImage::from_raw(self.width, self.height, rgba)
            .ok_or_else(|| "image size does not match its pixels".to_owned())?;
        let mut out = Cursor::new(Vec::new());
        image
            .write_to(&mut out, ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        Ok(out.into_inner())
    }

    /// Byte index of the pixel at (`x`, `y`), or `None` outside the image.
    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let x = usize::try_from(x).ok()?;
        let y = usize::try_from(y).ok()?;
        if x >= usize::try_from(self.width).ok()? || y >= usize::try_from(self.height).ok()? {
            return None;
        }
        Some((y * usize::try_from(self.width).ok()? + x) * BPP)
    }
}

/// `width * height`, or `None` when the product overflows.
fn pixel_count(width: u32, height: u32) -> Option<usize> {
    usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)
}

#[cfg(test)]
mod tests {
    use super::{Bitmap, Rect};

    /// A 3 x 2 image whose pixel (x, y) is `[x, y, x + y]` as RGB.
    fn gradient() -> Bitmap {
        let mut bgra = Vec::new();
        for y in 0..2_u8 {
            for x in 0..3_u8 {
                bgra.extend_from_slice(&[x + y, y, x, 0]);
            }
        }
        Bitmap::from_bgra(3, 2, bgra).expect("sized buffer")
    }

    #[test]
    fn rejects_a_buffer_of_the_wrong_length() {
        assert!(Bitmap::from_bgra(2, 2, vec![0; 15]).is_none());
        assert!(Bitmap::from_bgra(2, 2, vec![0; 16]).is_some());
    }

    #[test]
    fn pixels_come_out_as_rgb() {
        let b = gradient();
        assert_eq!(b.pixel(2, 1), Some([2, 1, 3]));
        assert_eq!(b.pixel(3, 0), None);
        assert_eq!(b.pixel(-1, 0), None);
    }

    #[test]
    fn crop_copies_the_rows_inside_the_area() {
        let b = gradient();
        let c = b
            .crop(Rect {
                x: 1,
                y: 0,
                width: 5,
                height: 1,
            })
            .expect("overlap");
        assert_eq!((c.width(), c.height()), (2, 1));
        assert_eq!(c.pixel(0, 0), Some([1, 0, 1]));
        assert_eq!(c.pixel(1, 0), Some([2, 0, 2]));
        assert!(
            b.crop(Rect {
                x: 9,
                y: 9,
                width: 1,
                height: 1
            })
            .is_none()
        );
    }

    #[test]
    fn dimmed_halves_colour_and_keeps_alpha() {
        let mut b = gradient();
        b.make_opaque();
        let d = b.dimmed();
        assert_eq!(&d[..4], &[0, 0, 0, 255]);
        assert_eq!(&d[4..8], &[0, 0, 0, 255]);
        let px = &b.bgra()[8..12];
        assert_eq!(&d[8..12], &[px[0] >> 1, px[1] >> 1, px[2] >> 1, 255]);
    }

    #[test]
    fn luma_uses_integer_weights() {
        let white = Bitmap::from_bgra(1, 1, vec![255, 255, 255, 255]).expect("sized");
        assert_eq!(white.luma(0, 0), 255);
        let green = Bitmap::from_bgra(1, 1, vec![0, 255, 0, 255]).expect("sized");
        assert_eq!(green.luma(0, 0), 149);
        assert_eq!(green.luma(5, 5), 0);
    }

    #[test]
    fn png_round_trips_through_the_decoder() {
        let b = gradient();
        let png = b.to_png().expect("encodes");
        let decoded = image::load_from_memory(&png).expect("decodes").to_rgba8();
        let back = Bitmap::from_rgba(&decoded);
        assert_eq!(back.pixel(2, 1), Some([2, 1, 3]));
        assert_eq!((back.width(), back.height()), (3, 2));
    }
}
