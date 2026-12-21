//! Measure aggregate reports for one directly attached mouse or the Pupue
//! board. Port of \`core/mouse_bench.py\` (schema \`pupue.mouse-bench/1\`).
//!
//! The direct path uses Win32 Raw Input: a message-only window receives
//! \`WM_INPUT\` headers (and, for the button test, the 24-byte mouse payload)
//! and counts events for one selected device. No input is ever injected.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::config::{Config, DEFAULT_PID, DEFAULT_VID};
use crate::diagnostics::{self, print_rows, Row};
use crate::mouse_check::{board_connect_issue, board_handshake_issue, BoardLink};

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, RegisterRawInputDevices,
    HRAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RIDEV_DEVNOTIFY,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIDI_DEVICENAME, RID_HEADER, RID_INPUT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindowLongPtrW,
    MsgWaitForMultipleObjectsEx, PeekMessageW, RegisterClassW, SetWindowLongPtrW, UnregisterClassW,
    GWLP_USERDATA, HWND_MESSAGE, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WNDCLASSW,
};

pub const SCHEMA: &str = "pupue.mouse-bench/1";
pub const MAX_SECONDS: f64 = 900.0;
pub const MAX_BYTES: usize = 8192;
const RAW_FAILURE: u32 = 0xFFFF_FFFF;
const RAW_MOUSE_BYTES: usize = 24;
const RAW_MOUSE_BUTTON_FLAGS_OFFSET: usize = 4;
const RAW_MOUSE_BUTTON_MASK: u16 = 0x03FF;
const RIM_TYPEMOUSE: u32 = 0;
const WM_INPUT: u32 = 0x00FF;
const WM_INPUT_DEVICE_CHANGE: u32 = 0x00FE;
const GIDC_REMOVAL: usize = 2;
const MAX_MOUSE_REPORTS_PER_SECOND: f64 = 10_000.0;

/// Callback invoked by the Raw Input window for button transitions.
/// \`None\` flags mean the payload could not be read (an interruption).
pub type ButtonEventFn = Box<dyn FnMut(u32, Option<u16>)>;

/// One eligible directly attached USB mouse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectMouse {
    /// Raw Input device handle (opaque; also the \`lParam\` of device events).
    pub handle: usize,
    /// Product label shown by \`--list-mice\`, or "USB mouse".
    pub name: String,
}

fn last_error_text() -> String {
    let code = unsafe { GetLastError() };
    std::io::Error::from_raw_os_error(code as i32).to_string()
}

fn round_to(value: f64, factor: f64) -> f64 {
    (value * factor).round() / factor
}

/// Python \`format(value, 'g')\` for the values these reports contain.
pub fn fmt_g(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    let abs = value.abs();
    if !(1e-4..1e6).contains(&abs) {
        let raw = format!("{value:.5e}");
        if let Some((mantissa, exponent)) = raw.split_once('e') {
            let exp: i32 = exponent.parse().unwrap_or(0);
            let mantissa = if mantissa.contains('.') {
                mantissa.trim_end_matches('0').trim_end_matches('.')
            } else {
                mantissa
            };
            return format!(
                "{mantissa}e{}{:02}",
                if exp < 0 { '-' } else { '+' },
                exp.abs()
            );
        }
        return raw;
    }
    let digits_before = if abs >= 1.0 {
        abs.log10().floor() as i32 + 1
    } else {
        0
    };
    let precision = (6 - digits_before).max(0) as usize;
    let raw = format!("{value:.precision$}");
    if raw.contains('.') {
        raw.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        raw
    }
}

// ---------------------------------------------------------------------------
// Enumeration
// ---------------------------------------------------------------------------

/// Extract the USB VID/PID from an eligible Raw Input HID path.
pub fn usb_ids_from_path(path: &str) -> Option<(u16, u16)> {
    if !path.to_lowercase().starts_with("\\\\?\\hid#") {
        return None;
    }
    let regex = Regex::new(r"(?i)VID_([0-9a-f]{4})&PID_([0-9a-f]{4})(?:&|#|$)").ok()?;
    let captures = regex.captures(path)?;
    let vid = u16::from_str_radix(captures.get(1)?.as_str(), 16).ok()?;
    let pid = u16::from_str_radix(captures.get(2)?.as_str(), 16).ok()?;
    Some((vid, pid))
}

fn product_name_from_registry(vid: u16, pid: u16) -> Option<String> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let key_path = format!("SYSTEM\\CurrentControlSet\\Enum\\HID\\VID_{vid:04X}&PID_{pid:04X}");
    let base = hklm.open_subkey_with_flags(&key_path, KEY_READ).ok()?;
    for instance in base.enum_keys().filter_map(Result::ok) {
        let Ok(device) = base.open_subkey_with_flags(&instance, KEY_READ) else {
            continue;
        };
        for property in ["FriendlyName", "DeviceDesc"] {
            let Ok(raw) = device.get_value::<String, _>(property) else {
                continue;
            };
            let value = match raw.rsplit_once(';') {
                Some((_, tail)) => tail,
                None => raw.as_str(),
            };
            // Python: product[:80] filtered to printable characters, then strip().
            let label: String = value
                .chars()
                .filter(|character| !character.is_control())
                .take(80)
                .collect::<String>()
                .trim()
                .to_string();
            if !label.is_empty() {
                return Some(label);
            }
        }
    }
    None
}

/// Product label for a HID VID/PID, or the generic fallback.
pub fn product_name(vid: u16, pid: u16) -> String {
    product_name_from_registry(vid, pid).unwrap_or_else(|| "USB mouse".to_string())
}

/// Apply the Raw Input path filter/exclusion rules to already-enumerated
/// devices. Kept separate from Win32 so the rules are testable.
pub fn collect_direct_mice(
    entries: &[(usize, String)],
    cfg: Option<&Config>,
    name_of: &mut dyn FnMut(u16, u16) -> String,
) -> Vec<DirectMouse> {
    let mut excluded: HashSet<(u16, u16)> = HashSet::new();
    excluded.insert((0x2341, 0x8036)); // stock Leonardo
    excluded.insert((0x2A03, 0x8036)); // stock Leonardo (Arduino)
    excluded.insert((DEFAULT_VID, DEFAULT_PID)); // bundled Rival 3 bridge
    if let Some(cfg) = cfg {
        excluded.insert((cfg.vid(), cfg.pid()));
    }
    let mut candidates: Vec<(String, DirectMouse)> = Vec::new();
    for (handle, path) in entries {
        let Some((vid, pid)) = usb_ids_from_path(path) else {
            continue;
        };
        if excluded.contains(&(vid, pid)) {
            continue;
        }
        candidates.push((
            path.clone(),
            DirectMouse {
                handle: *handle,
                name: name_of(vid, pid),
            },
        ));
    }
    candidates.sort_by(|left, right| left.0.cmp(&right.0));
    candidates.into_iter().map(|(_, mouse)| mouse).collect()
}

fn enumerate_raw_mouse_paths() -> Result<Vec<(usize, String)>, String> {
    let mut count: u32 = 0;
    for _ in 0..3 {
        let size = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
        let status = unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, size) };
        if status == RAW_FAILURE {
            return Err(format!(
                "Windows Raw Input enumeration failed: {}",
                last_error_text()
            ));
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut devices: Vec<RAWINPUTDEVICELIST> =
            vec![RAWINPUTDEVICELIST::default(); count as usize];
        let found = unsafe { GetRawInputDeviceList(devices.as_mut_ptr(), &mut count, size) };
        if found == RAW_FAILURE {
            continue;
        }
        let mut out = Vec::new();
        for entry in devices.iter().take(found as usize) {
            if entry.dwType != RIM_TYPEMOUSE || entry.hDevice.is_null() {
                continue;
            }
            let mut length: u32 = 0;
            let status = unsafe {
                GetRawInputDeviceInfoW(
                    entry.hDevice,
                    RIDI_DEVICENAME,
                    std::ptr::null_mut(),
                    &mut length,
                )
            };
            if status == RAW_FAILURE || length == 0 || length > 4096 {
                continue;
            }
            let mut buffer: Vec<u16> = vec![0u16; length as usize + 1];
            let mut written: u32 = length + 1;
            let status = unsafe {
                GetRawInputDeviceInfoW(
                    entry.hDevice,
                    RIDI_DEVICENAME,
                    buffer.as_mut_ptr() as *mut c_void,
                    &mut written,
                )
            };
            if status == RAW_FAILURE {
                continue;
            }
            let end = buffer
                .iter()
                .position(|&character| character == 0)
                .unwrap_or(buffer.len());
            let path = String::from_utf16_lossy(&buffer[..end]);
            out.push((entry.hDevice as usize, path));
        }
        return Ok(out);
    }
    Err(
        "Windows mouse enumeration changed during the scan. Retry with the USB devices connected."
            .to_string(),
    )
}

