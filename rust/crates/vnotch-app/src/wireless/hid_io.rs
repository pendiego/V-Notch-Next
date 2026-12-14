//! Small read-only HID access layer for the battery drivers.
//!
//! Built from the Microsoft documentation of the HID support routines (`HidD_*`, `HidP_*`), `SetupAPI` and overlapped
//! file I/O. It enumerates HID top-level collections, opens one, and exchanges single reports with it. Nothing here
//! knows a vendor protocol: the drivers in `aula`, `logitech` and `generic` build on it.

use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidD_FreePreparsedData,
    HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData,
    HidD_GetProductString, HidP_Feature, HidP_GetCaps, HidP_GetUsageValue, HidP_GetValueCaps,
    HidP_Input, PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile,
    WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};

/// One HID top-level collection, as found by [`enumerate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidInfo {
    /// Device interface path, the string to open the collection with.
    pub path: String,
    /// USB vendor id.
    pub vendor_id: u16,
    /// USB product id.
    pub product_id: u16,
    /// USB interface number (`mi_xx` in the path), `None` for devices that are not composite.
    pub interface: Option<u8>,
    /// HID usage page of the collection.
    pub usage_page: u16,
    /// HID usage of the collection.
    pub usage: u16,
    /// Input report length in bytes, including the report id byte.
    pub input_len: u16,
    /// Output report length in bytes, including the report id byte.
    pub output_len: u16,
    /// Feature report length in bytes, including the report id byte.
    pub feature_len: u16,
    /// Product string, empty when the device does not provide one.
    pub product: String,
}

/// Which kind of report a value lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportKind {
    /// Interrupt IN report.
    Input,
    /// Feature report (read with [`HidHandle::get_feature`]).
    Feature,
}

impl ReportKind {
    fn raw(self) -> i32 {
        match self {
            Self::Input => HidP_Input,
            Self::Feature => HidP_Feature,
        }
    }
}

/// A numeric field of a report, found by usage with [`HidHandle::find_value`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueCap {
    /// Report id carrying the field (0 when the collection has no numbered reports).
    pub report_id: u8,
    /// Usage page the field was found under.
    pub usage_page: u16,
    /// Usage the field was found under.
    pub usage: u16,
    /// Lowest raw value the device reports.
    pub logical_min: i32,
    /// Highest raw value the device reports.
    pub logical_max: i32,
    link_collection: u16,
}

impl ValueCap {
    /// Scales a raw value to `0..=100` over the logical range, clamped; `None` for an empty range.
    #[must_use]
    pub fn percent(&self, raw: u32) -> Option<u8> {
        let span = i64::from(self.logical_max) - i64::from(self.logical_min);
        if span <= 0 {
            return None;
        }
        let pos = (i64::from(raw) - i64::from(self.logical_min)).clamp(0, span);
        u8::try_from(pos * 100 / span).ok()
    }
}

