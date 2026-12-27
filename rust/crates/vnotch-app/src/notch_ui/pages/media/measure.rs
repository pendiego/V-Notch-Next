//! Text widths for the title and artist rows. The rows scroll when their text is wider than the row, so the page needs
//! the width Slint will lay the text out at: `DirectWrite` with the notch window's font (`Segoe UI`) and the row's
//! weight gives the same advances without a round trip through the renderer.

#[cfg(windows)]
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_REGULAR, DWRITE_TEXT_METRICS, DWriteCreateFactory,
    IDWriteFactory,
};
#[cfg(windows)]
use windows::core::w;

/// Average advance of a glyph in em, for the estimate used when `DirectWrite` is unavailable.
const ESTIMATE_EM: f64 = 0.56;

/// A `DirectWrite` factory; widths fall back to a character-count estimate when it cannot be made.
#[cfg(windows)]
pub(in crate::notch_ui::pages) struct Measure(Option<IDWriteFactory>);
#[cfg(not(windows))]
pub(in crate::notch_ui::pages) struct Measure;

impl Measure {
    #[cfg(windows)]
    /// Creates the measurer.
    pub(in crate::notch_ui::pages) fn new() -> Self {
        // SAFETY: standard COM factory creation; a failure selects the estimate.
        Self(unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) }.ok())
    }
    #[cfg(not(windows))]
    /// Creates the measurer; without DirectWrite the widths are estimates.
    pub(in crate::notch_ui::pages) fn new() -> Self {
        Self
    }

    #[cfg(windows)]
    /// Width in DIPs of `text` at `size` DIPs, bold or regular.
    pub(in crate::notch_ui::pages) fn width(&self, text: &str, size: f32, bold: bool) -> f64 {
        self.layout_width(text, size, bold)
            .unwrap_or_else(|| text.chars().count() as f64 * f64::from(size) * ESTIMATE_EM)
    }
    #[cfg(not(windows))]
    /// Width in DIPs of `text` at `size` DIPs, estimated from its character count.
    pub(in crate::notch_ui::pages) fn width(&self, text: &str, size: f32, _bold: bool) -> f64 {
        text.chars().count() as f64 * f64::from(size) * ESTIMATE_EM
    }

    #[cfg(windows)]
    fn layout_width(&self, text: &str, size: f32, bold: bool) -> Option<f64> {
        let factory = self.0.as_ref()?;
        let units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: plain COM calls on a live factory; every argument outlives its call.
        unsafe {
            let format = factory
                .CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    if bold {
                        DWRITE_FONT_WEIGHT_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_REGULAR
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
                .ok()?;
            let layout = factory
                .CreateTextLayout(&units, &format, 4096.0, 4096.0)
                .ok()?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&raw mut metrics).ok()?;
            Some(f64::from(metrics.widthIncludingTrailingWhitespace))
        }
    }
}
