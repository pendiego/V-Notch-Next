//! A `DirectComposition` swap chain for a popup window, painted in DIP coordinates.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
};
use windows::Win32::Graphics::DirectComposition::{
    IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, IDXGISurface, IDXGISwapChain1};
use windows::core::Result;
use windows_numerics::Matrix3x2;

use crate::draw::DrawCx;
use crate::gfx::{Painter, attach_composition, create_d3d_device, create_swapchain, window_centre};

const TRANSPARENT: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

/// Owns the device chain and the composition tree of one popup window.
pub struct Surface {
    swapchain: IDXGISwapChain1,
    painter: Painter,
    // Kept alive: DirectComposition releases the tree when these drop.
    _dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
}

impl Surface {
    /// Attaches a `width` × `height` pixel swap chain to `hwnd` through `DirectComposition`.
    ///
    /// # Errors
    /// Returns the first failing COM call.
    pub fn new(hwnd: *mut core::ffi::c_void, width: u32, height: u32) -> Result<Self> {
        let device = create_d3d_device(window_centre(hwnd))?;
        let swapchain = create_swapchain(&device, width, height)?;
        let painter = Painter::new(&device)?;
        let (dcomp, target, visual) = attach_composition(&device, hwnd, &swapchain)?;
        Ok(Self {
            swapchain,
            painter,
            _dcomp: dcomp,
            _target: target,
            _visual: visual,
        })
    }

    /// Clears the back buffer, runs `paint` with DIP coordinates (`scale` pixels per DIP), and presents it.
    ///
    /// # Errors
    /// Returns the failing COM call or the error from `paint`.
    pub fn paint(&self, scale: f32, paint: impl FnOnce(&DrawCx<'_>) -> Result<()>) -> Result<()> {
        let dc = self.painter.context();
        // SAFETY: the back buffer is a live DXGI surface; the bitmap target is detached before Present.
        unsafe {
            let surface: IDXGISurface = self.swapchain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let bitmap = dc.CreateBitmapFromDxgiSurface(&surface, Some(&raw const props))?;
            dc.SetTarget(&bitmap);
            dc.BeginDraw();
            dc.Clear(Some(&TRANSPARENT));
            dc.SetTransform(&dip_matrix(scale));
            let drawn = paint(&self.painter.cx(scale));
            let ended = dc.EndDraw(None, None);
            dc.SetTarget(None);
            drawn?;
            ended?;
            self.swapchain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
}

/// The transform from DIPs to pixels for a monitor `scale`.
pub(super) const fn dip_matrix(scale: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: scale,
        M12: 0.0,
        M21: 0.0,
        M22: scale,
        M31: 0.0,
        M32: 0.0,
    }
}
