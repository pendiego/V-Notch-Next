//! Application icons for the mixer: read from an executable through the shell at 48 px (sharp at the
//! 18-DIP size up to 250 % scaling), kept as premultiplied BGRA pixels, and uploaded to Direct2D on
//! the draw device.

#[cfg(windows)]
use std::mem::{ManuallyDrop, size_of, zeroed};
#[cfg(windows)]
use std::ptr::null_mut;

#[cfg(windows)]
use vnotch_rust::sys::m04::shell_icons::extract_icon_or_thumbnail_bgra8;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1, ID2D1DeviceContext,
};
#[cfg(windows)]
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
#[cfg(windows)]
use windows::core::Result;
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, RGBQUAD, ReleaseDC,
};
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

#[cfg(windows)]
use crate::wide::wide;

/// Pixel size asked of the shell image factory.
#[cfg(windows)]
const ICON_PX: i32 = 48;
/// `SIIGBF_BIGGERSIZEOK | SIIGBF_ICONONLY`: the icon, never a thumbnail, at any size at least as big.
#[cfg(windows)]
const IMAGE_FLAGS: u32 = 0x1 | 0x4;
/// `extract_icon_or_thumbnail_bgra8` kind for `IShellItemImageFactory::GetImage`.
#[cfg(windows)]
const SHELL_IMAGE: u32 = 3;

/// A decoded icon: `width * height` premultiplied BGRA pixels, top row first.
pub struct RgbaIcon {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Premultiplied BGRA pixels.
    pub bgra: Vec<u8>,
}

/// Owns an `HICON` from the shell and destroys it.
#[cfg(windows)]
struct IconHandle(HICON);

#[cfg(windows)]
impl Drop for IconHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from `SHGetFileInfoW` and is destroyed exactly once.
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

/// Owns the colour and mask bitmaps of an icon and deletes them.
#[cfg(windows)]
struct IconBitmaps {
    color: HBITMAP,
    mask: HBITMAP,
}

#[cfg(windows)]
impl Drop for IconBitmaps {
    fn drop(&mut self) {
        for bitmap in [self.color, self.mask] {
            if !bitmap.is_null() {
                // SAFETY: both bitmaps were created by `GetIconInfo` and are deleted once.
                unsafe {
                    DeleteObject(bitmap);
                }
            }
        }
    }
}

/// The icon of the executable at `exe_path`: the shell image at 48 px, else the 32 px shell icon;
/// `None` when it has none. The calling thread must have COM initialised (an STA suits the shell).
#[must_use]
#[cfg(windows)]
pub fn extract(exe_path: &str) -> Option<RgbaIcon> {
    shell_image(exe_path).or_else(|| file_info_icon(exe_path))
}

#[cfg(windows)]
fn shell_image(exe_path: &str) -> Option<RgbaIcon> {
    let (width, height, mut bgra) =
        extract_icon_or_thumbnail_bgra8(exe_path, SHELL_IMAGE, ICON_PX, IMAGE_FLAGS).ok()?;
    normalize_alpha(&mut bgra);
    Some(RgbaIcon {
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
        bgra,
    })
}

/// Makes shell bitmap pixels premultiplied: a bitmap without alpha is opaque, and one whose colour
/// exceeds its alpha anywhere carries straight alpha.
#[cfg(windows)]
fn normalize_alpha(bgra: &mut [u8]) {
    let pixels = bgra.as_chunks_mut::<4>().0;
    if pixels.iter().all(|px| px[3] == 0) {
        for px in pixels {
            px[3] = 255;
        }
    } else if pixels.iter().any(|px| px[..3].iter().any(|&c| c > px[3])) {
        premultiply(bgra);
    }
}