/// Enumerate directly attached USB mice in a stable path order. The Pupue
/// bridge identities (bundled and configured) are excluded.
pub fn direct_mice(cfg: Option<&Config>) -> Result<Vec<DirectMouse>, String> {
    let entries = enumerate_raw_mouse_paths()?;
    Ok(collect_direct_mice(&entries, cfg, &mut product_name))
}

/// Pick the 1-based device number, requiring an explicit choice when several
/// eligible mice are connected.
pub fn select_direct_mouse<'a>(
    devices: &'a [DirectMouse],
    device: Option<i32>,
) -> Result<&'a DirectMouse, String> {
    if devices.is_empty() {
        return Err("Windows Raw Input found no eligible directly attached USB mouse.".to_string());
    }
    if device.is_none() && devices.len() != 1 {
        return Err(
            "More than one USB mouse was found. List the mice and choose the device number."
                .to_string(),
        );
    }
    let number = device.unwrap_or(1);
    if number < 1 || number as usize > devices.len() {
        return Err("Choose a currently listed direct mouse device number.".to_string());
    }
    Ok(&devices[(number - 1) as usize])
}

/// \`--list-mice\`: print the numbered direct mouse candidates.
pub fn list_direct_mice(cfg: &Config) -> i32 {
    let devices = match direct_mice(Some(cfg)) {
        Ok(devices) => devices,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    if devices.is_empty() {
        eprintln!("Windows Raw Input found no eligible directly attached USB mouse.");
        return 2;
    }
    let rows: Vec<Row> = devices
        .iter()
        .enumerate()
        .map(|(index, item)| (format!("Device {}", index + 1), item.name.clone(), None))
        .collect();
    print_rows(&rows);
    0
}

// ---------------------------------------------------------------------------
// Windows Raw Input window
// ---------------------------------------------------------------------------

type GetRawFn = Box<dyn FnMut(HRAWINPUT, u32, *mut c_void, *mut u32, u32) -> u32>;
type DefProcFn = Box<dyn FnMut(HWND, u32, WPARAM, LPARAM) -> LRESULT>;

struct Inner {
    device: usize,
    received: u64,
    removed: bool,
    read_errors: u64,
    message_time: u32,
    button_events: Option<ButtonEventFn>,
    get_raw: GetRawFn,
    def_proc: DefProcFn,
}

impl Inner {
    fn handle_message(
        &mut self,
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_INPUT {
            let header_size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
            let mut header = RAWINPUTHEADER::default();
            let mut read_size = header_size;
            let read = (self.get_raw)(
                lparam as HRAWINPUT,
                RID_HEADER,
                &mut header as *mut RAWINPUTHEADER as *mut c_void,
                &mut read_size,
                header_size,
            );
            if read == header_size {
                if header.dwType == 0 && header.hDevice as usize == self.device {
                    self.received += 1;
                    if self.button_events.is_some() {
                        self.read_buttons(lparam as HRAWINPUT, header_size);
                    }
                }
            } else {
                self.read_errors += 1;
                if let Some(callback) = self.button_events.as_mut() {
                    callback(self.message_time, None);
                }
            }
        } else if message == WM_INPUT_DEVICE_CHANGE
            && wparam == GIDC_REMOVAL
            && lparam as usize == self.device
        {
            self.removed = true;
        }
        (self.def_proc)(hwnd, message, wparam, lparam)
    }

    fn read_buttons(&mut self, hraw: HRAWINPUT, header_size: u32) {
        #[repr(C, align(8))]
        struct ButtonBuffer {
            header: RAWINPUTHEADER,
            data: [u8; RAW_MOUSE_BYTES],
        }
        let mut buffer = ButtonBuffer {
            header: RAWINPUTHEADER::default(),
            data: [0u8; RAW_MOUSE_BYTES],
        };
        let expected = std::mem::size_of::<ButtonBuffer>() as u32;
        let mut size = expected;
        let read = (self.get_raw)(
            hraw,
            RID_INPUT,
            &mut buffer as *mut ButtonBuffer as *mut c_void,
            &mut size,
            header_size,
        );
        let mut flags: Option<u16> = None;
        let offset = header_size as usize + RAW_MOUSE_BUTTON_FLAGS_OFFSET;
        if read != expected {
            self.read_errors += 1;
        } else if offset + 2 <= expected as usize {
            let raw = unsafe {
                std::slice::from_raw_parts(
                    &buffer as *const ButtonBuffer as *const u8,
                    expected as usize,
                )
            };
            flags =
                Some(u16::from_le_bytes([raw[offset], raw[offset + 1]]) & RAW_MOUSE_BUTTON_MASK);
        } else {
            self.read_errors += 1;
        }
        // Temporary raw input data is cleared immediately, like the original.
        unsafe {
            std::ptr::write_bytes(
                &mut buffer as *mut ButtonBuffer as *mut u8,
                0,
                expected as usize,
            )
        };
        if flags.is_none() || flags != Some(0) {
            if let Some(callback) = self.button_events.as_mut() {
                callback(self.message_time, flags);
            }
        }
    }
}

unsafe extern "system" fn raw_mouse_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<Inner>;
    if !pointer.is_null() {
        if let Ok(mut inner) = (*pointer).try_borrow_mut() {
            return inner.handle_message(hwnd, message, wparam, lparam);
        }
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}

/// A message-only window registered for Raw Input mouse events. Counts only
/// the selected device's \`WM_INPUT\` headers and optionally reads its button
/// flags; never calls \`SendInput\` or otherwise generates input.
pub struct RawMouseWindow {
    inner: Rc<RefCell<Inner>>,
    window: HWND,
    instance: windows_sys::Win32::Foundation::HINSTANCE,
    class_name: Vec<u16>,
    registered: bool,
    userdata: Option<isize>,
}

impl RawMouseWindow {
    pub fn new(device: &DirectMouse, button_events: Option<ButtonEventFn>) -> Result<Self, String> {
        let inner = Rc::new(RefCell::new(Inner {
            device: device.handle,
            received: 0,
            removed: false,
            read_errors: 0,
            message_time: 0,
            button_events,
            get_raw: Box::new(|hraw, command, data, size, header_size| unsafe {
                GetRawInputData(hraw, command, data, size, header_size)
            }),
            def_proc: Box::new(|hwnd, message, wparam, lparam| unsafe {
                DefWindowProcW(hwnd, message, wparam, lparam)
            }),
        }));
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
        let class_name: Vec<u16> = format!("PupueRawMouseBench-{serial}\0")
            .encode_utf16()
            .collect();
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let window_class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(raw_mouse_window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        if unsafe { RegisterClassW(&window_class) } == 0 {
            return Err(format!("RegisterClassW failed: {}", last_error_text()));
        }
        let state_ptr = Rc::into_raw(Rc::clone(&inner));
        let empty_name: Vec<u16> = vec![0];
        let window = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                empty_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if window.is_null() {
            let error = last_error_text();
            unsafe {
                UnregisterClassW(class_name.as_ptr(), instance);
                drop(Rc::from_raw(state_ptr));
            }
            return Err(format!("CreateWindowExW failed: {error}"));
        }
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, state_ptr as isize) };
        let registration = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            hwndTarget: window,
        };
        let registered = unsafe {
            RegisterRawInputDevices(
                &registration,
                1,
                std::mem::size_of::<RAWINPUTDEVICE>() as u32,
            )
        };
        if registered == 0 {
            let error = last_error_text();
            unsafe {
                DestroyWindow(window);
                UnregisterClassW(class_name.as_ptr(), instance);
                drop(Rc::from_raw(state_ptr));
            }
            return Err(format!("RegisterRawInputDevices failed: {error}"));
        }
        Ok(Self {
            inner,
            window,
            instance,
            class_name,
            registered: true,
            userdata: Some(state_ptr as isize),
        })
    }

    /// Wait up to \`timeout\` (capped at 0.1 s) for messages, drain at most 512
    /// and return how many selected-device reports arrived since the last poll.
    pub fn poll(&mut self, timeout: f64) -> Result<u64, String> {
        if self.window.is_null() {
            let mut inner = self.inner.borrow_mut();
            let count = inner.received;
            inner.received = 0;
            return Ok(count);
        }
        let limit = (timeout.min(0.1).max(0.0) * 1000.0).ceil() as u32;
        let wait = unsafe {
            MsgWaitForMultipleObjectsEx(
                0,
                std::ptr::null(),
                limit,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if wait == RAW_FAILURE {
            return Err(format!(
                "MsgWaitForMultipleObjectsEx failed: {}",
                last_error_text()
            ));
        }
        let mut message = MSG::default();
        for _ in 0..512 {
            let available = unsafe { PeekMessageW(&mut message, self.window, 0, 0, PM_REMOVE) };
            if available == 0 {
                break;
            }
            self.inner.borrow_mut().message_time = message.time;
            unsafe { DispatchMessageW(&message) };
        }
        let mut inner = self.inner.borrow_mut();
        let count = inner.received;
        inner.received = 0;
        Ok(count)
    }

    pub fn removed(&self) -> bool {
        self.inner.borrow().removed
    }

    pub fn read_errors(&self) -> u64 {
        self.inner.borrow().read_errors
    }

    pub fn received(&self) -> u64 {
        self.inner.borrow().received
    }

    /// Remove registration, destroy the window and unregister the class.
    pub fn close(&mut self) {
        if self.registered {
            let remove = RAWINPUTDEVICE {
                usUsagePage: 1,
                usUsage: 2,
                dwFlags: RIDEV_REMOVE,
                hwndTarget: std::ptr::null_mut(),
            };
            unsafe {
                RegisterRawInputDevices(&remove, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32)
            };
            self.registered = false;
        }
        if !self.window.is_null() {
            unsafe { DestroyWindow(self.window) };
            self.window = std::ptr::null_mut();
        }
        if let Some(pointer) = self.userdata.take() {
            unsafe { drop(Rc::from_raw(pointer as *const RefCell<Inner>)) };
        }
        if !self.class_name.is_empty() {
            unsafe { UnregisterClassW(self.class_name.as_ptr(), self.instance) };
            self.class_name.clear();
        }
    }

    #[cfg(test)]
    pub(crate) fn synthetic(
        device: usize,
        get_raw: Box<dyn FnMut(HRAWINPUT, u32, *mut c_void, *mut u32, u32) -> u32>,
        def_proc: Box<dyn FnMut(HWND, u32, WPARAM, LPARAM) -> LRESULT>,
        button_events: Option<ButtonEventFn>,
    ) -> Self {
        let inner = Rc::new(RefCell::new(Inner {
            device,
            received: 0,
            removed: false,
            read_errors: 0,
            message_time: 0,
            button_events,
            get_raw,
            def_proc,
        }));
        Self {
            inner,
            window: std::ptr::null_mut(),
            instance: std::ptr::null_mut(),
            class_name: Vec::new(),
            registered: false,
            userdata: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn handle_message(
        &mut self,
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        self.inner
            .borrow_mut()
            .handle_message(hwnd, message, wparam, lparam)
    }

    #[cfg(test)]
    pub(crate) fn set_message_time(&mut self, message_ms: u32) {
        self.inner.borrow_mut().message_time = message_ms;
    }

    #[cfg(test)]
    pub(crate) fn synthetic_button_event(&mut self, message_ms: u32, flags: Option<u16>) {
        let mut inner = self.inner.borrow_mut();
        inner.message_time = message_ms;
        if let Some(callback) = inner.button_events.as_mut() {
            callback(message_ms, flags);
        }
    }
}

impl Drop for RawMouseWindow {
    fn drop(&mut self) {
        self.close();
    }
}

// ---------------------------------------------------------------------------
// Aggregation
// ---------------------------------------------------------------------------

/// Aggregate counter windows; active rates are only kept for whole >= 1 s
/// intervals that observed at least one report.
#[derive(Debug, Clone, Default)]
pub struct RateSummary {
    covered: f64,
    reports: u64,
    drops: u64,
    interruptions: u64,
    time: f64,
    count: u64,
    active_rates: Vec<f64>,
}

impl RateSummary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn covered(&self) -> f64 {
        self.covered
    }

    pub fn reports(&self) -> u64 {
        self.reports
    }

    pub fn interruptions(&self) -> u64 {
        self.interruptions
    }

    pub fn add(&mut self, elapsed: f64, count: u64, drops: u64) {
        // Multiple input batches may share a timestamp. Preserve all events and
        // advance coverage only when the clock advances.
        if elapsed < 0.0 {
            return;
        }
        self.covered += elapsed;
        self.reports += count;
        self.drops += drops;
        self.time += elapsed;
        self.count += count;
        if self.time >= 1.0 {
            if self.count != 0 {
                self.active_rates.push(self.count as f64 / self.time);
            }
            self.clear_interval();
        }
    }

    pub fn interrupt(&mut self) {
        self.interruptions += 1;
        self.clear_interval();
    }

    fn clear_interval(&mut self) {
        self.time = 0.0;
        self.count = 0;
    }

    fn active_percentile(active: &[f64], fraction: f64) -> Option<f64> {
        if active.is_empty() {
            return None;
        }
        let index = (fraction * active.len() as f64).ceil() as usize;
        let index = index.saturating_sub(1).min(active.len() - 1);
        Some(round_to(active[index], 100.0))
    }

    pub fn report(&self, source: &str, duration: f64) -> Value {
        let mut active = self.active_rates.clone();
        active.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
        let parser_rejections = if source == "board" {
            Value::from(self.drops)
        } else {
            Value::Null
        };
        let p50 = Self::active_percentile(&active, 0.50)
            .map(Value::from)
            .unwrap_or(Value::Null);
        let p95 = Self::active_percentile(&active, 0.95)
            .map(Value::from)
            .unwrap_or(Value::Null);
        json!({
            "schema": SCHEMA,
            "source": source,
            "duration_s": round_to(duration, 1000.0),
            "observed_s": round_to(self.covered, 1000.0),
            "reports": self.reports,
            "parser_rejections": parser_rejections,
            "interruptions": self.interruptions,
            "active_windows": active.len(),
            "active_p50_per_s": p50,
            "active_p95_per_s": p95,
        })
    }
}

// ---------------------------------------------------------------------------
// Measurement loops (injectable clock/window/link for tests)
// ---------------------------------------------------------------------------

/// Monotonic clock and sleeper used by the measurement loops.
pub(crate) trait BenchClock {
    fn monotonic(&self) -> f64;
    fn sleep(&mut self, seconds: f64);
}

pub(crate) struct RealClock {
    start: Instant,
}

impl RealClock {
    pub(crate) fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl BenchClock for RealClock {
    fn monotonic(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn sleep(&mut self, seconds: f64) {
        if seconds > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(seconds));
        }
    }
}

pub(crate) trait DirectWindow {
    fn poll(&mut self, timeout: f64) -> Result<u64, String>;
    fn removed(&self) -> bool;
    fn read_errors(&self) -> u64;
    fn close(&mut self);
}

impl DirectWindow for RawMouseWindow {
    fn poll(&mut self, timeout: f64) -> Result<u64, String> {
        RawMouseWindow::poll(self, timeout)
    }

    fn removed(&self) -> bool {
        RawMouseWindow::removed(self)
    }

    fn read_errors(&self) -> u64 {
        RawMouseWindow::read_errors(self)
    }

    fn close(&mut self) {
        RawMouseWindow::close(self)
    }
}

/// Direct Windows report counting: count every selected Raw Input header for
/// the requested duration (capped poll slices) and compute coverage/rates.
pub(crate) fn measure_direct_with(
    window: &mut dyn DirectWindow,
    seconds: f64,
    clock: &mut dyn BenchClock,
) -> Result<(Value, bool), String> {
    let outcome = (|| -> Result<(Value, bool), String> {
        let mut rates = RateSummary::new();
        // Windows CPython 3.12 monotonic() can be coarser than USB report
        // intervals; the direct path uses a high-resolution clock.
        let started = clock.monotonic();
        let mut previous = started;
        while previous - started < seconds && !window.removed() {
            let received = window.poll(seconds - (previous - started))?;
            let now = clock.monotonic();
            if now - previous <= 1.0 {
                rates.add(now - previous, received, 0);
            } else {
                rates.interrupt();
            }
            previous = now;
        }
        rates.interruptions += window.read_errors() + u64::from(window.removed());
        if window.removed() {
            eprintln!("The selected mouse disconnected during measurement.");
        }
        let duration = previous - started;
        let complete = rates.covered >= duration * 0.9;
        if !complete && !window.removed() {
            eprintln!("Direct Windows measurement has incomplete time coverage.");
        }
        Ok((
            rates.report("direct", duration),
            complete && !window.removed(),
        ))
    })();
    window.close();
    outcome
}

fn measure_direct(
    cfg: &Config,
    seconds: f64,
    device: Option<i32>,
) -> Result<(Value, bool), String> {
    let devices = direct_mice(Some(cfg))?;
    let mouse = select_direct_mouse(&devices, device)?.clone();
    let mut window = RawMouseWindow::new(&mouse, None)?;
    let mut clock = RealClock::new();
    measure_direct_with(&mut window, seconds, &mut clock)
}

/// Board benchmark: passive status requests only; any armed/busy reply ends
/// the run without success and without touching the board's policy.
pub(crate) fn measure_board_with(
    link: &mut dyn BoardLink,
    seconds: f64,
    clock: &mut dyn BenchClock,
) -> Result<(Value, bool), String> {
    if !link.connect() {
        let message = board_connect_issue(&link.list_interfaces()).to_string();
        link.close();
        return Err(message);
    }
    let outcome = (|| -> Result<(Value, bool), String> {
        let handshake = link.handshake();
        if handshake.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(board_handshake_issue(&handshake).to_string());
        }
        let mut conditions = diagnostics::report_conditions(
            Some("usb-host"),
            handshake.get("firmware").and_then(Value::as_i64),
            handshake.get("proto").and_then(Value::as_i64),
            None,
            None,
        );
        let mut rates = RateSummary::new();
        let started = clock.monotonic();
        let mut now = started;
        let mut next_request = started;
        let mut previous: Option<(f64, u16, u16)> = None;
        while now - started < seconds {
            let stats = link.poll_stats(now >= next_request);
            if now >= next_request {
                next_request = now + 0.25;
            }
            if let Some(stats) = stats {
                if !conditions.contains_key("firmware") || !conditions.contains_key("protocol") {
                    let reported = diagnostics::report_conditions(
                        None,
                        stats.get("firmware").and_then(Value::as_i64),
                        stats.get("proto").and_then(Value::as_i64),
                        None,
                        None,
                    );
                    for (field, value) in reported.iter() {
                        conditions
                            .entry(field.clone())
                            .or_insert_with(|| value.clone());
                    }
                }
                let trigger = stats
                    .get("trigger_on")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let state = stats.get("state").and_then(Value::as_i64).unwrap_or(0);
                if trigger || state != 0 {
                    eprintln!("Measurement stopped because the board is armed or busy.");
                    let mut report = rates.report("board", now - started);
                    if let Some(object) = report.as_object_mut() {
                        object.insert("conditions".to_string(), Value::Object(conditions.clone()));
                    }
                    return Ok((report, false));
                }
                if let Some((at, reports, drops)) = previous {
                    let elapsed = now - at;
                    let count = (stats.get("reports").and_then(Value::as_u64).unwrap_or(0) as u16)
                        .wrapping_sub(reports);
                    let rejected = (stats.get("dropped").and_then(Value::as_u64).unwrap_or(0)
                        as u16)
                        .wrapping_sub(drops);
                    if elapsed > 0.0
                        && elapsed <= 1.0
                        && u64::from(rejected) <= u64::from(count)
                        && f64::from(count) <= MAX_MOUSE_REPORTS_PER_SECOND * elapsed
                    {
                        rates.add(elapsed, u64::from(count), u64::from(rejected));
                    } else {
                        rates.interrupt();
                    }
                }
                previous = Some((
                    now,
                    stats.get("reports").and_then(Value::as_u64).unwrap_or(0) as u16,
                    stats.get("dropped").and_then(Value::as_u64).unwrap_or(0) as u16,
                ));
            }
            clock.sleep(0.01);
            now = clock.monotonic();
        }
        if rates.covered == 0.0 {
            eprintln!("The board returned too few status replies to measure the mouse.");
        } else if rates.covered < (now - started) * 0.9 - 0.6 {
            eprintln!("USB Host measurement has incomplete time coverage.");
        }
        rates.interruptions += link.stats_timeout_count() as u64;
        let duration = now - started;
        let complete = rates.covered > 0.0 && rates.covered >= duration * 0.9 - 0.6;
        let mut report = rates.report("board", duration);
        if let Some(object) = report.as_object_mut() {
            object.insert("conditions".to_string(), Value::Object(conditions));
        }
        Ok((report, complete))
    })();
    link.close();
    outcome
}

fn measure_board(cfg: &Config, seconds: f64) -> Result<(Value, bool), String> {
    let mut link = crate::hidlink::RawHidLink::new(cfg);
    let mut clock = RealClock::new();
    measure_board_with(&mut link, seconds, &mut clock)
}

// ---------------------------------------------------------------------------
// Report persistence, validation and comparison
// ---------------------------------------------------------------------------

fn replace_file(path: &Path, payload: &[u8]) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let unique = format!(
        ".{}-{}-{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("mouse-bench"),
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.as_nanos())
            .unwrap_or(0)
    );
    let temporary = parent.join(unique);
    std::fs::write(&temporary, payload).map_err(|error| error.to_string())?;
    match std::fs::rename(&temporary, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error.to_string())
        }
    }
}