/// Lists every present HID top-level collection. Collections that cannot be opened for querying are skipped.
#[must_use]
pub fn enumerate() -> Vec<HidInfo> {
    let mut out = Vec::new();
    let guid = hid_guid();
    // SAFETY: valid GUID pointer; null enumerator and parent window are allowed by the API.
    let set = unsafe {
        SetupDiGetClassDevsW(
            &raw const guid,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if set == INVALID_HANDLE_VALUE as isize {
        return out;
    }
    let mut index = 0;
    loop {
        // SAFETY: zeroed plain-data struct whose `cbSize` is set as the API requires.
        let mut iface: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
        iface.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
        // SAFETY: `set` is a live device info set and `iface` is initialised.
        if unsafe {
            SetupDiEnumDeviceInterfaces(set, null(), &raw const guid, index, &raw mut iface)
        } == 0
        {
            break;
        }
        index += 1;
        if let Some(path) = interface_path(set, &iface)
            && let Some(info) = describe(path)
        {
            out.push(info);
        }
    }
    // SAFETY: `set` was returned by `SetupDiGetClassDevsW` and is destroyed once.
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    out
}

fn hid_guid() -> windows_sys::core::GUID {
    let mut guid = windows_sys::core::GUID {
        data1: 0,
        data2: 0,
        data3: 0,
        data4: [0; 8],
    };
    // SAFETY: `guid` is a valid out-pointer.
    unsafe { HidD_GetHidGuid(&raw mut guid) };
    guid
}

/// Reads the device path of one enumerated interface.
fn interface_path(set: isize, iface: &SP_DEVICE_INTERFACE_DATA) -> Option<String> {
    let mut needed = 0u32;
    // SAFETY: size query: a null buffer of length 0 is the documented way to get the required size.
    unsafe {
        SetupDiGetDeviceInterfaceDetailW(set, iface, null_mut(), 0, &raw mut needed, null_mut())
    };
    if (needed as usize) < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() {
        return None;
    }
    // u32 elements give the 4-byte alignment the detail struct needs.
    let mut buf = vec![0u32; (needed as usize).div_ceil(4)];
    let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
    // SAFETY: `buf` is at least `needed` bytes and 4-aligned, so `detail` points at valid memory for the struct.
    unsafe { (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 };
    // SAFETY: `detail` has room for `needed` bytes as reported by the size query.
    let ok = unsafe {
        SetupDiGetDeviceInterfaceDetailW(set, iface, detail, needed, null_mut(), null_mut())
    };
    if ok == 0 {
        return None;
    }
    // SAFETY: the API wrote a NUL-terminated UTF-16 path starting at `DevicePath` inside `buf`.
    let start = unsafe { (&raw const (*detail).DevicePath).cast::<u16>() };
    let max =
        (needed as usize - std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath)) / 2;
    // SAFETY: at most `max` u16 values lie inside the allocation after `start`.
    let wide = unsafe { std::slice::from_raw_parts(start, max) };
    let len = wide.iter().position(|&c| c == 0)?;
    Some(String::from_utf16_lossy(&wide[..len]))
}

/// Opens the collection for querying and fills a [`HidInfo`].
fn describe(path: String) -> Option<HidInfo> {
    let probe = HidHandle::open_path(&path, 0, 0)?;
    let mut attrs = HIDD_ATTRIBUTES {
        Size: size_of::<HIDD_ATTRIBUTES>() as u32,
        VendorID: 0,
        ProductID: 0,
        VersionNumber: 0,
    };
    // SAFETY: valid handle and an initialised attributes struct.
    if !unsafe { HidD_GetAttributes(probe.handle, &raw mut attrs) } {
        return None;
    }
    let product = probe.product_string();
    Some(HidInfo {
        interface: interface_number(&path),
        path,
        vendor_id: attrs.VendorID,
        product_id: attrs.ProductID,
        usage_page: probe.caps.UsagePage,
        usage: probe.caps.Usage,
        input_len: probe.caps.InputReportByteLength,
        output_len: probe.caps.OutputReportByteLength,
        feature_len: probe.caps.FeatureReportByteLength,
        product,
    })
}

/// USB interface number from the `mi_xx` part of a device path.
fn interface_number(path: &str) -> Option<u8> {
    let lower = path.to_ascii_lowercase();
    let at = lower.find("&mi_")? + 4;
    u8::from_str_radix(lower.get(at..at + 2)?, 16).ok()
}

/// `report` zero-padded to at least `len` bytes.
fn padded(report: &[u8], len: usize) -> Vec<u8> {
    let mut buf = report.to_vec();
    if buf.len() < len {
        buf.resize(len, 0);
    }
    buf
}

fn millis(timeout: Duration) -> u32 {
    u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX)
}

/// An open HID collection. Closes the handle and frees the parsed descriptor on drop.
pub struct HidHandle {
    handle: HANDLE,
    /// Manual-reset event for overlapped I/O, null on query-only handles.
    event: HANDLE,
    preparsed: PHIDP_PREPARSED_DATA,
    caps: HIDP_CAPS,
}

impl HidHandle {
    /// Opens for reading and writing reports, with overlapped I/O. `None` when the OS refuses (for example
    /// keyboard and mouse collections, which the system holds exclusively).
    #[must_use]
    pub fn open(info: &HidInfo) -> Option<Self> {
        let mut h = Self::open_path(
            &info.path,
            GENERIC_READ | GENERIC_WRITE,
            FILE_FLAG_OVERLAPPED,
        )?;
        // SAFETY: all-null arguments create an unnamed, manual-reset, unsignalled event.
        h.event = unsafe { CreateEventW(null(), 1, 0, null()) };
        (!h.event.is_null()).then_some(h)
    }

    /// Opens with no access rights: enough for feature reports and descriptor queries, and it never conflicts
    /// with the system's own use of the device.
    #[must_use]
    pub fn open_query_only(info: &HidInfo) -> Option<Self> {
        Self::open_path(&info.path, 0, 0)
    }

    fn open_path(path: &str, access: u32, flags: u32) -> Option<Self> {
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        // SAFETY: `wide` is NUL-terminated and outlives the call.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                flags,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        // From here `Drop` releases everything on any early return.
        let mut me = Self {
            handle,
            event: null_mut(),
            preparsed: 0,
            // SAFETY: HIDP_CAPS is plain data; all-zero is valid.
            caps: unsafe { std::mem::zeroed() },
        };
        // SAFETY: valid handle and out-pointer.
        if !unsafe { HidD_GetPreparsedData(handle, &raw mut me.preparsed) } {
            me.preparsed = 0;
            return None;
        }
        // SAFETY: `preparsed` is live and `caps` is a valid out-pointer.
        (unsafe { HidP_GetCaps(me.preparsed, &raw mut me.caps) } == HIDP_STATUS_SUCCESS)
            .then_some(me)
    }

    /// Product string, empty when the device does not provide one.
    fn product_string(&self) -> String {
        let mut name = [0u16; 128];
        // SAFETY: valid handle; the byte length matches the buffer.
        let named = unsafe {
            HidD_GetProductString(
                self.handle,
                name.as_mut_ptr().cast(),
                size_of_val(&name) as u32,
            )
        };
        if !named {
            return String::new();
        }
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        String::from_utf16_lossy(&name[..len])
    }

    /// Starts an overlapped operation with a fresh, unsignalled event.
    fn overlapped(&self) -> Option<OVERLAPPED> {
        if self.event.is_null() {
            return None;
        }
        // SAFETY: `event` is a live event handle owned by `self`.
        unsafe { ResetEvent(self.event) };
        Some(OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        })
    }

    /// Completes a started overlapped operation: waits up to `timeout`, cancels it on expiry, and returns the
    /// byte count if it finished. Never returns while the OS can still use the caller's buffer.
    fn finish(&self, ov: &OVERLAPPED, timeout: Duration) -> Option<u32> {
        // SAFETY: `event` is live.
        let signalled =
            unsafe { WaitForSingleObject(self.event, millis(timeout)) } == WAIT_OBJECT_0;
        if !signalled {
            // SAFETY: cancels only this operation on our handle.
            unsafe { CancelIoEx(self.handle, ov) };
        }
        let mut n = 0u32;
        // SAFETY: `ov` belongs to an operation on `handle`; after a cancel this waits for the abort to land. If the
        // operation completed just before the cancel, the data is still returned.
        let ok = unsafe { GetOverlappedResult(self.handle, ov, &raw mut n, 1) };
        (ok != 0).then_some(n)
    }

    /// Sends one output report. `report[0]` is the report id (0 for unnumbered reports); the buffer is
    /// zero-padded to the collection's output report length. `false` on error or timeout.
    pub fn write(&mut self, report: &[u8], timeout: Duration) -> bool {
        let Some(mut ov) = self.overlapped() else {
            return false;
        };
        let buf = padded(report, usize::from(self.caps.OutputReportByteLength));
        let Ok(len) = u32::try_from(buf.len()) else {
            return false;
        };
        let mut n = 0u32;
        // SAFETY: `buf` and `ov` stay alive until `finish` returns, which waits for the operation to end.
        let ok = unsafe { WriteFile(self.handle, buf.as_ptr(), len, &raw mut n, &raw mut ov) };
        if ok == 0 {
            // SAFETY: reads the calling thread's last error.
            if unsafe { GetLastError() } != ERROR_IO_PENDING {
                return false;
            }
            return self.finish(&ov, timeout).is_some();
        }
        true
    }

    /// Waits for one input report and returns it exactly as the OS delivers it, report id byte included.
    /// `None` on timeout or error.
    pub fn read(&mut self, timeout: Duration) -> Option<Vec<u8>> {
        let mut ov = self.overlapped()?;
        let mut buf = vec![0u8; usize::from(self.caps.InputReportByteLength)];
        let mut n = 0u32;
        // SAFETY: `buf` and `ov` stay alive until `finish` returns, which waits for the operation to end.
        let ok = unsafe {
            ReadFile(
                self.handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &raw mut n,
                &raw mut ov,
            )
        };
        if ok == 0 {
            // SAFETY: reads the calling thread's last error.
            if unsafe { GetLastError() } != ERROR_IO_PENDING {
                return None;
            }
            n = self.finish(&ov, timeout)?;
        }
        buf.truncate(n as usize);
        Some(buf)
    }

    /// Discards input reports that are already queued, without blocking.
    pub fn drain(&mut self) {
        while self.read(Duration::ZERO).is_some() {}
    }

    /// Reads a feature report. The first byte of the result is `report_id`; the length is the collection's
    /// feature report length.
    pub fn get_feature(&mut self, report_id: u8) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; usize::from(self.caps.FeatureReportByteLength)];
        *buf.first_mut()? = report_id;
        // SAFETY: valid handle; the length matches `buf`.
        unsafe { HidD_GetFeature(self.handle, buf.as_mut_ptr().cast(), buf.len() as u32) }
            .then_some(buf)
    }

    /// Finds a numeric field with the given usage in input or feature reports.
    #[must_use]
    pub fn find_value(&self, kind: ReportKind, usage_page: u16, usage: u16) -> Option<ValueCap> {
        let count = match kind {
            ReportKind::Input => self.caps.NumberInputValueCaps,
            ReportKind::Feature => self.caps.NumberFeatureValueCaps,
        };
        // SAFETY: HIDP_VALUE_CAPS is plain data; all-zero is valid.
        let mut caps = vec![unsafe { std::mem::zeroed::<HIDP_VALUE_CAPS>() }; usize::from(count)];
        let mut len = count;
        // SAFETY: `caps` has room for `len` entries and `preparsed` is live.
        let status = unsafe {
            HidP_GetValueCaps(kind.raw(), caps.as_mut_ptr(), &raw mut len, self.preparsed)
        };
        if status != HIDP_STATUS_SUCCESS {
            return None;
        }
        caps.truncate(usize::from(len));
        caps.iter().find_map(|c| {
            // SAFETY: the union is read as the member that `IsRange` selects.
            let (lo, hi) = unsafe {
                if c.IsRange {
                    (c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax)
                } else {
                    (c.Anonymous.NotRange.Usage, c.Anonymous.NotRange.Usage)
                }
            };
            (c.UsagePage == usage_page && (lo..=hi).contains(&usage)).then_some(ValueCap {
                report_id: c.ReportID,
                usage_page,
                usage,
                logical_min: c.LogicalMin,
                logical_max: c.LogicalMax,
                link_collection: c.LinkCollection,
            })
        })
    }

    /// Extracts the raw value of `cap` from `report`, which starts with its report id byte (as returned by
    /// [`read`](Self::read) or [`get_feature`](Self::get_feature)). `None` when the report id differs.
    #[must_use]
    pub fn parse_value(&self, kind: ReportKind, report: &[u8], cap: &ValueCap) -> Option<u32> {
        if report.first() != Some(&cap.report_id) {
            return None;
        }
        let want = usize::from(match kind {
            ReportKind::Input => self.caps.InputReportByteLength,
            ReportKind::Feature => self.caps.FeatureReportByteLength,
        });
        let buf = padded(report, want);
        let mut value = 0u32;
        // SAFETY: `buf` is as long as the report length the call is given; `preparsed` is live.
        let status = unsafe {
            HidP_GetUsageValue(
                kind.raw(),
                cap.usage_page,
                cap.link_collection,
                cap.usage,
                &raw mut value,
                self.preparsed,
                buf.as_ptr().cast(),
                buf.len() as u32,
            )
        };
        (status == HIDP_STATUS_SUCCESS).then_some(value)
    }
}

