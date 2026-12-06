//! The notch's drop shadow: WPF `NotchShadow` (`MainWindow.xaml`: blur 20, depth 4, opacity 0.6, `Direction` 270).
//!
//! The shadow is rendered into a bitmap once per notch shape and drawn from it while the shape holds still, so a
//! resting notch costs one bitmap draw per frame. The silhouette (body and both ears) casts the shadow, as the
//! C# `NotchBorderShadow` and `LeftShadowEar`/`RightShadowEar` do.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_ROUNDED_RECT, ID2D1Bitmap1,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;

use super::{EAR_HEIGHT_DIP, EAR_WIDTH_DIP, Painter, Scene, TRANSPARENT};
use crate::draw::{Color, DrawCx};
use crate::icon_data;
use crate::widgets::effects::{self, Shadow};

/// WPF `NotchShadow`; `Direction="270"` casts it up, so `depth` is negative.
pub(super) const NOTCH_SHADOW: Shadow = Shadow {
    blur: 20.0,
    depth: -4.0,
    opacity: 0.6,
};

/// The notch geometry a shadow is rendered for, in pixels.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Shape {
    width: f32,
    height: f32,
    radius: f32,
    round_top: bool,
    ears: bool,
    scale: f32,
}

impl Shape {
    fn of(scene: &Scene) -> Self {
        Self {
            width: scene.width,
            height: scene.height,
            radius: scene.radius,
            round_top: scene.round_top,
            ears: scene.ears,
            scale: scene.scale,
        }
    }

    /// How far the silhouette rises above the body's resting top: the rounded corners hang above the screen edge.
    fn top_extra(self) -> f32 {
        if self.round_top { 0.0 } else { self.radius }
    }
}

/// Space around the silhouette that holds the blurred shadow, in pixels.
fn shadow_margin(scale: f32) -> f32 {
    (NOTCH_SHADOW.blur + NOTCH_SHADOW.depth.abs() + 2.0) * scale
}

/// A rendered shadow of `shape`; the silhouette's top-left corner sits at `(margin, margin)` in `bitmap`.
pub(super) struct Cached {
    shape: Shape,
    margin: f32,
    size: (f32, f32),
    bitmap: ID2D1Bitmap1,
}

impl Painter {
    /// Draws the notch shadow behind the body whose left edge is `left`, re-rendering it only when the shape changed.
    ///
    /// # Errors
    /// Returns the failing Direct2D call.
    pub(super) fn draw_notch_shadow(&self, left: f32, scene: &Scene) -> Result<()> {
        let shape = Shape::of(scene);
        let mut cache = self.shadow_cache.borrow_mut();
        let fresh = cache.as_ref().is_some_and(|c| c.shape == shape);
        if !fresh {
            *cache = Some(self.render_shadow(shape)?);
        }
        let Some(c) = cache.as_ref() else {
            return Ok(());
        };
        let top = scene.top - shape.top_extra() - c.margin;
        let dest = D2D_RECT_F {
            left: left - c.margin,
            top,
            right: left - c.margin + c.size.0,
            bottom: top + c.size.1,
        };
        // SAFETY: `dest` outlives the call; the cached bitmap belongs to this painter's device.
        unsafe {
            self.dc.DrawBitmap(
                &c.bitmap,
                Some(&raw const dest),
                scene.notch_alpha,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        }
        Ok(())
    }

    /// Creates a bitmap holding the shadow of `shape`.
    ///
    /// # Errors
    /// Returns the failing Direct2D call.
    fn render_shadow(&self, shape: Shape) -> Result<Cached> {
        let margin = shadow_margin(shape.scale);
        let size = D2D_SIZE_U {
            width: (shape.width + 2.0 * margin).ceil() as u32,
            height: (shape.top_extra() + shape.height + 2.0 * margin).ceil() as u32,
        };
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        // SAFETY: `props` outlives the call; the bitmap is created on the shadow context's device.
        let bitmap = unsafe {
            self.shadow_dc
                .CreateBitmap(size, None, 0, &raw const props)?
        };
        self.paint_shadow(&bitmap, shape, margin)?;
        Ok(Cached {
            shape,
            margin,
            size: (size.width as f32, size.height as f32),
            bitmap,
        })
    }

    /// Records the silhouette of `shape` into `bitmap` through the shadow context and blurs it.
    ///
    /// # Errors
    /// Returns the failing Direct2D call.
    fn paint_shadow(&self, bitmap: &ID2D1Bitmap1, shape: Shape, margin: f32) -> Result<()> {
        let dc = &self.shadow_dc;
        let cx = DrawCx {
            dc,
            dwrite: &self.dwrite,
            round: &self.round,
            paths: &self.paths,
            fonts: &self.fonts,
            scale: shape.scale,
            alpha: 1.0,
        };
        // SAFETY: the target is set, drawn and detached on the shadow context, never inside another BeginDraw.
        unsafe {
            dc.SetTarget(bitmap);
            dc.BeginDraw();
            dc.Clear(Some(&TRANSPARENT));
            let drawn =
                effects::shadow_only(&cx, NOTCH_SHADOW, |cx| draw_silhouette(cx, shape, margin));
            let ended = dc.EndDraw(None, None);
            dc.SetTarget(None);
            drawn?;
            ended?;
        }
        Ok(())
    }
}

/// The silhouette that casts the shadow: the body and both ears, opaque black.
fn draw_silhouette(cx: &DrawCx<'_>, shape: Shape, margin: f32) -> Result<()> {
    let black = D2D1_COLOR_F {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };
    let body = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: margin,
            top: margin,
            right: margin + shape.width,
            bottom: margin + shape.top_extra() + shape.height,
        },
        radiusX: shape.radius,
        radiusY: shape.radius,
    };
    // SAFETY: the brush and the rectangle outlive the calls, on the live shadow context.
    unsafe {
        let brush = cx.dc.CreateSolidColorBrush(&raw const black, None)?;
        cx.dc.FillRoundedRectangle(&raw const body, &brush);
    }
    if shape.ears {
        let (w, h) = (EAR_WIDTH_DIP * shape.scale, EAR_HEIGHT_DIP * shape.scale);
        let y = margin + shape.top_extra();
        let ink = Color(0, 0, 0, 255);
        cx.icon(icon_data::EAR_LEFT, (margin - w, y, w, h), ink)?;
        cx.icon(icon_data::EAR_RIGHT, (margin + shape.width, y, w, h), ink)?;
    }
    Ok(())
}
