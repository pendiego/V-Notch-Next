//! Display enumeration and the Windows.Graphics.Capture session of one monitor.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Foundation::Metadata::ApiInformation;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::BOOL;
use windows::core::{HSTRING, Interface, factory};
use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

use super::d3d::Gpu;
use crate::log;

/// Frames the pool keeps in flight: two lets one frame be read while the next is produced.
const FRAME_POOL_BUFFERS: i32 = 2;

/// A display as the recorder and the settings page see it.
pub struct MonitorInfo {
    /// The monitor handle, valid while the session that enumerated it runs.
    pub handle: HMONITOR,
    /// The GDI device name (`\\.\DISPLAY1`), which the settings store.
    pub device: String,
    /// Whether this is the primary display.
    pub primary: bool,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
}

/// Every attached display, in the order `EnumDisplayMonitors` reports them.
#[must_use]
pub fn monitors() -> Vec<MonitorInfo> {
    let mut found: Vec<MonitorInfo> = Vec::new();
    // SAFETY: `found` outlives the call, and `on_monitor` receives it through `data` only while the enumeration
    // runs on this thread.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(on_monitor),
            LPARAM((&raw mut found) as isize),
        )
    };
    found
}

/// `EnumDisplayMonitors` callback that appends each display to the `Vec<MonitorInfo>` behind `data`.
unsafe extern "system" fn on_monitor(
    monitor: HMONITOR,
    _dc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the `&mut Vec` that `monitors` passed, alive for the whole enumeration.
    let found = unsafe { &mut *(data.0 as *mut Vec<MonitorInfo>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = u32::try_from(std::mem::size_of::<MONITORINFOEXW>()).unwrap_or(0);
    // SAFETY: `info` is a live `MONITORINFOEXW` whose `cbSize` is set; its first field is the `MONITORINFO` filled.
    if unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) }.as_bool() {
        let len = info
            .szDevice
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(info.szDevice.len());
        let rect = info.monitorInfo.rcMonitor;
        found.push(MonitorInfo {
            handle: monitor,
            device: String::from_utf16_lossy(&info.szDevice[..len]),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        });
    }
    TRUE
}

/// The monitor a recording of `device` uses: the one with that device name, else the primary display. An empty
/// `device` is the primary display; a name that is no longer attached falls back to it with a log line.
///
/// # Errors
/// Returns a message when no display is attached.
pub fn resolve(device: &str) -> Result<MonitorInfo, String> {
    let mut all = monitors();
    let wanted = device.trim();
    if !wanted.is_empty() {
        if let Some(index) = all
            .iter()
            .position(|m| m.device.eq_ignore_ascii_case(wanted))
        {
            return Ok(all.swap_remove(index));
        }
        log::error(
            "RECORDER",
            &format!("display {wanted} is not attached; recording the primary display"),
        );
    }
    let primary = all.iter().position(|m| m.primary).unwrap_or(0);
    if primary < all.len() {
        Ok(all.swap_remove(primary))
    } else {
        Err("no display is attached".to_owned())
    }
}

/// A running capture of one monitor. `Drop` ends the session and the pool.
pub struct Capture {
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    closed: Arc<AtomicBool>,
}

impl Capture {
    /// Starts capturing `monitor` with the cursor included, and returns the capture with the monitor's size.
    ///
    /// # Errors
    /// Returns the failing WinRT call as text.
    pub fn start(gpu: &Gpu, monitor: HMONITOR) -> Result<(Self, SizeInt32), String> {
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| format!("capture interop: {e}"))?;
        // SAFETY: `monitor` is a handle that `resolve` just enumerated.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(monitor) }
            .map_err(|e| format!("capture item: {e}"))?;
        let size = item.Size().map_err(|e| format!("capture size: {e}"))?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &gpu.winrt,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            FRAME_POOL_BUFFERS,
            size,
        )
        .map_err(|e| format!("capture pool: {e}"))?;
        let session = pool
            .CreateCaptureSession(&item)
            .map_err(|e| format!("capture session: {e}"))?;
        let closed = watch_closed(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(true);
        configure_border(&session);
        session
            .StartCapture()
            .map_err(|e| format!("start capture: {e}"))?;
        Ok((
            Self {
                item,
                pool,
                session,
                closed,
            },
            size,
        ))
    }

    /// Whether the captured item was closed, which happens when its monitor goes away.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// The size the capture item reports now; a change means the display was resized.
    #[must_use]
    pub fn current_size(&self) -> Option<SizeInt32> {
        self.item.Size().ok()
    }

    /// Takes the newest frame the pool holds, releasing the older ones. `None` when no frame arrived since the
    /// last call.
    #[must_use]
    pub fn newest(&self) -> Option<Direct3D11CaptureFrame> {
        let mut newest = self.pool.TryGetNextFrame().ok()?;
        while let Ok(next) = self.pool.TryGetNextFrame() {
            let _ = newest.Close();
            newest = next;
        }
        Some(newest)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// Watches `item` for being closed, which happens when its monitor goes away. The flag is set from the event.
///
/// # Errors
/// Returns the failing WinRT call as text.
fn watch_closed(item: &GraphicsCaptureItem) -> Result<Arc<AtomicBool>, String> {
    let closed = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&closed);
    item.Closed(&TypedEventHandler::new(move |_, _| {
        flag.store(true, Ordering::Release);
        Ok(())
    }))
    .map_err(|e| format!("capture item events: {e}"))?;
    Ok(closed)
}

/// Drops the capture border where the system has the property. The border is asked for through the same
/// capability request the glass backdrop makes, so it prompts at most once per process; without the property
/// the border stays and capture still works.
fn configure_border(session: &GraphicsCaptureSession) {
    let class = HSTRING::from("Windows.Graphics.Capture.GraphicsCaptureSession");
    let property = HSTRING::from("IsBorderRequired");
    if ApiInformation::IsPropertyPresent(&class, &property).unwrap_or(false) {
        let _ = vnotch_rust::sys::m12::window_backdrop::request_borderless_once();
        let _ = session.SetIsBorderRequired(false);
    }
}

/// The BGRA texture behind a captured frame. It stays valid until the frame is closed.
///
/// # Errors
/// Returns the failing COM call as text.
pub fn frame_texture(frame: &Direct3D11CaptureFrame) -> Result<ID3D11Texture2D, String> {
    let surface = frame.Surface().map_err(|e| format!("frame surface: {e}"))?;
    let access: IDirect3DDxgiInterfaceAccess =
        surface.cast().map_err(|e| format!("frame access: {e}"))?;
    // SAFETY: the surface wraps a live `ID3D11Texture2D` that the frame owns until it is closed.
    unsafe { access.GetInterface() }.map_err(|e| format!("frame texture: {e}"))
}
