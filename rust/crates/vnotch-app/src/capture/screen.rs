//! Screen pixels: the monitor under the cursor, and a `BitBlt` copy of a rectangle of the desktop as BGRA.

use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
    HBITMAP, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ReleaseDC,
    SRCCOPY, SelectObject,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

use super::bitmap::Bitmap;
use super::geometry::Rect;

/// DPI that a monitor reports when the query fails.
const FALLBACK_DPI: u32 = 96;

/// A monitor: its rectangle in virtual-screen pixels and its effective DPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Monitor {
    /// The monitor's rectangle on the virtual screen.
    pub rect: Rect,
    /// Effective DPI of the monitor.
    pub dpi: u32,
}

/// The monitor that holds the mouse pointer, or `None` when the pointer position cannot be read.
#[must_use]
pub fn monitor_under_cursor() -> Option<Monitor> {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: `point` is a writable POINT for the call.
    if unsafe { GetCursorPos(&raw mut point) } == 0 {
        return None;
    }
    // SAFETY: a plain query for the monitor nearest to a point; the handle is only passed on.
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    monitor_info(monitor)
}

/// The rectangle and DPI of `monitor`.
fn monitor_info(monitor: HMONITOR) -> Option<Monitor> {
    // SAFETY: MONITORINFO is plain data and an all-zero value is valid before the call fills it.
    let mut info: MONITORINFO = unsafe { zeroed() };
    info.cbSize = u32::try_from(size_of::<MONITORINFO>()).ok()?;
    // SAFETY: `info` is sized for the call; `monitor` is only read.
    if unsafe { GetMonitorInfoW(monitor, &raw mut info) } == 0 {
        return None;
    }
    let RECT {
        left,
        top,
        right,
        bottom,
    } = info.rcMonitor;
    Some(Monitor {
        rect: Rect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        },
        dpi: effective_dpi(monitor),
    })
}

/// The effective DPI of `monitor`, or the fallback when the shell does not report it.
fn effective_dpi(monitor: HMONITOR) -> u32 {
    let (mut dpi_x, mut dpi_y) = (0_u32, 0_u32);
    // SAFETY: both out-parameters are writable u32 values for the call.
    let hr =
        unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) };
    if hr == 0 && dpi_x > 0 {
        dpi_x
    } else {
        FALLBACK_DPI
    }
}

/// Copies `area` of the virtual screen into a bitmap, or `None` when the copy fails.
#[must_use]
pub fn capture(area: Rect) -> Option<Bitmap> {
    let width = u32::try_from(area.width).ok().filter(|w| *w > 0)?;
    let height = u32::try_from(area.height).ok().filter(|h| *h > 0)?;
    // SAFETY: the screen DC of the desktop; released below on every path.
    let screen = unsafe { GetDC(null_mut()) };
    if screen.is_null() {
        return None;
    }
    let bgra = copy_area(screen, area);
    // SAFETY: releases the screen DC obtained above from a null window.
    unsafe { ReleaseDC(null_mut(), screen) };
    let mut bitmap = Bitmap::from_bgra(width, height, bgra?)?;
    bitmap.make_opaque();
    Some(bitmap)
}

/// Blits `area` of `screen` into a memory bitmap and reads its pixels back as top-down BGRA.
fn copy_area(screen: HDC, area: Rect) -> Option<Vec<u8>> {
    // SAFETY: a memory DC compatible with the screen; deleted before returning.
    let mem = unsafe { CreateCompatibleDC(screen) };
    if mem.is_null() {
        return None;
    }
    // SAFETY: a bitmap compatible with the screen; deleted before returning.
    let bmp = unsafe { CreateCompatibleBitmap(screen, area.width, area.height) };
    let pixels = if bmp.is_null() || !blit(screen, mem, bmp, area) {
        None
    } else {
        read_pixels(screen, bmp, area.width, area.height)
    };
    // SAFETY: the memory DC and bitmap are no longer selected or used.
    unsafe {
        DeleteObject(bmp);
        DeleteDC(mem);
    }
    pixels
}

/// Copies `area` of `screen` into `bmp`, selected into `mem` only for the copy.
fn blit(screen: HDC, mem: HDC, bmp: HBITMAP, area: Rect) -> bool {
    // SAFETY: `bmp` and `mem` were created by the caller; `bmp` is selected only for the blit.
    let old = unsafe { SelectObject(mem, bmp) };
    // SAFETY: copies pixels between two live DCs of matching size.
    let copied = unsafe {
        BitBlt(
            mem,
            0,
            0,
            area.width,
            area.height,
            screen,
            area.x,
            area.y,
            SRCCOPY | CAPTUREBLT,
        )
    } != 0;
    // SAFETY: restores the DC's previous object so that `bmp` can be read.
    unsafe { SelectObject(mem, old) };
    copied
}

/// The pixels of `bmp` as top-down BGRA, `None` when the readback fails.
fn read_pixels(screen: HDC, bmp: HBITMAP, width: i32, height: i32) -> Option<Vec<u8>> {
    let len = usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?
        .checked_mul(4)?;
    let mut bgra = vec![0_u8; len];
    let mut info = bgra_info(width, height);
    // SAFETY: `bgra` holds width*height*4 bytes, the size `info` (32-bit, top-down) describes.
    let rows = unsafe {
        GetDIBits(
            screen,
            bmp,
            0,
            u32::try_from(height).ok()?,
            bgra.as_mut_ptr().cast(),
            &raw mut info,
            DIB_RGB_COLORS,
        )
    };
    (rows == height).then_some(bgra)
}

/// A 32-bit, top-down `BITMAPINFO` of `width` x `height` pixels for the DIB calls.
#[must_use]
pub fn bgra_info(width: i32, height: i32) -> BITMAPINFO {
    // SAFETY: BITMAPINFO is plain data; an all-zero value is valid before its fields are set.
    let mut info: BITMAPINFO = unsafe { zeroed() };
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).unwrap_or(0),
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..info.bmiHeader
    };
    info
}

#[cfg(test)]
mod tests {
    use super::{Rect, capture, monitor_under_cursor};

    #[test]
    #[ignore = "reads the live desktop; run with --ignored"]
    fn copies_a_rectangle_of_the_desktop() {
        let monitor = monitor_under_cursor().expect("a monitor under the cursor");
        assert!(monitor.dpi >= 96, "dpi {}", monitor.dpi);
        let area = Rect {
            x: monitor.rect.x,
            y: monitor.rect.y,
            width: 16,
            height: 8,
        };
        let bitmap = capture(area).expect("BitBlt copies the desktop");
        assert_eq!((bitmap.width(), bitmap.height()), (16, 8));
        assert_eq!(bitmap.bgra().len(), 16 * 8 * 4);
        assert!(
            bitmap
                .bgra()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[3] == 255)
        );
    }
}