impl Drop for HidHandle {
    fn drop(&mut self) {
        // SAFETY: each resource is owned by `self`, released once, and only if it was acquired.
        unsafe {
            if self.preparsed != 0 {
                HidD_FreePreparsedData(self.preparsed);
            }
            if !self.event.is_null() {
                CloseHandle(self.event);
            }
            CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_number_from_path() {
        assert_eq!(
            interface_number(r"\\?\HID#VID_046D&PID_C52B&MI_02#7&abc&0&0000#{guid}"),
            Some(2)
        );
        assert_eq!(
            interface_number(r"\\?\hid#vid_3554&pid_fa09&mi_1a#8&1&0&0000"),
            Some(0x1a)
        );
        assert_eq!(
            interface_number(r"\\?\hid#vid_3554&pid_fa09#8&1&0&0000"),
            None
        );
        assert_eq!(interface_number(r"\\?\hid#vid_3554&pid_fa09&mi_"), None);
    }

    #[test]
    fn padding_extends_but_never_truncates() {
        assert_eq!(padded(&[1, 2], 4), vec![1, 2, 0, 0]);
        assert_eq!(padded(&[1, 2, 3], 2), vec![1, 2, 3]);
    }

    #[test]
    fn percent_scales_and_clamps() {
        let cap = |min, max| ValueCap {
            report_id: 0,
            usage_page: 6,
            usage: 0x20,
            logical_min: min,
            logical_max: max,
            link_collection: 0,
        };
        assert_eq!(cap(0, 100).percent(42), Some(42));
        assert_eq!(cap(0, 255).percent(255), Some(100));
        assert_eq!(cap(10, 20).percent(15), Some(50));
        assert_eq!(cap(0, 100).percent(500), Some(100));
        assert_eq!(cap(10, 20).percent(0), Some(0));
        assert_eq!(cap(5, 5).percent(5), None);
    }

    #[test]
    #[ignore = "needs HID devices"]
    #[allow(
        clippy::print_stdout,
        reason = "hardware sanity test prints what it finds"
    )]
    fn enumerate_real_devices() {
        let all = enumerate();
        for i in &all {
            let opened = HidHandle::open_query_only(i).is_some();
            println!(
                "{:04x}:{:04x} if={:?} page={:04x}/{:04x} in={} out={} feat={} query_open={} {:?}",
                i.vendor_id,
                i.product_id,
                i.interface,
                i.usage_page,
                i.usage,
                i.input_len,
                i.output_len,
                i.feature_len,
                opened,
                i.product
            );
        }
        assert!(!all.is_empty(), "no HID collections found");
    }

    #[test]
    #[ignore = "needs HID devices"]
    #[allow(
        clippy::print_stdout,
        reason = "hardware sanity test prints what it finds"
    )]
    fn open_receiver_collections() {
        let all = enumerate();
        // Read/write handles on the vendor collections of the two receivers: open, drain, time out, close.
        for i in all
            .iter()
            .filter(|i| matches!(i.vendor_id, 0x3554 | 0x046d) && i.usage_page >= 0xff00)
        {
            let h = HidHandle::open(i);
            println!(
                "rw open {:04x}:{:04x} {:04x}/{:04x}: {}",
                i.vendor_id,
                i.product_id,
                i.usage_page,
                i.usage,
                h.is_some()
            );
            if let Some(mut h) = h {
                h.drain();
                println!("  quiet read: {:?}", h.read(Duration::from_millis(30)));
            }
        }
    }
}
