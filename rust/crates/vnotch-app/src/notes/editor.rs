//! The note body's layout and caret. DirectWrite lays the text out at the editor's width, so the caret's place and the
//! place a click lands follow the wrapped lines exactly as they are drawn.
//!
//! The layout is kept from the last paint; input handlers, which have no drawing context, read the kept layout.

use std::cell::RefCell;

use windows::Win32::Graphics::DirectWrite::{DWRITE_HIT_TEST_METRICS, IDWriteTextLayout};
use windows::core::{BOOL, Result};

use crate::draw::{Color, DrawCx, FitText, Weight};

/// What a kept layout was built from: the text generation, the wrap width and the font size, as bits.
type Key = (u64, u32, u32);

/// The body's layout, rebuilt only when the text, the width or the size changes.
#[derive(Default)]
pub struct Editor {
    laid: RefCell<Option<(Key, IDWriteTextLayout)>>,
}

impl Editor {
    /// The layout of `text` at `width_px` wrapped, with `size_px` text. `generation` changes with every edit, so the
    /// cache never serves stale text.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` call.
    pub fn layout(
        &self,
        cx: &DrawCx<'_>,
        (text, generation): (&str, u64),
        (width_px, size_px, line_px): (f32, f32, f32),
    ) -> Result<IDWriteTextLayout> {
        let key = (generation, width_px.to_bits(), size_px.to_bits());
        if let Some((kept, layout)) = self.laid.borrow().as_ref()
            && *kept == key
        {
            return Ok(layout.clone());
        }
        let block = FitText {
            text,
            size: size_px,
            line_height: line_px,
            weight: Weight::Regular,
            color: Color::WHITE,
            centered: false,
        };
        let (layout, _, _) = cx.layout_text(&block, Some(width_px))?;
        *self.laid.borrow_mut() = Some((key, layout.clone()));
        Ok(layout)
    }

    /// The layout from the last paint, if any.
    #[must_use]
    pub fn kept(&self) -> Option<IDWriteTextLayout> {
        self.laid
            .borrow()
            .as_ref()
            .map(|(_, layout)| layout.clone())
    }
}

/// The caret's `(x, top)` in layout pixels for the UTF-16 position `units`.
#[must_use]
pub fn caret_at(layout: &IDWriteTextLayout, units: u32) -> Option<(f32, f32)> {
    let (mut x, mut top) = (0.0_f32, 0.0_f32);
    let mut metrics = DWRITE_HIT_TEST_METRICS::default();
    // SAFETY: the out-pointers and the metrics are valid for the call; the layout is live.
    unsafe { layout.HitTestTextPosition(units, false, &raw mut x, &raw mut top, &raw mut metrics) }
        .ok()?;
    Some((x, top))
}

/// The UTF-16 caret position nearest to the layout pixel `(x, y)`.
#[must_use]
pub fn position_at(layout: &IDWriteTextLayout, x: f32, y: f32) -> Option<u32> {
    let (mut trailing, mut inside) = (BOOL(0), BOOL(0));
    let mut metrics = DWRITE_HIT_TEST_METRICS::default();
    // SAFETY: the out-pointers and the metrics are valid for the call; the layout is live.
    unsafe { layout.HitTestPoint(x, y, &raw mut trailing, &raw mut inside, &raw mut metrics) }
        .ok()?;
    Some(
        metrics.textPosition
            + if trailing.as_bool() {
                metrics.length
            } else {
                0
            },
    )
}

/// The number of layout pixels from the top of the first line to the bottom of the last.
#[must_use]
pub fn height_of(layout: &IDWriteTextLayout) -> f32 {
    let mut metrics = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
    // SAFETY: `metrics` is a valid out-struct for the call; the layout is live.
    match unsafe { layout.GetMetrics(&raw mut metrics) } {
        Ok(()) => metrics.height,
        Err(_) => 0.0,
    }
}