/// Save a report into \`<dir>/mouse-{source}-{timestamp}.json\`.
pub fn save_report_to(directory: &Path, report: &Value) -> Result<PathBuf, String> {
    let folder = directory.join("mouse-bench");
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let source = report
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let now = chrono::Local::now();
    let path = folder.join(format!(
        "mouse-{source}-{}.json",
        now.format("%Y%m%d-%H%M%S-%6f")
    ));
    let mut payload = serde_json::to_string_pretty(report).map_err(|error| error.to_string())?;
    payload.push('\n');
    replace_file(&path, payload.as_bytes())?;
    Ok(path)
}

/// Save a report under the user's local reports folder.
pub fn save_report(report: &Value) -> Result<PathBuf, String> {
    save_report_to(&diagnostics::report_folder(), report)
}

fn is_json_int(value: &Value) -> bool {
    matches!(value, Value::Number(number) if number.is_i64() || number.is_u64())
}

fn json_number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

/// Read and validate one \`pupue.mouse-bench/1\` report for the given source.
pub fn read_report(path: &Path, source: &str) -> Result<Value, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut raw = Vec::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|error| error.to_string())?;
    if raw.len() > MAX_BYTES {
        return Err("Mouse bench report exceeds 8 KiB.".to_string());
    }
    let mut report: Value = serde_json::from_slice(&raw).map_err(|error| error.to_string())?;
    let Some(object) = report.as_object() else {
        return Err(format!("Expected a Pupue {source} mouse bench report."));
    };
    if object.get("schema").and_then(Value::as_str) != Some(SCHEMA)
        || object.get("source").and_then(Value::as_str) != Some(source)
    {
        return Err(format!("Expected a Pupue {source} mouse bench report."));
    }
    for name in [
        "duration_s",
        "observed_s",
        "reports",
        "active_windows",
        "interruptions",
    ] {
        let Some(value) = object.get(name) else {
            return Err(format!("Invalid mouse bench value for {name}."));
        };
        let Some(number) = json_number(value) else {
            return Err(format!("Invalid mouse bench value for {name}."));
        };
        if !(0.0..=100_000_000.0).contains(&number) {
            return Err(format!("Invalid mouse bench value for {name}."));
        }
    }
    for name in ["reports", "active_windows", "interruptions"] {
        if !object.get(name).is_some_and(is_json_int) {
            return Err(format!("Invalid mouse bench count for {name}."));
        }
    }
    let observed = json_number(&object["observed_s"]).unwrap_or(0.0);
    let duration = json_number(&object["duration_s"]).unwrap_or(0.0);
    if !(observed <= duration && duration <= MAX_SECONDS + 1.0) {
        return Err("Invalid measurement coverage in the mouse bench report.".to_string());
    }
    for name in ["active_p50_per_s", "active_p95_per_s", "parser_rejections"] {
        let Some(value) = object.get(name) else {
            return Err(format!("Invalid mouse bench value for {name}."));
        };
        if !value.is_null() {
            let Some(number) = json_number(value) else {
                return Err(format!("Invalid mouse bench value for {name}."));
            };
            if !(0.0..=100_000_000.0).contains(&number) {
                return Err(format!("Invalid mouse bench value for {name}."));
            }
        }
    }
    let reports_count = object["reports"].as_u64().unwrap_or(0);
    let rejections = &object["parser_rejections"];
    if source == "board" {
        if !is_json_int(rejections) || rejections.as_u64().unwrap_or(u64::MAX) > reports_count {
            return Err("Invalid board parser rejection count.".to_string());
        }
    }
    if source == "direct" && !rejections.is_null() {
        return Err(
            "Direct Windows observations do not measure USB parser rejections.".to_string(),
        );
    }
    let active_windows = object["active_windows"].as_u64().unwrap_or(0);
    let p50 = &object["active_p50_per_s"];
    let p95 = &object["active_p95_per_s"];
    if active_windows > 0 {
        let valid_distribution = match (json_number(p50), json_number(p95)) {
            (Some(low), Some(high)) => low > 0.0 && low <= high,
            _ => false,
        };
        if !valid_distribution {
            return Err("Invalid distribution in the mouse bench report.".to_string());
        }
    } else if !p50.is_null() || !p95.is_null() {
        return Err("Mouse bench report has rates without active windows.".to_string());
    }
    let conditions = diagnostics::normalize_conditions(object.get("conditions"));
    let expected_topology = if source == "direct" {
        "usb-direct"
    } else {
        "usb-host"
    };
    if let Some(topology) = conditions.get("topology").and_then(Value::as_str) {
        if topology != expected_topology {
            return Err("Mouse bench connection mode disagrees with the source.".to_string());
        }
    }
    if let Some(complete) = object.get("complete") {
        if !complete.is_boolean() {
            return Err("Mouse bench completion must be a boolean.".to_string());
        }
    }
    if let Some(requested) = object.get("requested_duration_s") {
        match json_number(requested) {
            Some(value) if (1.0..=MAX_SECONDS).contains(&value) => {}
            _ => return Err("Mouse bench requested duration is invalid.".to_string()),
        }
    }
    if let Some(map) = report.as_object_mut() {
        map.insert("conditions".to_string(), Value::Object(conditions));
    }
    Ok(report)
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}

