//! Minimal Win32 HID enumeration and report I/O for Pupue's RawHID link.
//!
//! This replaces the `hidapi` Python extension with a small layer built on the
//! Windows SetupAPI and HID APIs already exposed by `windows-sys`:
//!
//! * [`enumerate_hid_devices`] walks the HID device-interface class with
//!   `SetupDiGetClassDevsW(HidD_GetHidGuid())` and reports usage page/usage,
//!   vendor/product ids and the USB interface number parsed from the device path;
//! * [`HidHandle`] opens one interface with `CreateFileW` and performs
//!   non-blocking overlapped `ReadFile` / `WriteFile` calls on 64-byte reports.
//!
//! [`HidBackend`] is the small injection point used by `hidlink` tests: the
//! production implementation is [`WindowsHidBackend`]; a test can implement the
//! trait over an in-memory canvas without touching a real controller.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use serde::Serialize;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HidD_FlushQueue, HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid,
    HidD_GetManufacturerString, HidD_GetPreparsedData, HidD_GetProductString,
    HidD_GetSerialNumberString, HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS,
    PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_HANDLE_EOF, ERROR_IO_PENDING, ERROR_NO_MORE_ITEMS,
    ERROR_OPERATION_ABORTED, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// Size of a protocol report payload (without the leading report-ID byte).
pub const REPORT_PAYLOAD: usize = 64;
/// Size of the Windows HID report written to the device: report ID + payload.
pub const REPORT_WIRE_LEN: usize = 65;

/// One HID interface as reported by the HID class enumerator.
///
/// This mirrors `hid.enumerate()`'s dictionary from the Python implementation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct HidDeviceInfo {
    /// Device interface path (`\\?\hid#vid_...`), usable with [`HidBackend::open`].
    pub path: String,
    pub vendor_id: u16,
    pub product_id: u16,
    /// Top-level usage page (0xFFC0 for the vendor RawHID collection).
    pub usage_page: u16,
    pub usage: u16,
    /// USB interface number parsed from `&mi_XX` in the path (`None` if absent).
    #[serde(rename = "interface")]
    pub interface_number: Option<i32>,
    pub product: Option<String>,
    pub manufacturer: Option<String>,
    pub serial: Option<String>,
}

impl HidDeviceInfo {
    /// Python-compatible dictionary for diagnostics and logs.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "usage_page": self.usage_page,
            "usage": self.usage,
            "interface": self.interface_number,
            "product": self.product,
            "manufacturer": self.manufacturer,
            "serial": self.serial,
        })
    }
}

/// One non-blocking RawHID transport handle.
///
/// `write_report` receives the 64-byte protocol payload and is responsible for
/// the leading report-ID byte (0x00 on Windows). `read_report` removes that
/// byte and returns payload bytes, or `Ok(0)` when no report is pending.
pub trait HidIo: Send {
    /// Send one 64-byte payload. Returns the number of bytes written, including
    /// the report-ID byte on platforms where hidapi reported 65.
    fn write_report(&mut self, payload: &[u8]) -> Result<usize, String>;
    /// Read one pending report without blocking. `Ok(0)` means "nothing yet".
    fn read_report(&mut self, buf: &mut [u8]) -> Result<usize, String>;
    /// Close the underlying handle. Idempotent.
    fn close(&mut self);
}

/// Enumeration and open operations used by [`crate::hidlink::RawHidLink`].
///
/// `Send + Sync` so the link can be shared behind its own mutex; tests supply
/// their own implementation to simulate a controller or a cable fault.
pub trait HidBackend: Send + Sync {
    /// All present HID interfaces in the system HID namespace, unfiltered.
    fn enumerate(&self) -> Result<Vec<HidDeviceInfo>, String>;
    /// Open the interface at `path` for read/write report I/O.
    fn open(&self, path: &str) -> Result<Box<dyn HidIo>, String>;
}

/// Production backend: SetupAPI enumeration and overlapped Win32 HID handles.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsHidBackend;