#[cfg(windows)]
fn file_info_icon(exe_path: &str) -> Option<RgbaIcon> {
    let path = wide(exe_path);
    // SAFETY: `SHFILEINFOW` is plain data; zero is a valid initial value.
    let mut info: SHFILEINFOW = unsafe { zeroed() };
    // SAFETY: `path` is NUL-terminated and `info` is a valid out-buffer of the stated size.
    let ok = unsafe {
        SHGetFileInfoW(
            path.as_ptr(),
            0,
            &raw mut info,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if ok == 0 || info.hIcon.is_null() {
        return None;
    }
    decode(IconHandle(info.hIcon).0)
}

#[cfg(windows)]
fn decode(icon: HICON) -> Option<RgbaIcon> {
    // SAFETY: `ICONINFO` is plain data; zero is a valid initial value.
    let mut info: ICONINFO = unsafe { zeroed() };
    // SAFETY: `icon` is a live icon and `info` is a valid out-buffer.
    if unsafe { GetIconInfo(icon, &raw mut info) } == 0 {
        return None;
    }
    let bitmaps = IconBitmaps {
        color: info.hbmColor,
        mask: info.hbmMask,
    };
    if bitmaps.color.is_null() {
        return None;
    }
    let (width, height) = bitmap_size(bitmaps.color)?;
    let mut bgra = read_pixels(bitmaps.color, width, height)?;
    if bgra.as_chunks::<4>().0.iter().all(|px| px[3] == 0) {
        let mask = read_pixels(bitmaps.mask, width, height)?;
        for (px, m) in bgra
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(mask.as_chunks::<4>().0)
        {
            px[3] = if m[0] == 0 { 255 } else { 0 };
        }
    }
    premultiply(&mut bgra);
    Some(RgbaIcon {
        width: width as u32,
        height: height as u32,
        bgra,
    })
}

#[cfg(windows)]
fn bitmap_size(bitmap: HBITMAP) -> Option<(i32, i32)> {
    // SAFETY: `BITMAP` is plain data; zero is a valid initial value.
    let mut info: BITMAP = unsafe { zeroed() };
    // SAFETY: `info` is a valid out-buffer of the size passed.
    let copied = unsafe { GetObjectW(bitmap, size_of::<BITMAP>() as i32, (&raw mut info).cast()) };
    (copied != 0 && info.bmWidth > 0 && info.bmHeight > 0).then_some((info.bmWidth, info.bmHeight))
}

/// Reads `bitmap` as top-down 32-bit BGRA.
#[cfg(windows)]
fn read_pixels(bitmap: HBITMAP, width: i32, height: i32) -> Option<Vec<u8>> {
    // SAFETY: `BITMAPINFOHEADER` is plain data; zero is a valid initial value.
    let mut header: BITMAPINFOHEADER = unsafe { zeroed() };
    header.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    header.biWidth = width;
    header.biHeight = -height;
    header.biPlanes = 1;
    header.biBitCount = 32;
    header.biCompression = BI_RGB;
    let mut info = BITMAPINFO {
        bmiHeader: header,
        bmiColors: [RGBQUAD {
            rgbBlue: 0,
            rgbGreen: 0,
            rgbRed: 0,
            rgbReserved: 0,
        }],
    };
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: the screen DC is released below; `pixels` holds `width * height` 32-bit pixels.
    let lines = unsafe {
        let dc = GetDC(null_mut());
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            pixels.as_mut_ptr().cast(),
            &raw mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(null_mut(), dc);
        lines
    };
    (lines == height).then_some(pixels)
}

#[cfg(windows)]
fn premultiply(bgra: &mut [u8]) {
    for px in bgra.as_chunks_mut::<4>().0.iter_mut() {
        let alpha = u32::from(px[3]);
        for channel in &mut px[..3] {
            *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
}

/// Uploads `icon` as a premultiplied bitmap usable on `dc`.
///
/// # Errors
/// Returns the Direct2D failure.
#[cfg(windows)]
pub fn upload(dc: &ID2D1DeviceContext, icon: &RgbaIcon) -> Result<ID2D1Bitmap1> {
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
        width: icon.width,
        height: icon.height,
    };
    // SAFETY: the pixels outlive the call; Direct2D copies them into the new bitmap.
    unsafe {
        dc.CreateBitmap(
            size,
            Some(icon.bgra.as_ptr().cast()),
            icon.width * 4,
            &raw const props,
        )
    }
}

/// The shell's icon lookup is Windows-only; this platform has no app icons yet.
#[cfg(not(windows))]
#[must_use]
pub fn extract(_exe_path: &str) -> Option<RgbaIcon> {
    None
}
