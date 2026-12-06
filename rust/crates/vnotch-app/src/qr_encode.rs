//! QR codes for the clipboard page: text encoded at error correction level M (version chosen
//! automatically) and rendered as a black-on-white bitmap with the standard quiet zone.

use qrcode::{Color, EcLevel, QrCode};

use crate::clipboard_bitmaps::Bgra;

/// Largest text a QR code holds at level M in byte mode (version 40).
pub const MAX_BYTES: usize = 2331;
/// Quiet zone around the code, in modules.
const QUIET_ZONE: usize = 4;
/// Longest side of the rendered bitmap in pixels, when a module can be drawn that large.
const TARGET_PIXELS: usize = 512;

/// A QR code as a square of modules; `true` is dark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    width: usize,
    dark: Vec<bool>,
}

impl QrMatrix {
    /// Modules along one side, without the quiet zone.
    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    /// Whether the module at column `x`, row `y` is dark.
    #[must_use]
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.width + x]
    }
}

/// The QR code of `text` at error correction level M, or `None` when it is empty or longer than
/// [`MAX_BYTES`] bytes.
#[must_use]
pub fn encode(text: &str) -> Option<QrMatrix> {
    if text.is_empty() || text.len() > MAX_BYTES {
        return None;
    }
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
    let width = code.width();
    let dark = code
        .to_colors()
        .into_iter()
        .map(|color| color == Color::Dark)
        .collect();
    Some(QrMatrix { width, dark })
}

/// The code as a BGRA bitmap: black modules on a white card, the quiet zone included, each module
/// a whole number of pixels.
#[must_use]
pub fn to_bgra(matrix: &QrMatrix) -> Bgra {
    let modules = matrix.width() + 2 * QUIET_ZONE;
    let scale = (TARGET_PIXELS / modules).max(1);
    let side = modules * scale;
    let mut pixels = vec![255u8; side * side * 4];
    for y in 0..matrix.width() {
        for x in 0..matrix.width() {
            if matrix.is_dark(x, y) {
                paint_module(&mut pixels, side, scale, (x + QUIET_ZONE, y + QUIET_ZONE));
            }
        }
    }
    Bgra {
        width: u32::try_from(side).unwrap_or(0),
        height: u32::try_from(side).unwrap_or(0),
        pixels,
    }
}

/// Blackens the `scale` x `scale` pixels of module `(column, row)` of a `side`-pixel square.
fn paint_module(pixels: &mut [u8], side: usize, scale: usize, (column, row): (usize, usize)) {
    for py in row * scale..(row + 1) * scale {
        for px in column * scale..(column + 1) * scale {
            let at = (py * side + px) * 4;
            pixels[at..at + 3].fill(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_BYTES, QUIET_ZONE, QrMatrix, encode, to_bgra};

    /// The 15 format-information bits as read from the first copy (ISO/IEC 18004, clause 7.9.1).
    fn format_word(m: &QrMatrix) -> u16 {
        const ORDER: [(usize, usize); 15] = [
            (0, 8),
            (1, 8),
            (2, 8),
            (3, 8),
            (4, 8),
            (5, 8),
            (7, 8),
            (8, 8),
            (8, 7),
            (8, 5),
            (8, 4),
            (8, 3),
            (8, 2),
            (8, 1),
            (8, 0),
        ];
        ORDER.iter().fold(0u16, |word, &(x, y)| {
            (word << 1) | u16::from(m.is_dark(x, y))
        })
    }

    /// Whether a 15-bit format word is a multiple of the BCH generator x^10+x^8+x^5+x^4+x^2+x+1.
    fn bch_valid(word: u16) -> bool {
        let mut rest = u32::from(word);
        for shift in (0..=4u32).rev() {
            if rest & (1 << (shift + 10)) != 0 {
                rest ^= 0x537 << shift;
            }
        }
        rest == 0
    }

    fn finder_at(m: &QrMatrix, (x0, y0): (usize, usize)) -> bool {
        (0..7).all(|dy| {
            (0..7).all(|dx| {
                let ring = dx == 0 || dx == 6 || dy == 0 || dy == 6;
                let core = (2..=4).contains(&dx) && (2..=4).contains(&dy);
                m.is_dark(x0 + dx, y0 + dy) == (ring || core)
            })
        })
    }

    #[test]
    fn rejects_empty_and_oversize_text() {
        assert!(encode("").is_none());
        assert!(encode(&"x".repeat(MAX_BYTES + 1)).is_none());
        let largest = encode(&"x".repeat(MAX_BYTES)).expect("version 40 holds the maximum");
        assert_eq!(largest.width(), 177);
    }

    #[test]
    fn small_code_has_finders_timing_and_dark_module() {
        let m = encode("HELLO WORLD").expect("encodes");
        let w = m.width();
        assert_eq!(w, 21, "version 1");
        for origin in [(0, 0), (w - 7, 0), (0, w - 7)] {
            assert!(finder_at(&m, origin), "finder at {origin:?}");
        }
        for i in 8..w - 8 {
            assert_eq!(m.is_dark(i, 6), i % 2 == 0, "horizontal timing at {i}");
            assert_eq!(m.is_dark(6, i), i % 2 == 0, "vertical timing at {i}");
        }
        assert!(m.is_dark(8, w - 8), "always-dark module");
    }

    #[test]
    fn format_information_is_level_m_with_a_valid_mask() {
        let m = encode("HELLO WORLD").expect("encodes");
        let word = format_word(&m) ^ 0x5412;
        assert!(bch_valid(word), "BCH check bits match the data bits");
        let data = word >> 10;
        assert_eq!(data >> 3, 0b00, "error correction indicator M");
    }

    #[test]
    fn bitmap_has_white_quiet_zone_and_black_modules() {
        let m = encode("A").expect("encodes");
        let img = to_bgra(&m);
        let modules = m.width() + 2 * QUIET_ZONE;
        let side = img.width as usize;
        assert_eq!(img.height as usize, side);
        assert_eq!(img.pixels.len(), side * side * 4);
        assert_eq!(side % modules, 0, "whole pixels per module");
        assert_eq!(
            &img.pixels[..4],
            &[255, 255, 255, 255],
            "top-left is quiet zone"
        );
        let scale = side / modules;
        let first = (QUIET_ZONE * scale * side + QUIET_ZONE * scale) * 4;
        assert_eq!(
            &img.pixels[first..first + 3],
            &[0, 0, 0],
            "finder corner is dark"
        );
    }

    #[test]
    fn decodes_back_to_the_same_text() {
        for text in [
            "HELLO WORLD",
            "https://example.com/path?q=1&r=two",
            "Olá, mundo — 你好",
        ] {
            let m = encode(text).expect("encodes");
            let scale = 4;
            let side = (m.width() + 2 * QUIET_ZONE) * scale;
            let mut img = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| {
                let (mx, my) = (x / scale, y / scale);
                let inside = |v: usize| v >= QUIET_ZONE && v - QUIET_ZONE < m.width();
                if inside(mx) && inside(my) && m.is_dark(mx - QUIET_ZONE, my - QUIET_ZONE) {
                    0
                } else {
                    255
                }
            });
            let mut grids = img.detect_grids();
            assert_eq!(grids.len(), 1, "one code found for {text:?}");
            let (_, decoded) = grids.remove(0).decode().expect("decodes");
            assert_eq!(decoded, text);
        }
    }
}