impl HidBackend for WindowsHidBackend {
    fn enumerate(&self) -> Result<Vec<HidDeviceInfo>, String> {
        enumerate_hid_devices()
    }

    fn open(&self, path: &str) -> Result<Box<dyn HidIo>, String> {
        Ok(Box::new(HidHandle::open(path)?))
    }
}

/// Default backend used by `RawHidLink::new`.
pub fn default_backend() -> Box<dyn HidBackend> {
    Box::new(WindowsHidBackend)
}

/// Enumerate all present HID interfaces without touching any device reports.
///
/// The HID class GUID comes from `HidD_GetHidGuid`; `DIGCF_PRESENT |
/// `DIGCF_DEVICEINTERFACE` yields one entry per HID collection. Strings and
/// usage data are read through a zero-access handle fallback when a device
/// refuses read/write access, so a present but protected collection is still
/// listed (with `usage_page == 0`) instead of vanishing from diagnostics.
pub fn enumerate_hid_devices() -> Result<Vec<HidDeviceInfo>, String> {
    unsafe {
        let mut guid = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let hdev = SetupDiGetClassDevsW(
            &guid,
            ptr::null(),
            ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if hdev == INVALID_HANDLE_VALUE as isize || hdev == 0 {
            let err = GetLastError();
            return Err(format!("SetupDiGetClassDevsW failed: {}", error_text(err)));
        }
        let mut out: Vec<HidDeviceInfo> = Vec::new();
        let mut index: u32 = 0;
        loop {
            let mut data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(hdev, ptr::null(), &guid, index, &mut data) == 0 {
                let err = GetLastError();
                if err != ERROR_NO_MORE_ITEMS {
                    // Partial enumeration is still useful; stop quietly here and
                    // let the caller see whatever was collected.
                    break;
                }
                break;
            }
            index = index.saturating_add(1);
            let path = device_interface_path(hdev, &data);
            let Some(path) = path else { continue };
            if let Some(info) = describe_interface(&path) {
                out.push(info);
            }
        }
        SetupDiDestroyDeviceInfoList(hdev);
        Ok(out)
    }
}

/// Extract the interface path from a `SP_DEVICE_INTERFACE_DATA` entry.
unsafe fn device_interface_path(hdev: HDEVINFO, data: &SP_DEVICE_INTERFACE_DATA) -> Option<String> {
    let mut required: u32 = 0;
    // First call with a NULL detail pointer asks for the required size.
    let _ = SetupDiGetDeviceInterfaceDetailW(
        hdev,
        data,
        ptr::null_mut(),
        0,
        &mut required,
        ptr::null_mut(),
    );
    if required < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 {
        return None;
    }
    let mut buffer: Vec<u8> = vec![0u8; required as usize];
    let detail = buffer.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
    (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
    if SetupDiGetDeviceInterfaceDetailW(
        hdev,
        data,
        detail,
        required,
        &mut required,
        ptr::null_mut(),
    ) == 0
    {
        return None;
    }
    let offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
    let units = (required as usize).saturating_sub(offset) / 2;
    if units == 0 {
        return None;
    }
    let path_ptr = buffer.as_ptr().add(offset) as *const u16;
    let slice = std::slice::from_raw_parts(path_ptr, units);
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    if end == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&slice[..end]))
}

/// Parse the `&mi_XX` USB interface number out of a HID interface path.
pub fn parse_interface_number(path: &str) -> Option<i32> {
    let lower = path.to_ascii_lowercase();
    let start = lower.find("mi_")? + 3;
    let rest = lower.get(start..)?;
    if rest.len() < 2 {
        return None;
    }
    u8::from_str_radix(&rest[..2], 16).ok().map(i32::from)
}