/// Build the \`compare_mouse_bench\` rows. The two reports are validated and
/// must be in the documented order: direct Windows report first, board second.
pub fn compare_mouse_bench_rows(direct_path: &Path, board_path: &Path) -> Result<Vec<Row>, String> {
    let direct = read_report(direct_path, "direct")?;
    let board = read_report(board_path, "board")?;
    let mut rows: Vec<Row> = vec![(
        "Measures".to_string(),
        "Windows Raw Input events / USB Host input reports; rates are observed at different layers."
            .to_string(),
        None,
    )];
    for (label, key) in [
        ("Duration (s)", "duration_s"),
        ("Measured (s)", "observed_s"),
        ("Reports", "reports"),
        ("Active windows", "active_windows"),
        ("Interruptions", "interruptions"),
        ("Active p50 / s", "active_p50_per_s"),
        ("Active p95 / s", "active_p95_per_s"),
    ] {
        let values: Vec<String> = [&direct, &board]
            .iter()
            .map(|report| match report.get(key).and_then(Value::as_f64) {
                Some(value) => fmt_g(value),
                None => "unavailable".to_string(),
            })
            .collect();
        rows.push((label.to_string(), values.join(" / "), None));
    }
    rows.push((
        "Parser rejections".to_string(),
        format!(
            "Windows not measured / board {}",
            board["parser_rejections"].as_u64().unwrap_or(0)
        ),
        None,
    ));
    let empty = Map::new();
    let direct_conditions = direct
        .get("conditions")
        .and_then(Value::as_object)
        .unwrap_or(&empty)
        .clone();
    let board_conditions = board
        .get("conditions")
        .and_then(Value::as_object)
        .unwrap_or(&empty)
        .clone();
    let rates = [
        direct_conditions.get("configured_polling_hz"),
        board_conditions.get("configured_polling_hz"),
    ];
    if rates.iter().any(|value| value.is_some()) {
        let values: Vec<String> = rates
            .iter()
            .map(|value| match value.and_then(Value::as_i64) {
                Some(hz) => format!("{hz} Hz"),
                None => "unrecorded".to_string(),
            })
            .collect();
        rows.push(("Configured rates".to_string(), values.join(" / "), None));
    }
    for (label, key) in [("Board firmware", "firmware"), ("USB protocol", "protocol")] {
        if let Some(value) = board_conditions.get(key) {
            rows.push((label.to_string(), value_text(value), None));
        }
    }
    rows.extend(diagnostics::condition_warnings(
        &direct_conditions,
        &board_conditions,
        false,
    ));
    let early_or_gapped = [&direct, &board].iter().any(|report| {
        report.get("complete").and_then(Value::as_bool) == Some(false)
            || report
                .get("interruptions")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                != 0
            || report
                .get("observed_s")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                < report
                    .get("duration_s")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
                    * 0.9
    });
    if early_or_gapped {
        rows.push((
            "Coverage".to_string(),
            "At least one recording ended early or has gaps or interruptions.".to_string(),
            Some("warn"),
        ));
    }
    let requested: Vec<Option<f64>> = [&direct, &board]
        .iter()
        .map(|report| report.get("requested_duration_s").and_then(Value::as_f64))
        .collect();
    if let (Some(left), Some(right)) = (requested[0], requested[1]) {
        if left != right {
            rows.push((
                "Run duration".to_string(),
                "The requested durations differ.".to_string(),
                Some("warn"),
            ));
        }
    }
    let minimum_windows = [&direct, &board]
        .iter()
        .map(|report| {
            report
                .get("active_windows")
                .and_then(Value::as_u64)
                .unwrap_or(0)
        })
        .min()
        .unwrap_or(0);
    if minimum_windows < 5 {
        rows.push((
            "Sample".to_string(),
            "Few active windows. Repeat with physical movement on both connections.".to_string(),
            Some("warn"),
        ));
    }
    Ok(rows)
}

