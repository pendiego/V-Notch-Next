//! Album art as Direct2D bitmaps: one cached device bitmap per decoded image, and a rounded-square fill.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Matrix3x2, Result};
use std::cell::RefCell;
use std::mem::ManuallyDrop;

#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, D2D1_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
    ID2D1Bitmap1,
};
#[cfg(windows)]
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
#[cfg(windows)]
use windows::core::{Interface, Result};
#[cfg(windows)]
use windows_numerics::Matrix3x2;

#[cfg(windows)]
use crate::draw::DrawCx;
use crate::media_art::Artwork;

/// Device bitmap of one decoded image, made for one device context.
struct Cached {
    generation: u64,
    device: usize,
    #[cfg(windows)]
    bitmap: ID2D1Bitmap1,
}

/// Keeps the device bitmap of the last image drawn, so a frame does not upload the pixels again.
#[derive(Default)]
pub(super) struct ArtCache {
    cached: RefCell<Option<Cached>>,
}

impl ArtCache {
    #[cfg(windows)]
    /// The device bitmap of `art` on `cx`'s device context, uploading it when the image or context changed.
    pub(super) fn bitmap(&self, cx: &DrawCx<'_>, art: &Artwork) -> Result<ID2D1Bitmap1> {
        let device = cx.dc.as_raw() as usize;
        if let Some(cached) = self.cached.borrow().as_ref()
            && cached.generation == art.generation
            && cached.device == device
        {
            return Ok(cached.bitmap.clone());
        }
        let bitmap = upload(cx, art)?;
        *self.cached.borrow_mut() = Some(Cached {
            generation: art.generation,
            device,
            bitmap: bitmap.clone(),
        });
        Ok(bitmap)
    }

    #[cfg(windows)]
    /// Fills `shape` (pixels) with `art` stretched over its bounds, at `opacity` times the context fade.
    pub(super) fn fill(&self, cx: &DrawCx<'_>, shape: ArtShape, art: &Artwork) -> Result<()> {
        let bitmap = self.bitmap(cx, art)?;
        fill_with(cx, &bitmap, shape, art)
    }
}

/// Where and how art is filled: a rounded rectangle in pixels and an opacity.
#[derive(Debug, Clone, Copy)]
pub(super) struct ArtShape {
    /// Bounds in pixels; the art is stretched over them.
    pub rect: D2D_RECT_F,
    /// Corner radius in pixels.
    pub radius: f32,
    /// Opacity, multiplied by the context fade.
    pub opacity: f32,
}

#[cfg(windows)]
/// Copies the premultiplied pixels of `art` into a new device bitmap.
fn upload(cx: &DrawCx<'_>, art: &Artwork) -> Result<ID2D1Bitmap1> {
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: ManuallyDrop::new(None),
    };
    let size = D2D_SIZE_U {
        width: art.width,
        height: art.height,
    };
    // SAFETY: `bgra` holds `width * height * 4` premultiplied bytes and outlives the call; Direct2D copies
    // them into the bitmap.
    unsafe {
        cx.dc.CreateBitmap(
            size,
            Some(art.bgra.as_ptr().cast()),
            art.width * 4,
            &raw const props,
        )
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Artwork is at most a few hundred pixels wide, well inside f32's exact integer range"
)]
#[cfg(windows)]
fn fill_with(cx: &DrawCx<'_>, bitmap: &ID2D1Bitmap1, shape: ArtShape, art: &Artwork) -> Result<()> {
    let ArtShape {
        rect,
        radius,
        opacity,
    } = shape;
    let props = D2D1_BRUSH_PROPERTIES {
        opacity: cx.alpha * opacity,
        transform: Matrix3x2::identity(),
    };
    let matrix = Matrix3x2 {
        M11: (rect.right - rect.left) / art.width as f32,
        M12: 0.0,
        M21: 0.0,
        M22: (rect.bottom - rect.top) / art.height as f32,
        M31: rect.left,
        M32: rect.top,
    };
    let shape = D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: plain COM calls on live objects; `props`, `matrix` and `shape` outlive their calls.
    unsafe {
        let brush = cx
            .dc
            .CreateBitmapBrush(bitmap, None, Some(&raw const props))?;
        brush.SetTransform(&raw const matrix);
        cx.dc.FillRoundedRectangle(&raw const shape, &brush);
    }
    Ok(())
}