/// Read attributes, usage and strings for one interface path. Returns `None`
/// when the interface cannot be opened at all (it is then not listed, exactly
/// like a hidapi enumerate entry that the OS no longer considers present).
unsafe fn describe_interface(path: &str) -> Option<HidDeviceInfo> {
    let handle = open_raw(path, GENERIC_READ | GENERIC_WRITE).or_else(|| open_raw(path, 0))?;
    let mut info = HidDeviceInfo {
        path: path.to_string(),
        interface_number: parse_interface_number(path),
        ..HidDeviceInfo::default()
    };
    let mut attrs = HIDD_ATTRIBUTES {
        Size: size_of::<HIDD_ATTRIBUTES>() as u32,
        VendorID: 0,
        ProductID: 0,
        VersionNumber: 0,
    };
    if HidD_GetAttributes(handle, &mut attrs) {
        info.vendor_id = attrs.VendorID;
        info.product_id = attrs.ProductID;
    }
    let mut preparsed: PHIDP_PREPARSED_DATA = 0;
    if HidD_GetPreparsedData(handle, &mut preparsed) && preparsed != 0 {
        let mut caps = HIDP_CAPS::default();
        if HidP_GetCaps(preparsed, &mut caps) == HIDP_STATUS_SUCCESS {
            info.usage_page = caps.UsagePage;
            info.usage = caps.Usage;
        }
        HidD_FreePreparsedData(preparsed);
    }
    info.product = hid_string(handle, HidString::Product);
    info.manufacturer = hid_string(handle, HidString::Manufacturer);
    info.serial = hid_string(handle, HidString::Serial);
    CloseHandle(handle);
    Some(info)
}

enum HidString {
    Product,
    Manufacturer,
    Serial,
}

/// Read a wide HID string descriptor via `HidD_Get*String`. The buffer is 128
/// UTF-16 code units (256 bytes); strings are NUL-terminated by the API.
unsafe fn hid_string(handle: HANDLE, which: HidString) -> Option<String> {
    let mut buffer = [0u16; 128];
    let bytes = (buffer.len() * size_of::<u16>()) as u32;
    let ok: bool = match which {
        HidString::Product => {
            HidD_GetProductString(handle, buffer.as_mut_ptr() as *mut c_void, bytes)
        }
        HidString::Manufacturer => {
            HidD_GetManufacturerString(handle, buffer.as_mut_ptr() as *mut c_void, bytes)
        }
        HidString::Serial => {
            HidD_GetSerialNumberString(handle, buffer.as_mut_ptr() as *mut c_void, bytes)
        }
    };
    if !ok {
        return None;
    }
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    if end == 0 {
        return None;
    }
    let value = String::from_utf16_lossy(&buffer[..end]);
    let trimmed = value.trim_matches('\0').trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// `CreateFileW` wrapper for a device interface path. Returns `None` on failure.
unsafe fn open_raw(path: &str, access: u32) -> Option<HANDLE> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = CreateFileW(
        wide.as_ptr(),
        access,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        ptr::null(),
        OPEN_EXISTING,
        FILE_FLAG_OVERLAPPED,
        ptr::null_mut(),
    );
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        None
    } else {
        Some(handle)
    }
}

fn error_text(code: u32) -> String {
    format!(
        "{} (Win32 error {code})",
        std::io::Error::from_raw_os_error(code as i32)
    )
}

/// Overlapped Win32 HID handle used by the production backend.
///
/// Reads are polled with a zero-millisecond wait: when no report is queued the
/// pending `ReadFile` is cancelled and reaped before returning `Ok(0)`. Writes
/// wait up to 500 ms for completion so a wedged device cannot stall the trigger
/// loop forever. Both operations serialize on `&mut self`; `RawHidLink` owns
/// that exclusivity through its mutex.
pub struct HidHandle {
    handle: HANDLE,
    read_event: HANDLE,
    write_event: HANDLE,
    closed: bool,
}

// HANDLE is a raw pointer that is only used by this handle's owning thread at a
// time (the link mutex serializes calls); moving the handle between threads is
// safe because the OS handle is process-wide.
unsafe impl Send for HidHandle {}