/// \`--compare-mouse-bench DIRECT BOARD\` command entry point.
pub fn compare_mouse_bench(direct_path: &Path, board_path: &Path) -> i32 {
    match compare_mouse_bench_rows(direct_path, board_path) {
        Ok(rows) => {
            print_rows(&rows);
            0
        }
        Err(error) => {
            eprintln!("Mouse bench comparison unavailable. {error}");
            2
        }
    }
}

/// Compatibility alias for the Python \`run_mouse_bench_comparison\` name.
pub fn run_mouse_bench_comparison(direct_path: &Path, board_path: &Path) -> i32 {
    compare_mouse_bench(direct_path, board_path)
}

fn summary_rows(report: &Value) -> Vec<Row> {
    vec![
        (
            "Reports".to_string(),
            report["reports"].as_u64().unwrap_or(0).to_string(),
            None,
        ),
        (
            "Measured time".to_string(),
            format!(
                "{:.1} / {:.1} s",
                report["observed_s"].as_f64().unwrap_or(0.0),
                report["duration_s"].as_f64().unwrap_or(0.0)
            ),
            None,
        ),
        (
            "Active windows".to_string(),
            report["active_windows"].as_u64().unwrap_or(0).to_string(),
            None,
        ),
        (
            "Interruptions".to_string(),
            report["interruptions"].as_u64().unwrap_or(0).to_string(),
            None,
        ),
    ]
}

