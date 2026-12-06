//! Desktop Duplication of the output under the notch: the backdrop the glass refracts.
//!
//! The notch window is excluded from capture (`WDA_EXCLUDEFROMCAPTURE`), so the duplicated frame
//! holds only what is behind the notch. A new frame is copied only when the desktop changed.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter1,
    IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::{Interface, Result};
use windows_sys::Win32::Foundation::RECT as SysRect;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

/// The desktop rectangle `(left, top, right, bottom)` of the window `hwnd`, if it exists.
pub fn window_bounds(hwnd: *mut std::ffi::c_void) -> Option<(i32, i32, i32, i32)> {
    let mut rect = SysRect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `rect` is a valid out-pointer; a null or stale window only fails the call.
    let ok = unsafe { GetWindowRect(hwnd, &raw mut rect) };
    (ok != 0).then_some((rect.left, rect.top, rect.right, rect.bottom))
}

/// The adapter that drives the output containing desktop `point`, for creating the D3D device on.
///
/// Desktop Duplication only works on the adapter that owns the output, so the device must be created on it.
/// `None` means no output contains the point and the default adapter should be used.
pub fn adapter_at(point: (i32, i32)) -> Option<IDXGIAdapter1> {
    // SAFETY: plain DXGI enumeration; every object is released when dropped.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for a in 0.. {
            let adapter = factory.EnumAdapters1(a).ok()?;
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else {
                    break;
                };
                let Ok(desc) = output.GetDesc() else {
                    continue;
                };
                if contains(&desc.DesktopCoordinates, point) {
                    return Some(adapter);
                }
            }
        }
    }
    None
}

fn contains(rect: &RECT, (x, y): (i32, i32)) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

/// A rectangle of the desktop: its top-left corner and size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    /// Top-left corner on the desktop.
    pub at: (i32, i32),
    /// Width and height.
    pub size: (u32, u32),
}

/// Desktop Duplication of one output, copying regions of its frames into textures.
pub struct Duplicator {
    dupl: IDXGIOutputDuplication,
    ctx: ID3D11DeviceContext,
    origin: (i32, i32),
    size: (i32, i32),
}

impl Duplicator {
    /// Duplicates the output containing desktop `point`; `device` must be on that output's adapter.
    ///
    /// # Errors
    /// Returns the failing DXGI call, or `DXGI_ERROR_NOT_FOUND` when no output contains `point`.
    pub fn new(device: &ID3D11Device, point: (i32, i32)) -> Result<Self> {
        // SAFETY: plain DXGI enumeration on live objects.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            for a in 0.. {
                let adapter = factory.EnumAdapters1(a)?;
                for o in 0.. {
                    let Ok(output) = adapter.EnumOutputs(o) else {
                        break;
                    };
                    let desc = output.GetDesc()?;
                    if !contains(&desc.DesktopCoordinates, point) {
                        continue;
                    }
                    let output1: IDXGIOutput1 = output.cast()?;
                    let dupl = output1.DuplicateOutput(device)?;
                    let rect = desc.DesktopCoordinates;
                    return Ok(Self {
                        dupl,
                        ctx: device.GetImmediateContext()?,
                        origin: (rect.left, rect.top),
                        size: (rect.right - rect.left, rect.bottom - rect.top),
                    });
                }
            }
        }
        Err(windows::core::Error::from(
            windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND,
        ))
    }

    /// Desktop origin and size of the duplicated output.
    pub const fn output(&self) -> ((i32, i32), (i32, i32)) {
        (self.origin, self.size)
    }

    /// Copies `region` of the newest frame into `dst` at `(0, 0)`, waiting at most `timeout_ms` for a frame.
    ///
    /// Returns `false` when the desktop has not changed. Parts of the region outside the output are left
    /// untouched in `dst`.
    ///
    /// # Errors
    /// Returns the failing DXGI or Direct3D call. `DXGI_ERROR_ACCESS_LOST` means the duplication must be recreated.
    pub fn copy_region(
        &self,
        dst: &ID3D11Texture2D,
        region: Region,
        timeout_ms: u32,
    ) -> Result<bool> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        // SAFETY: out-pointers are valid for the call; a successful acquire is always paired with a release.
        unsafe {
            match self
                .dupl
                .AcquireNextFrame(timeout_ms, &raw mut info, &raw mut resource)
            {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                Err(e) => return Err(e),
            }
        }
        let copied = self.copy_frame(dst, resource, region);
        // SAFETY: the frame was acquired above and is released exactly once.
        let released = unsafe { self.dupl.ReleaseFrame() };
        let copied = copied?;
        released?;
        Ok(copied)
    }

    fn copy_frame(
        &self,
        dst: &ID3D11Texture2D,
        resource: Option<IDXGIResource>,
        region: Region,
    ) -> Result<bool> {
        let Some(resource) = resource else {
            return Ok(false);
        };
        let frame: ID3D11Texture2D = resource.cast()?;
        let Some(clipped) = clipped_region(self.origin, self.size, region) else {
            return Ok(false);
        };
        let box_ = D3D11_BOX {
            left: clipped.src.0,
            top: clipped.src.1,
            front: 0,
            right: clipped.src.0 + clipped.extent.0,
            bottom: clipped.src.1 + clipped.extent.1,
            back: 1,
        };
        // SAFETY: the box lies inside the output's frame (clipped above) and the destination holds the region.
        unsafe {
            self.ctx.CopySubresourceRegion(
                dst,
                0,
                clipped.dst.0,
                clipped.dst.1,
                0,
                &frame,
                0,
                Some(&raw const box_),
            );
        }
        Ok(true)
    }
}

/// Where a desktop region lands in the output frame and in the destination texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClippedRegion {
    /// Top-left of the copied part inside the output frame.
    src: (u32, u32),
    /// Top-left of the copied part inside the destination.
    dst: (u32, u32),
    /// Size of the copied part.
    extent: (u32, u32),
}

/// Clips `region` to the output at `origin` + `out_size`.
fn clipped_region(
    origin: (i32, i32),
    out_size: (i32, i32),
    region: Region,
) -> Option<ClippedRegion> {
    let (at_x, at_y) = region.at;
    let x0 = (at_x - origin.0).max(0);
    let y0 = (at_y - origin.1).max(0);
    let x1 = (at_x - origin.0 + region.size.0 as i32).min(out_size.0);
    let y1 = (at_y - origin.1 + region.size.1 as i32).min(out_size.1);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(ClippedRegion {
        src: (x0 as u32, y0 as u32),
        dst: ((origin.0 + x0 - at_x) as u32, (origin.1 + y0 - at_y) as u32),
        extent: ((x1 - x0) as u32, (y1 - y0) as u32),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(at: (i32, i32), size: (u32, u32)) -> Region {
        Region { at, size }
    }

    #[test]
    fn region_inside_output_is_copied_unchanged() {
        let r = clipped_region((0, 0), (1920, 1080), region((100, 20), (300, 200))).unwrap();
        assert_eq!(r.src, (100, 20));
        assert_eq!(r.dst, (0, 0));
        assert_eq!(r.extent, (300, 200));
    }

    #[test]
    fn region_past_left_edge_shifts_destination() {
        let r = clipped_region((0, 0), (1920, 1080), region((-50, 0), (300, 10))).unwrap();
        assert_eq!(r.src, (0, 0));
        assert_eq!(r.dst, (50, 0));
        assert_eq!(r.extent, (250, 10));
    }

    #[test]
    fn region_outside_output_is_none() {
        assert!(clipped_region((0, 0), (100, 100), region((200, 0), (10, 10))).is_none());
    }
}