impl HidHandle {
    /// Open the interface at `path` with read/write access.
    pub fn open(path: &str) -> Result<Self, String> {
        unsafe {
            let handle = open_raw(path, GENERIC_READ | GENERIC_WRITE).ok_or_else(|| {
                format!("open failed: {} (path {path})", error_text(GetLastError()))
            })?;
            let read_event = CreateEventW(ptr::null(), 1, 0, ptr::null());
            let write_event = CreateEventW(ptr::null(), 1, 0, ptr::null());
            if read_event.is_null() || write_event.is_null() {
                let err = GetLastError();
                if !read_event.is_null() {
                    CloseHandle(read_event);
                }
                if !write_event.is_null() {
                    CloseHandle(write_event);
                }
                CloseHandle(handle);
                return Err(format!("open failed: {}", error_text(err)));
            }
            // Drop reports queued before this open (stale PONG/stats frames).
            let _ = HidD_FlushQueue(handle);
            Ok(Self {
                handle,
                read_event,
                write_event,
                closed: false,
            })
        }
    }
}

impl HidIo for HidHandle {
    fn write_report(&mut self, payload: &[u8]) -> Result<usize, String> {
        if self.closed {
            return Err("device is closed".to_string());
        }
        if payload.len() != REPORT_PAYLOAD {
            return Err(format!(
                "RawHID report must be {REPORT_PAYLOAD} bytes, got {}",
                payload.len()
            ));
        }
        let mut raw = [0u8; REPORT_WIRE_LEN];
        raw[1..].copy_from_slice(payload);
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = self.write_event;
        unsafe { ResetEvent(self.write_event) };
        let mut written: u32 = 0;
        let ok = unsafe {
            WriteFile(
                self.handle,
                raw.as_ptr(),
                raw.len() as u32,
                &mut written,
                &mut overlapped,
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_IO_PENDING {
                return Err(format!("write failed: {}", error_text(err)));
            }
            let wait = unsafe { WaitForSingleObject(self.write_event, 500) };
            if wait != WAIT_OBJECT_0 {
                unsafe { CancelIoEx(self.handle, &overlapped) };
                let mut cancelled: u32 = 0;
                unsafe { GetOverlappedResult(self.handle, &overlapped, &mut cancelled, 1) };
                return Err(if wait == WAIT_TIMEOUT {
                    "write timed out".to_string()
                } else {
                    format!("write wait failed (wait={wait})")
                });
            }
            let mut got: u32 = 0;
            if unsafe { GetOverlappedResult(self.handle, &overlapped, &mut got, 0) } == 0 {
                let err = unsafe { GetLastError() };
                return Err(format!("write failed: {}", error_text(err)));
            }
            written = got;
        }
        Ok(written as usize)
    }

    fn read_report(&mut self, buf: &mut [u8]) -> Result<usize, String> {
        if self.closed {
            return Err("device is closed".to_string());
        }
        if buf.is_empty() {
            return Ok(0);
        }
        let mut raw = [0u8; REPORT_WIRE_LEN];
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = self.read_event;
        unsafe { ResetEvent(self.read_event) };
        let mut read: u32 = 0;
        let ok = unsafe {
            ReadFile(
                self.handle,
                raw.as_mut_ptr(),
                raw.len() as u32,
                &mut read,
                &mut overlapped,
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_IO_PENDING {
                return Err(format!("read failed: {}", error_text(err)));
            }
            // Non-blocking poll: zero-millisecond wait, then cancel + reap so the
            // stack buffer stays valid until the kernel is done with the IRP.
            let wait = unsafe { WaitForSingleObject(self.read_event, 0) };
            if wait != WAIT_OBJECT_0 {
                unsafe { CancelIoEx(self.handle, &overlapped) };
                let mut cancelled: u32 = 0;
                unsafe { GetOverlappedResult(self.handle, &overlapped, &mut cancelled, 1) };
                if wait == WAIT_TIMEOUT {
                    return Ok(0);
                }
                return Err(format!("read wait failed (wait={wait})"));
            }
            let mut got: u32 = 0;
            if unsafe { GetOverlappedResult(self.handle, &overlapped, &mut got, 0) } == 0 {
                let err = unsafe { GetLastError() };
                if err == ERROR_OPERATION_ABORTED || err == ERROR_HANDLE_EOF {
                    return Ok(0);
                }
                return Err(format!("read failed: {}", error_text(err)));
            }
            read = got;
        }
        // The HID read buffer always begins with the report-ID byte; the
        // protocol payload is what follows. A one-byte report carries no payload.
        if read <= 1 {
            return Ok(0);
        }
        let payload = &raw[1..(read as usize).min(raw.len())];
        let take = payload.len().min(buf.len());
        buf[..take].copy_from_slice(&payload[..take]);
        Ok(take)
    }

    fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        unsafe {
            // Cancel any operation still in flight before closing the handles.
            let _ = CancelIoEx(self.handle, ptr::null());
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                let _ = CloseHandle(self.handle);
            }
            if !self.read_event.is_null() {
                let _ = CloseHandle(self.read_event);
            }
            if !self.write_event.is_null() {
                let _ = CloseHandle(self.write_event);
            }
        }
    }
}