/// \`--mouse-bench direct|board\`: measure aggregate report rates and save a
/// local JSON report containing aggregates only.
pub fn run_mouse_bench(
    cfg: &Config,
    source: &str,
    seconds: f64,
    device: Option<i32>,
    configured_polling_hz: Option<u32>,
) -> i32 {
    let outcome = (|| -> Result<i32, String> {
        if !seconds.is_finite() || !(1.0..=MAX_SECONDS).contains(&seconds) {
            return Err(format!(
                "Set a mouse bench duration between 1 and {} seconds.",
                MAX_SECONDS as i64
            ));
        }
        if source != "direct" && source != "board" {
            return Err("Choose direct or board mouse measurement.".to_string());
        }
        if device.is_some() && source != "direct" {
            return Err(
                "A device number applies only to direct Windows mouse measurement.".to_string(),
            );
        }
        let topology = if source == "direct" {
            "usb-direct"
        } else {
            "usb-host"
        };
        let conditions = diagnostics::report_conditions(
            Some(topology),
            None,
            None,
            configured_polling_hz.map(i64::from),
            None,
        );
        if configured_polling_hz.is_some() && !conditions.contains_key("configured_polling_hz") {
            return Err(
                "Set the configured mouse polling rate between 1 and 10000 Hz.".to_string(),
            );
        }
        println!(
            "Measuring {source} mouse reports for {} seconds. Use the same movement in each measurement.",
            fmt_g(seconds)
        );
        let (mut report, complete) = if source == "direct" {
            measure_direct(cfg, seconds, device)?
        } else {
            measure_board(cfg, seconds)?
        };
        let mut merged = conditions;
        if let Some(existing) = report.get("conditions").and_then(Value::as_object) {
            for (key, value) in existing.iter() {
                merged.insert(key.clone(), value.clone());
            }
        }
        if let Some(object) = report.as_object_mut() {
            object.insert("conditions".to_string(), Value::Object(merged.clone()));
            object.insert("complete".to_string(), Value::Bool(complete));
            object.insert("requested_duration_s".to_string(), json!(seconds));
        }
        let path = save_report(&report)?;
        let mut rows = summary_rows(&report);
        rows.extend(diagnostics::condition_rows(&merged));
        rows.push(("Local report".to_string(), path.display().to_string(), None));
        print_rows(&rows);
        Ok(if complete { 0 } else { 2 })
    })();
    match outcome {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Mouse measurement unavailable. {error}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;
    use std::collections::VecDeque;

    struct FakeWindow {
        polls: VecDeque<Result<u64, String>>,
        removed: bool,
        errors: u64,
        closed: bool,
    }

    impl DirectWindow for FakeWindow {
        fn poll(&mut self, _timeout: f64) -> Result<u64, String> {
            self.polls.pop_front().unwrap_or(Ok(0))
        }
        fn removed(&self) -> bool {
            self.removed
        }
        fn read_errors(&self) -> u64 {
            self.errors
        }
        fn close(&mut self) {
            self.closed = true;
        }
    }

    struct ScriptClock {
        values: VecDeque<f64>,
        last: f64,
    }

    impl ScriptClock {
        fn new(values: Vec<f64>) -> Self {
            let last = *values.last().unwrap_or(&0.0);
            Self {
                values: values.into(),
                last,
            }
        }
    }

    impl BenchClock for ScriptClock {
        fn monotonic(&self) -> f64 {
            self.last
        }
        fn sleep(&mut self, _seconds: f64) {}
    }

    struct ScriptClockMut {
        values: VecDeque<f64>,
        last: f64,
    }

    impl ScriptClockMut {
        fn new(values: Vec<f64>) -> Self {
            let last = *values.last().unwrap_or(&0.0);
            Self {
                values: values.into(),
                last,
            }
        }
    }

    impl BenchClock for ScriptClockMut {
        fn monotonic(&self) -> f64 {
            self.last
        }
        fn sleep(&mut self, _seconds: f64) {}
    }

    // A clock whose monotonic() advances through a script; the first read is
    // the start time, then each loop iteration and sleep consume one value.
    struct TickingClock {
        values: RefCell<VecDeque<f64>>,
    }

    impl TickingClock {
        fn new(values: Vec<f64>) -> Self {
            Self {
                values: RefCell::new(values.into()),
            }
        }
    }

    impl BenchClock for TickingClock {
        fn monotonic(&self) -> f64 {
            // Each read advances to the next scripted timestamp. This matches
            // the direct loop, which polls the clock after every window poll.
            self.values.borrow_mut().pop_front().unwrap_or(0.0)
        }
        fn sleep(&mut self, _seconds: f64) {}
    }

    /// Clock for measure_board_with: the first monotonic() is the start, then
    /// each call after a sleep consumes the next scripted value.
    struct BoardClock {
        values: VecDeque<f64>,
        index: usize,
    }

    impl BoardClock {
        fn new(values: Vec<f64>) -> Self {
            Self {
                values: values.into(),
                index: 0,
            }
        }
    }

    impl BenchClock for BoardClock {
        fn monotonic(&self) -> f64 {
            if self.index < self.values.len() {
                self.values[self.index]
            } else {
                *self.values.back().unwrap_or(&0.0)
            }
        }
        fn sleep(&mut self, _seconds: f64) {
            self.index += 1;
        }
    }

    #[test]
    fn rate_summary_preserves_bursts_and_active_percentiles() {
        let mut burst = RateSummary::new();
        burst.add(0.0, 3, 0);
        burst.add(0.016, 2, 0);
        assert_eq!((burst.reports(), burst.covered()), (5, 0.016));
        burst.add(0.984, 995, 0);
        let report = burst.report("direct", 1.0);
        assert_eq!(report["active_p50_per_s"], 1000.0);
        assert_eq!(report["active_windows"], 1);
        assert_eq!(report["parser_rejections"], Value::Null);

        let mut direct = RateSummary::new();
        let mut board = RateSummary::new();
        for _ in 0..5 {
            direct.add(0.5, 400, 0);
            direct.add(0.5, 450, 0);
            board.add(0.5, 200, 1);
            board.add(0.5, 220, 1);
        }
        direct.add(1.0, 0, 0);
        board.interrupt();
        let result = direct.report("direct", 6.0);
        assert_eq!(result["active_p50_per_s"], 850.0);
        assert_eq!(result["parser_rejections"], Value::Null);
        assert_eq!(result["active_windows"], 5);
        let board_report = board.report("board", 6.0);
        assert_eq!(board_report["active_p95_per_s"], 420.0);
        assert_eq!(board_report["parser_rejections"], 10);
        assert_eq!(board_report["interruptions"], 1);
    }

    #[test]
    fn direct_measurement_retains_a_high_rate_burst_in_one_clock_tick() {
        let mut window = FakeWindow {
            polls: vec![Ok(3), Ok(2), Ok(995)].into(),
            removed: false,
            errors: 0,
            closed: false,
        };
        let mut clock = TickingClock::new(vec![1.0, 1.0, 1.016, 2.0]);
        let (measurement, complete) = measure_direct_with(&mut window, 1.0, &mut clock).unwrap();
        assert_eq!(
            (
                measurement["reports"].as_u64(),
                measurement["observed_s"].as_f64(),
                measurement["interruptions"].as_u64(),
            ),
            (Some(1000), Some(1.0), Some(0))
        );
        assert!(complete);
        assert!(
            window.closed,
            "passive window is closed at the end of the run"
        );
    }

    #[test]
    fn direct_measurement_counts_removal_and_read_errors_as_interruptions() {
        let mut window = FakeWindow {
            polls: vec![Ok(4)].into(),
            removed: true,
            errors: 2,
            closed: false,
        };
        let mut clock = TickingClock::new(vec![0.0, 0.5]);
        let (measurement, complete) = measure_direct_with(&mut window, 1.0, &mut clock).unwrap();
        assert!(!complete);
        assert_eq!(measurement["interruptions"], 3);
        assert_eq!(
            measurement["reports"], 0,
            "an already-removed window is never polled"
        );
        assert!(window.closed);
    }

    #[test]
    fn enumeration_rules_exclude_bridges_and_configured_identity() {
        let paths: Vec<(usize, String)> = vec![
            (1, r"\\?\HID#VID_1038&PID_1820#bridge".to_string()),
            (2, r"\\?\HID#VID_2341&PID_8036#stock".to_string()),
            (3, r"\\?\HID#VID_2A03&PID_8036#stock".to_string()),
            (4, r"\\?\HID#VID_3333&PID_4444#configured".to_string()),
            (5, r"\\?\HID#VID_5555&PID_6666#mouse".to_string()),
            (6, r"\\?\HID#SYNTHETIC#mouse".to_string()),
            (7, r"USB\VID_7777&PID_8888#not-hid".to_string()),
        ];
        let mut cfg = Config::from_defaults("test-enum.json");
        cfg.set("hid_vid", json!("0x3333"));
        cfg.set("hid_pid", json!("0x4444"));
        let mut name = |_: u16, _: u16| "USB mouse".to_string();
        let devices = collect_direct_mice(&paths, Some(&cfg), &mut name);
        assert_eq!(
            devices,
            vec![DirectMouse {
                handle: 5,
                name: "USB mouse".to_string()
            }]
        );
        let default_devices = collect_direct_mice(&paths, None, &mut name);
        assert_eq!(
            default_devices
                .iter()
                .map(|item| item.handle)
                .collect::<Vec<_>>(),
            vec![4, 5]
        );
        assert_eq!(usb_ids_from_path(&paths[0].1), Some((0x1038, 0x1820)));
        assert_eq!(usb_ids_from_path(&paths[5].1), None);
        assert_eq!(
            usb_ids_from_path(r"\\?\HID#VID_1038&PID_18200#not-matched"),
            None
        );
        assert_eq!(
            usb_ids_from_path(r"\\?\HID#VID_1038&PID_1820&MI_00&Col01#1"),
            Some((0x1038, 0x1820))
        );
    }

    #[test]
    fn selection_requires_a_choice_when_several_mice_exist() {
        let one = vec![DirectMouse {
            handle: 1,
            name: "A".into(),
        }];
        assert_eq!(select_direct_mouse(&one, None).unwrap().handle, 1);
        assert!(select_direct_mouse(&[], None)
            .unwrap_err()
            .contains("no eligible"));
        let two = vec![
            DirectMouse {
                handle: 1,
                name: "A".into(),
            },
            DirectMouse {
                handle: 2,
                name: "B".into(),
            },
        ];
        let message = select_direct_mouse(&two, None).unwrap_err();
        assert!(message.contains("More than one USB mouse was found"));
        assert_eq!(select_direct_mouse(&two, Some(2)).unwrap().handle, 2);
        assert!(select_direct_mouse(&two, Some(0)).is_err());
        assert!(select_direct_mouse(&two, Some(3)).is_err());
    }

    fn synthetic_window(
        device: usize,
        header_device: Rc<Cell<usize>>,
        command_log: Rc<RefCell<Vec<u32>>>,
        def_calls: Rc<Cell<u32>>,
        fail_headers: Rc<Cell<bool>>,
        events: Rc<RefCell<Vec<(u32, Option<u16>)>>>,
        with_events: bool,
        flags_value: u16,
    ) -> RawMouseWindow {
        let get_raw = Box::new(
            move |_hraw: HRAWINPUT,
                  command: u32,
                  data: *mut c_void,
                  size: *mut u32,
                  header_size: u32|
                  -> u32 {
                command_log.borrow_mut().push(command);
                if command == RID_HEADER {
                    if fail_headers.get() {
                        return RAW_FAILURE;
                    }
                    let header = RAWINPUTHEADER {
                        dwType: 0,
                        dwSize: 0,
                        hDevice: header_device.get() as *mut c_void,
                        wParam: 0,
                    };
                    unsafe { (data as *mut RAWINPUTHEADER).write(header) };
                    header_size
                } else if command == RID_INPUT {
                    let length = unsafe { *size };
                    let bytes =
                        unsafe { std::slice::from_raw_parts_mut(data as *mut u8, length as usize) };
                    for byte in bytes.iter_mut() {
                        *byte = 0xA7;
                    }
                    let offset = header_size as usize + 4;
                    let raw = flags_value.to_le_bytes();
                    bytes[offset..offset + 2].copy_from_slice(&raw);
                    length
                } else {
                    RAW_FAILURE
                }
            },
        );
        let def_proc = Box::new(move |_: HWND, _: u32, _: WPARAM, _: LPARAM| -> LRESULT {
            def_calls.set(def_calls.get() + 1);
            0
        });
        let button_events = if with_events {
            Some(Box::new(move |message_ms: u32, flags: Option<u16>| {
                events.borrow_mut().push((message_ms, flags));
            }) as ButtonEventFn)
        } else {
            None
        };
        RawMouseWindow::synthetic(device, get_raw, def_proc, button_events)
    }

    #[test]
    fn raw_input_counts_only_the_selected_device_and_reports_removal() {
        let header_device = Rc::new(Cell::new(12usize));
        let commands = Rc::new(RefCell::new(Vec::new()));
        let def_calls = Rc::new(Cell::new(0u32));
        let fail = Rc::new(Cell::new(false));
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut window = synthetic_window(
            33,
            Rc::clone(&header_device),
            Rc::clone(&commands),
            Rc::clone(&def_calls),
            Rc::clone(&fail),
            Rc::clone(&events),
            false,
            0,
        );
        window.handle_message(11 as HWND, WM_INPUT, 1, 21);
        assert_eq!(window.received(), 0);
        header_device.set(33);
        window.handle_message(11 as HWND, WM_INPUT, 1, 21);
        assert_eq!(window.received(), 1);
        assert_eq!(*commands.borrow(), vec![RID_HEADER, RID_HEADER]);
        fail.set(true);
        window.handle_message(11 as HWND, WM_INPUT, 1, 21);
        assert_eq!(window.read_errors(), 1);
        assert_eq!(
            window.received(),
            1,
            "failed header reads are not counted as reports"
        );
        window.handle_message(11 as HWND, WM_INPUT_DEVICE_CHANGE, 2, 12);
        assert!(
            !window.removed(),
            "a different mouse can disconnect without interrupting"
        );
        window.handle_message(11 as HWND, WM_INPUT_DEVICE_CHANGE, 2, 33);
        assert!(window.removed());
        assert_eq!(
            def_calls.get(),
            5,
            "every message still reaches DefWindowProc"
        );
        assert!(events.borrow().is_empty());
    }

    #[test]
    fn raw_input_reads_button_flags_only_for_the_selected_device() {
        let header_device = Rc::new(Cell::new(12usize));
        let commands = Rc::new(RefCell::new(Vec::new()));
        let def_calls = Rc::new(Cell::new(0u32));
        let fail = Rc::new(Cell::new(false));
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut window = synthetic_window(
            33,
            Rc::clone(&header_device),
            Rc::clone(&commands),
            Rc::clone(&def_calls),
            Rc::clone(&fail),
            Rc::clone(&events),
            true,
            0x0810,
        );
        window.set_message_time(4100);
        window.handle_message(11 as HWND, WM_INPUT, 1, 21);
        assert_eq!(*commands.borrow(), vec![RID_HEADER]);
        assert!(events.borrow().is_empty());
        header_device.set(33);
        window.handle_message(11 as HWND, WM_INPUT, 1, 21);
        assert_eq!(*commands.borrow(), vec![RID_HEADER, RID_HEADER, RID_INPUT]);
        assert_eq!(&*events.borrow(), &vec![(4100u32, Some(0x10u16))]);
        assert_eq!(window.read_errors(), 0);
    }

    struct FakeBoardLink {
        connected: bool,
        handshake: Value,
        replies: VecDeque<Option<Value>>,
        calls: Vec<String>,
        closed: bool,
        timeout_count: usize,
        interfaces: Vec<String>,
    }

    impl BoardLink for FakeBoardLink {
        fn connect(&mut self) -> bool {
            self.calls.push("connect".into());
            self.connected
        }
        fn list_interfaces(&self) -> Vec<String> {
            self.interfaces.clone()
        }
        fn handshake(&mut self) -> Value {
            self.calls.push("handshake".into());
            self.handshake.clone()
        }
        fn poll_stats(&mut self, _request: bool) -> Option<Value> {
            self.calls.push("poll_stats".into());
            self.replies.pop_front().flatten()
        }
        fn stats_timeout_count(&self) -> usize {
            self.timeout_count
        }
        fn close(&mut self) {
            self.calls.push("close".into());
            self.closed = true;
        }
    }

    #[test]
    fn board_measurement_wraps_counters_and_stops_on_an_armed_board() {
        let ready = json!({"reports": 65530, "dropped": 65535, "state": 0, "trigger_on": false});
        let mut link = FakeBoardLink {
            connected: true,
            handshake: json!({"ok": true}),
            replies: vec![
                Some(ready.clone()),
                Some(json!({"reports": 4, "dropped": 1, "state": 0, "trigger_on": false})),
                Some(json!({"reports": 4, "dropped": 1, "state": 0, "trigger_on": true})),
            ]
            .into(),
            calls: Vec::new(),
            closed: false,
            timeout_count: 0,
            interfaces: vec![],
        };
        let mut clock = BoardClock::new(vec![10.0, 10.25, 10.5]);
        let (result, complete) = measure_board_with(&mut link, 30.0, &mut clock).unwrap();
        assert!(
            !complete,
            "an armed board ends the measurement without success"
        );
        assert_eq!(result["reports"], 10);
        assert_eq!(result["parser_rejections"], 2);
        assert_eq!(
            link.calls,
            vec![
                "connect",
                "handshake",
                "poll_stats",
                "poll_stats",
                "poll_stats",
                "close"
            ]
        );
        assert!(link.closed);
        assert_eq!(result["conditions"]["topology"], "usb-host");
    }

    #[test]
    fn board_measurement_reports_firmware_and_protocol_from_stats() {
        let ready = json!({"reports": 1, "dropped": 0, "state": 0, "trigger_on": false,
                           "firmware": 7, "proto": 5});
        let mut link = FakeBoardLink {
            connected: true,
            handshake: json!({"ok": true}),
            replies: vec![
                Some(ready.clone()),
                Some(
                    json!({"reports": 101, "dropped": 1, "state": 0, "trigger_on": false,
                            "firmware": 7, "proto": 5}),
                ),
                None,
            ]
            .into(),
            calls: Vec::new(),
            closed: false,
            timeout_count: 0,
            interfaces: vec![],
        };
        let mut clock = BoardClock::new(vec![0.0, 0.25, 1.05]);
        let (result, _complete) = measure_board_with(&mut link, 1.0, &mut clock).unwrap();
        assert_eq!(result["conditions"]["firmware"], 7);
        assert_eq!(result["conditions"]["protocol"], 5);
        assert_eq!(result["reports"], 100);
        assert_eq!(result["parser_rejections"], 1);
    }

    #[test]
    fn board_measurement_connect_and_handshake_failures() {
        let mut link = FakeBoardLink {
            connected: false,
            handshake: json!({"ok": true}),
            replies: VecDeque::new(),
            calls: Vec::new(),
            closed: false,
            timeout_count: 0,
            interfaces: vec![],
        };
        let mut clock = BoardClock::new(vec![0.0]);
        let error = measure_board_with(&mut link, 1.0, &mut clock).unwrap_err();
        assert!(error.contains("was not found"));
        assert!(link.closed);

        let mut link = FakeBoardLink {
            connected: true,
            handshake: json!({"ok": false, "key_match": false}),
            replies: VecDeque::new(),
            calls: Vec::new(),
            closed: false,
            timeout_count: 0,
            interfaces: vec!["x".into()],
        };
        let error = measure_board_with(&mut link, 1.0, &mut clock).unwrap_err();
        assert!(error.contains("key does not match"));
        assert!(link.closed);
    }

    #[test]
    fn saved_reports_have_only_documented_aggregate_fields() {
        let mut rates = RateSummary::new();
        rates.add(0.5, 400, 0);
        rates.add(0.5, 450, 0);
        let report = rates.report("direct", 1.0);
        let keys: HashSet<String> = report.as_object().unwrap().keys().cloned().collect();
        let expected: HashSet<String> = [
            "schema",
            "source",
            "duration_s",
            "observed_s",
            "reports",
            "parser_rejections",
            "interruptions",
            "active_windows",
            "active_p50_per_s",
            "active_p95_per_s",
        ]
        .iter()
        .map(|value| value.to_string())
        .collect();
        assert_eq!(keys, expected);
        let temp = tempfile::tempdir().unwrap();
        let path = save_report_to(temp.path(), &report).unwrap();
        assert_eq!(path.parent().unwrap().file_name().unwrap(), "mouse-bench");
        let payload: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(payload["schema"], SCHEMA);
        assert_eq!(payload["source"], "direct");
        assert_eq!(payload["active_p50_per_s"], 850.0);
    }

    fn make_pair(temp: &Path) -> (PathBuf, PathBuf) {
        let mut direct = RateSummary::new();
        let mut board = RateSummary::new();
        for _ in 0..5 {
            direct.add(0.5, 400, 0);
            direct.add(0.5, 450, 0);
            board.add(0.5, 200, 1);
            board.add(0.5, 220, 1);
        }
        let mut board_report = board.report("board", 6.0);
        board_report["conditions"] = json!({"topology": "usb-host", "firmware": 7, "protocol": 5});
        board_report["requested_duration_s"] = json!(6.0);
        let mut direct_report = direct.report("direct", 6.0);
        direct_report["requested_duration_s"] = json!(6.0);
        let direct_path = save_report_to(temp, &direct_report).unwrap();
        let board_path = save_report_to(temp, &board_report).unwrap();
        (direct_path, board_path)
    }

    #[test]
    fn comparison_keeps_layers_apart_and_validates_inputs() {
        let temp = tempfile::tempdir().unwrap();
        let (direct_path, board_path) = make_pair(temp.path());
        let rows = compare_mouse_bench_rows(&direct_path, &board_path).unwrap();
        let by_label: std::collections::HashMap<String, (String, Option<&'static str>)> = rows
            .into_iter()
            .map(|(label, message, tone)| (label, (message, tone)))
            .collect();
        assert_eq!(by_label["Active p95 / s"].0, "850 / 420");
        assert_eq!(
            by_label["Parser rejections"].0,
            "Windows not measured / board 10"
        );
        assert_eq!(by_label["Board firmware"].0, "7");
        assert_eq!(by_label["USB protocol"].0, "5");
        assert!(by_label.contains_key("Coverage"), "board coverage is 5/6 s");
        assert!(compare_mouse_bench_rows(&board_path, &direct_path).is_err());

        let oversized = temp.path().join("big.json");
        std::fs::write(&oversized, vec![b'x'; MAX_BYTES + 1]).unwrap();
        assert!(compare_mouse_bench_rows(&oversized, &board_path)
            .unwrap_err()
            .contains("exceeds 8 KiB"));
    }

    #[test]
    fn comparison_exposes_early_end_and_duration_mismatch() {
        let temp = tempfile::tempdir().unwrap();
        let (direct_path, board_path) = make_pair(temp.path());
        let mut board: Value =
            serde_json::from_slice(&std::fs::read(&board_path).unwrap()).unwrap();
        board["complete"] = json!(false);
        board["requested_duration_s"] = json!(3);
        std::fs::write(&board_path, serde_json::to_vec(&board).unwrap()).unwrap();
        let rows = compare_mouse_bench_rows(&direct_path, &board_path).unwrap();
        let by_label: std::collections::HashMap<String, String> = rows
            .into_iter()
            .map(|(label, message, _)| (label, message))
            .collect();
        assert!(by_label["Coverage"].contains("ended early"));
        assert!(by_label["Run duration"].contains("durations differ"));
    }

    #[test]
    fn report_validation_rejects_tampered_values() {
        let temp = tempfile::tempdir().unwrap();
        let (direct_path, _board_path) = make_pair(temp.path());
        let original: Value =
            serde_json::from_slice(&std::fs::read(&direct_path).unwrap()).unwrap();

        let mut wrong_source = original.clone();
        wrong_source["source"] = json!("board");
        let bad = temp.path().join("bad-source.json");
        std::fs::write(&bad, serde_json::to_vec(&wrong_source).unwrap()).unwrap();
        assert!(read_report(&bad, "direct")
            .unwrap_err()
            .contains("Expected a Pupue direct"));

        let mut bad_count = original.clone();
        bad_count["reports"] = json!(1.5);
        std::fs::write(&bad, serde_json::to_vec(&bad_count).unwrap()).unwrap();
        assert!(read_report(&bad, "direct")
            .unwrap_err()
            .contains("Invalid mouse bench count for reports"));

        let mut no_rates = original.clone();
        no_rates["active_p95_per_s"] = Value::Null;
        std::fs::write(&bad, serde_json::to_vec(&no_rates).unwrap()).unwrap();
        assert!(read_report(&bad, "direct")
            .unwrap_err()
            .contains("Invalid distribution"));

        let mut direct_rejections = original.clone();
        direct_rejections["parser_rejections"] = json!(0);
        std::fs::write(&bad, serde_json::to_vec(&direct_rejections).unwrap()).unwrap();
        assert!(read_report(&bad, "direct")
            .unwrap_err()
            .contains("do not measure USB parser rejections"));

        let mut bad_topology = original.clone();
        bad_topology["conditions"] = json!({"topology": "usb-host"});
        std::fs::write(&bad, serde_json::to_vec(&bad_topology).unwrap()).unwrap();
        assert!(read_report(&bad, "direct")
            .unwrap_err()
            .contains("disagrees with the source"));

        let mut bad_complete = original.clone();
        bad_complete["complete"] = json!("yes");
        std::fs::write(&bad, serde_json::to_vec(&bad_complete).unwrap()).unwrap();
        assert!(read_report(&bad, "direct")
            .unwrap_err()
            .contains("must be a boolean"));

        let mut bad_requested = original.clone();
        bad_requested["requested_duration_s"] = json!(0);
        std::fs::write(&bad, serde_json::to_vec(&bad_requested).unwrap()).unwrap();
        assert!(read_report(&bad, "direct")
            .unwrap_err()
            .contains("requested duration is invalid"));

        let mut bad_coverage = original.clone();
        bad_coverage["observed_s"] = json!(7.0);
        std::fs::write(&bad, serde_json::to_vec(&bad_coverage).unwrap()).unwrap();
        assert!(read_report(&bad, "direct")
            .unwrap_err()
            .contains("Invalid measurement coverage"));
    }

    #[test]
    fn fmt_g_matches_python_general_format_for_report_values() {
        assert_eq!(fmt_g(850.0), "850");
        assert_eq!(fmt_g(0.016), "0.016");
        assert_eq!(fmt_g(1.0), "1");
        assert_eq!(fmt_g(6.0), "6");
        assert_eq!(fmt_g(1000000.0), "1e+06");
        assert_eq!(fmt_g(0.00001), "1e-05");
        assert_eq!(fmt_g(0.0001), "0.0001");
    }

    #[test]
    fn invalid_duration_exits_before_touching_raw_input() {
        let cfg = Config::from_defaults("bench-invalid.json");
        assert_eq!(run_mouse_bench(&cfg, "direct", 901.0, None, None), 2);
        assert_eq!(run_mouse_bench(&cfg, "bogus", 5.0, None, None), 2);
        assert_eq!(run_mouse_bench(&cfg, "board", 5.0, Some(1), None), 2);
        assert_eq!(run_mouse_bench(&cfg, "board", 5.0, None, Some(20000)), 2);
    }
}
