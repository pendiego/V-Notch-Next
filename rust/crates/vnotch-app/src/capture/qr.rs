//! QR code reading of a capture, with the pure-Rust `rqrr` detector.

use rqrr::PreparedImage;

use super::bitmap::Bitmap;

/// The text of the first QR code found in `bitmap`, or `None` when there is none that decodes.
#[must_use]
pub fn decode(bitmap: &Bitmap) -> Option<String> {
    let (w, h) = (
        usize::try_from(bitmap.width()).ok()?,
        usize::try_from(bitmap.height()).ok()?,
    );
    let mut image = PreparedImage::prepare_from_greyscale(w, h, |x, y| bitmap.luma(x, y));
    image
        .detect_grids()
        .iter()
        .find_map(|grid| grid.decode().ok().map(|(_, text)| text))
}

/// Whether a QR text is a web link the user may open (`http` or `https`).
#[must_use]
pub fn is_web_link(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    ["http://", "https://"].iter().any(|scheme| {
        lower
            .strip_prefix(scheme)
            .is_some_and(|rest| !rest.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::{Bitmap, decode, is_web_link};
    use qrcode::{Color, QrCode};

    /// Renders `text` as a QR code with 6-pixel modules and a 4-module quiet zone, as a BGRA bitmap.
    fn render(text: &str) -> Bitmap {
        let code = QrCode::new(text.as_bytes()).expect("encodes");
        let modules = code.width();
        let scale = 6;
        let side = (modules + 8) * scale;
        let mut bgra = vec![255_u8; side * side * 4];
        for my in 0..modules {
            for mx in 0..modules {
                if code[(mx, my)] != Color::Dark {
                    continue;
                }
                for py in 0..scale {
                    for px in 0..scale {
                        let x = (mx + 4) * scale + px;
                        let y = (my + 4) * scale + py;
                        let i = (y * side + x) * 4;
                        bgra[i..i + 3].fill(0);
                    }
                }
            }
        }
        let side_u32 = u32::try_from(side).expect("small");
        Bitmap::from_bgra(side_u32, side_u32, bgra).expect("sized")
    }

    #[test]
    fn decodes_a_rendered_code() {
        let text = "https://example.com/vnotch?q=1";
        assert_eq!(decode(&render(text)).as_deref(), Some(text));
    }

    #[test]
    fn a_blank_image_has_no_code() {
        let blank = Bitmap::from_bgra(64, 64, vec![255; 64 * 64 * 4]).expect("sized");
        assert_eq!(decode(&blank), None);
    }

    #[test]
    fn only_http_links_are_offered() {
        assert!(is_web_link("https://a.b"));
        assert!(is_web_link("  HTTP://x"));
        assert!(!is_web_link("https://"));
        assert!(!is_web_link("javascript:alert(1)"));
        assert!(!is_web_link("file:///C:/x"));
        assert!(!is_web_link("hello"));
    }
}