impl Drop for HidHandle {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_number_is_parsed_from_usb_paths() {
        assert_eq!(
            parse_interface_number("\\\\?\\hid#vid_1038&pid_1820&mi_00#7&1a2b"),
            Some(0)
        );
        assert_eq!(
            parse_interface_number("\\\\?\\hid#vid_1038&pid_1820&mi_01#7&1a2b"),
            Some(1)
        );
        assert_eq!(
            parse_interface_number("\\\\?\\hid#vid_1038&pid_1820&mi_02#7"),
            Some(2)
        );
        assert_eq!(parse_interface_number("\\\\?\\hid#vid_1038&pid_1820"), None);
        assert_eq!(parse_interface_number(""), None);
        assert_eq!(parse_interface_number("mi_zz"), None);
    }

    #[test]
    fn info_json_uses_the_python_field_names() {
        let info = HidDeviceInfo {
            path: "p".into(),
            vendor_id: 0x1038,
            product_id: 0x1820,
            usage_page: 0xFFC0,
            usage: 0x0C00,
            interface_number: Some(0),
            product: Some("Rival 3".into()),
            manufacturer: Some("SteelSeries".into()),
            serial: None,
        };
        let json = info.to_json();
        assert_eq!(json["usage_page"], 0xFFC0);
        assert_eq!(json["usage"], 0x0C00);
        assert_eq!(json["interface"], 0);
        assert_eq!(json["product"], "Rival 3");
        assert!(json.get("vendor_id").is_none());
    }

    #[test]
    fn enumeration_works_on_this_windows_host() {
        // No controller is required: every Windows machine with HID input has at
        // least one HID collection, and an empty list is still a valid result.
        match enumerate_hid_devices() {
            Ok(devices) => {
                for dev in &devices {
                    assert!(!dev.path.is_empty(), "enumerated device without a path");
                    assert_eq!(dev.interface_number, parse_interface_number(&dev.path));
                }
                let backend = WindowsHidBackend;
                let all = backend.enumerate().expect("backend enumerate");
                assert_eq!(all.len(), devices.len());
                if let Some(first) = devices.first() {
                    let filtered: Vec<_> = all
                        .iter()
                        .filter(|d| {
                            d.vendor_id == first.vendor_id && d.product_id == first.product_id
                        })
                        .collect();
                    assert!(!filtered.is_empty());
                    assert!(filtered.iter().all(|d| d.vendor_id == first.vendor_id));
                }
            }
            Err(err) => panic!("SetupAPI HID enumeration failed: {err}"),
        }
    }

    #[test]
    fn opening_a_missing_path_reports_open_failed() {
        let backend = WindowsHidBackend;
        let err = backend
            .open("\\\\?\\hid#vid_ffff&pid_ffff#does-not-exist")
            .err()
            .expect("a nonexistent interface must not open");
        assert!(err.contains("open failed"), "unexpected error: {err}");
    }
}
