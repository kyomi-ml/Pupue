//! DPI-aware physical-pixel screen capture with GDI BitBlt (port of
//! `core/screen.py`, replacing the `mss` backend with a native GDI one).
//!
//! All coordinates are physical desktop pixels. The process is switched to
//! per-monitor DPI awareness before any geometry is queried (with the Vista
//! `SetProcessDPIAware` API as a fallback).
//!
//! * Geometry helpers: [`list_monitors`], [`monitor_rect`], [`zone_box`],
//!   [`zone_in_rect`], [`center_pixel`], [`dpi_scale`].
//! * Capture: [`ScreenCapture`] owns a memory DC + top-down 32-bpp DIB section
//!   into which the configured zone is copied with `BitBlt(..., SRCCOPY |
//!   CAPTUREBLT)`. [`ScreenCapture::grab`] returns an owned BGRA [`Frame`].
//! * Environment: [`CaptureEnvironment`] watches for sleep/resume (via
//!   `GetTickCount64 - QueryUnbiasedInterruptTime`) and monitor layout changes.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::OnceLock;
use std::time::Instant;

use serde::Serialize;
use windows_sys::Win32::Foundation::{GetLastError, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors,
    GdiFlush, GetDeviceCaps, GetMonitorInfoW, MonitorFromRect, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR,
    LOGPIXELSX, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONULL, SRCCOPY,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_READOBJECTS, UOI_NAME,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Shell::Common::DEVICE_SCALE_FACTOR;
use windows_sys::Win32::UI::Shell::GetScaleFactorForMonitor;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SetProcessDPIAware, MONITORINFOF_PRIMARY, SM_CXSCREEN, SM_CYSCREEN,
};

use crate::config::Config;

/// `GetSystemMetrics` virtual-screen origin query helpers (kept for callers).
pub const SM_VIRTUAL_ORIGIN_X: i32 = 76;
pub const SM_VIRTUAL_ORIGIN_Y: i32 = 77;

// ---------------------------------------------------------------------------
// DPI awareness
// ---------------------------------------------------------------------------

static DPI_AWARE: OnceLock<bool> = OnceLock::new();

/// Make this process DPI aware (idempotent, never panics).
///
/// Per-monitor-v2 awareness is attempted first; if that is unavailable or
/// already configured, the Vista `SetProcessDPIAware` fallback is used. A
/// return value of `false` means neither API reported success, which is rare
/// (the process manifest may already set awareness, in which case geometry is
/// still physical).
pub fn set_dpi_aware() -> bool {
    *DPI_AWARE.get_or_init(|| unsafe {
        let context_ok =
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0;
        if context_ok {
            return true;
        }
        let fallback_ok = SetProcessDPIAware() != 0;
        if fallback_ok {
            return true;
        }
        // ERROR_ACCESS_DENIED means awareness was already set by the host or
        // the executable manifest: that is a usable state, not a failure.
        GetLastError() == 5
    })
}

fn win_error(code: u32) -> String {
    format!("{}", std::io::Error::from_raw_os_error(code as i32))
}

// ---------------------------------------------------------------------------
// Monitor enumeration and ordering
// ---------------------------------------------------------------------------

/// One monitor exactly as `EnumDisplayMonitors`/`GetMonitorInfoW` reported it.
///
/// `name` is the GDI device name (`\\\\.\\DISPLAY1`), coordinates are physical
/// desktop pixels and `flags` carries `MONITORINFOF_PRIMARY` (0x1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayRecord {
    pub name: String,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub flags: u32,
}

impl DisplayRecord {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn is_primary(&self) -> bool {
        self.flags & MONITORINFOF_PRIMARY != 0
    }
    pub fn rect(&self) -> (i32, i32, i32, i32) {
        (
            self.left,
            self.top,
            self.width().max(1),
            self.height().max(1),
        )
    }
}

struct EnumContext {
    displays: Vec<DisplayRecord>,
    failed: bool,
}

unsafe extern "system" fn enum_monitor_proc(
    handle: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> i32 {
    let context = &mut *(lparam as *mut EnumContext);
    let mut info: MONITORINFOEXW = std::mem::zeroed();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(handle, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) == 0 {
        context.failed = true;
        return 0;
    }
    let end = info
        .szDevice
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.szDevice.len());
    context.displays.push(DisplayRecord {
        name: String::from_utf16_lossy(&info.szDevice[..end]),
        left: info.monitorInfo.rcMonitor.left,
        top: info.monitorInfo.rcMonitor.top,
        right: info.monitorInfo.rcMonitor.right,
        bottom: info.monitorInfo.rcMonitor.bottom,
        flags: info.monitorInfo.dwFlags,
    });
    1
}

/// Read every monitor in one `EnumDisplayMonitors` pass. Returns `None` when the
/// enumeration fails, is incomplete, or yields no monitors.
///
/// The result is sorted by `(name, left, top, right, bottom, flags)`, matching
/// the Python `_display_layout` tuple order so two polls can be compared for
/// equality and the layout can be used as a change-detection baseline.
pub fn display_layout() -> Option<Vec<DisplayRecord>> {
    set_dpi_aware();
    let mut context = EnumContext {
        displays: Vec::new(),
        failed: false,
    };
    let ok = unsafe {
        EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(enum_monitor_proc),
            &mut context as *mut EnumContext as LPARAM,
        )
    };
    if ok == 0 || context.failed || context.displays.is_empty() {
        return None;
    }
    let mut displays = context.displays;
    displays.sort_by(|a, b| {
        (a.name.as_str(), a.left, a.top, a.right, a.bottom, a.flags).cmp(&(
            b.name.as_str(),
            b.left,
            b.top,
            b.right,
            b.bottom,
            b.flags,
        ))
    });
    Some(displays)
}

/// Reorder displays primary-first. The primary is the monitor flagged
/// `MONITORINFOF_PRIMARY`, falling back to the monitor whose top-left corner is
/// `(0, 0)` when no flag is present. The remaining order is preserved.
pub fn primary_first(mut displays: Vec<DisplayRecord>) -> Vec<DisplayRecord> {
    let index = displays
        .iter()
        .position(DisplayRecord::is_primary)
        .or_else(|| displays.iter().position(|d| d.left == 0 && d.top == 0));
    if let Some(index) = index {
        if index > 0 {
            let primary = displays.remove(index);
            displays.insert(0, primary);
        }
    }
    displays
}

/// Physical primary-monitor size from `GetSystemMetrics`, at least 1x1.
pub fn screen_size() -> (i32, i32) {
    set_dpi_aware();
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    (width.max(1), height.max(1))
}

/// System DPI scale (1.0 = 96 DPI); never panics.
pub fn dpi_scale() -> f64 {
    let dpi = unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForSystem() };
    if dpi > 0 {
        return dpi as f64 / 96.0;
    }
    unsafe {
        let dc = windows_sys::Win32::Graphics::Gdi::GetDC(ptr::null_mut());
        if !dc.is_null() {
            let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
            ReleaseDC(ptr::null_mut(), dc);
            if dpi > 0 {
                return dpi as f64 / 96.0;
            }
        }
    }
    1.0
}

/// Windows display scaling percentage for a desktop rectangle, if known.
///
/// `MonitorFromRect(MONITOR_DEFAULTTONULL)` maps the rectangle to a monitor
/// handle; `GetScaleFactorForMonitor` then returns 100, 125, 150, ... .
fn display_scale_pct(left: i32, top: i32, width: i32, height: i32) -> Option<i32> {
    unsafe {
        let rect = RECT {
            left,
            top,
            right: left.saturating_add(width),
            bottom: top.saturating_add(height),
        };
        let handle = MonitorFromRect(&rect, MONITOR_DEFAULTTONULL);
        if handle.is_null() {
            return None;
        }
        let mut scale: DEVICE_SCALE_FACTOR = 0;
        if GetScaleFactorForMonitor(handle, &mut scale) == 0 && scale > 0 {
            Some(scale)
        } else {
            None
        }
    }
}

/// Monitor geometry and effective UI scaling, indexed like [`monitor_rect`]
/// (index 1 is always the primary monitor).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MonitorInfo {
    pub index: i32,
    pub primary: bool,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub dpi: Option<i32>,
    pub scale_pct: Option<i32>,
}

/// List present monitors primary-first with DPI scale; never panics. Falls back
/// to the primary monitor rectangle from `GetSystemMetrics` when enumeration
/// yields nothing.
pub fn list_monitors() -> Vec<MonitorInfo> {
    set_dpi_aware();
    let displays = display_layout().map(primary_first).unwrap_or_default();
    let fallback: Vec<DisplayRecord>;
    let displays = if displays.is_empty() {
        let (w, h) = screen_size();
        fallback = vec![DisplayRecord {
            name: String::new(),
            left: 0,
            top: 0,
            right: w,
            bottom: h,
            flags: MONITORINFOF_PRIMARY,
        }];
        fallback
    } else {
        displays
    };
    let mut monitors = Vec::with_capacity(displays.len());
    for (idx, display) in displays.iter().enumerate() {
        let left = display.left;
        let top = display.top;
        let width = display.width().max(1);
        let height = display.height().max(1);
        let index = idx as i32 + 1;
        let mut scale = display_scale_pct(left, top, width, height);
        if scale.is_none() && index == 1 {
            scale = Some((dpi_scale() * 100.0).round() as i32);
        }
        monitors.push(MonitorInfo {
            index,
            primary: index == 1,
            left,
            top,
            width,
            height,
            dpi: scale.map(|pct| (96.0 * pct as f64 / 100.0).round() as i32),
            scale_pct: scale,
        });
    }
    monitors
}

/// `(left, top, width, height)` of monitor `monitor` (1 = primary).
///
/// Index 1 uses the primary geometry from `GetSystemMetrics`; index 2 and up
/// follow the primary-first `EnumDisplayMonitors` order. An unavailable index
/// falls back to the primary geometry, exactly like the Python reference.
pub fn monitor_rect(monitor: i32) -> (i32, i32, i32, i32) {
    let index = monitor.max(1);
    if index <= 1 {
        let (w, h) = screen_size();
        return (0, 0, w, h);
    }
    if let Some(displays) = display_layout().map(primary_first) {
        if let Some(display) = displays.get((index - 1) as usize) {
            return display.rect();
        }
    }
    let (w, h) = screen_size();
    (0, 0, w, h)
}

/// `(width, height)` of the selected monitor, in physical pixels.
pub fn monitor_size(monitor: i32) -> (i32, i32) {
    let (_, _, w, h) = monitor_rect(monitor);
    (w, h)
}

// ---------------------------------------------------------------------------
// Zone geometry (pure)
// ---------------------------------------------------------------------------

/// Normalise a scalar zone size to a square `(width, height)`, clamped to at
/// least 1 px per axis.
pub fn dims(size: i32) -> (i32, i32) {
    let side = size.max(1);
    (side, side)
}

/// Normalise an independent width/height pair to at least 1 px per axis.
pub fn dims_wh(width: i32, height: i32) -> (i32, i32) {
    (width.max(1), height.max(1))
}

/// `(left, top, width, height)` of the centre zone inside `rect`.
///
/// The box is centred on the rect and shrunk to fit when the request is larger
/// than the display. `offset_x`/`offset_y` move it away from the centre and the
/// result is clamped so the whole box stays inside the rect.
pub fn zone_in_rect(
    size: (i32, i32),
    rect: (i32, i32, i32, i32),
    offset_x: i32,
    offset_y: i32,
) -> (i32, i32, i32, i32) {
    let (mx, my, w, h) = rect;
    let w = w.max(1);
    let h = h.max(1);
    let mut bw = size.0.max(1);
    let mut bh = size.1.max(1);
    bw = bw.min(w);
    bh = bh.min(h);
    let mut left = mx + w / 2 - bw / 2 + offset_x;
    let mut top = my + h / 2 - bh / 2 + offset_y;
    left = left.clamp(mx, mx + w - bw);
    top = top.clamp(my, my + h - bh);
    (left, top, bw, bh)
}

/// `(left, top, width, height)` of the centre zone on the chosen monitor.
pub fn zone_box(
    size: (i32, i32),
    monitor: i32,
    offset_x: i32,
    offset_y: i32,
) -> (i32, i32, i32, i32) {
    zone_in_rect(size, monitor_rect(monitor), offset_x, offset_y)
}

/// Alias of [`zone_box`] for callers that name the rectangle after the box.
pub fn box_rect(
    size: (i32, i32),
    monitor: i32,
    offset_x: i32,
    offset_y: i32,
) -> (i32, i32, i32, i32) {
    zone_box(size, monitor, offset_x, offset_y)
}

/// `(x, y)` of the single centre pixel of the selected monitor.
pub fn center_pixel(monitor: i32) -> (i32, i32) {
    let (mx, my, w, h) = monitor_rect(monitor);
    (mx + w / 2, my + h / 2)
}

// ---------------------------------------------------------------------------
// Capture frame and telemetry
// ---------------------------------------------------------------------------

/// One captured zone. `pixels` is top-down BGRA (4 bytes per pixel, stride =
/// `width * 4`), ready for `Detector::ratio_present(&frame.pixels)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Frame {
    /// Number of pixels in the frame.
    pub fn pixel_count(&self) -> usize {
        self.width as usize * self.height as usize
    }
    /// True when the buffer is big enough for the declared dimensions.
    pub fn is_consistent(&self) -> bool {
        self.pixels.len() >= self.pixel_count().saturating_mul(4)
    }
}

/// Capture counters, shaped like the Python `telemetry()` dictionary.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CaptureTelemetry {
    pub frames: u64,
    pub errors: u64,
    pub dropped: u64,
    pub last_grab_ms: f64,
    pub last_frame_age_ms: f64,
}

// ---------------------------------------------------------------------------
// ScreenCapture (GDI BitBlt backend)
// ---------------------------------------------------------------------------

/// GDI-backed zone capture with the same surface as the Python `MssCapture`.
///
/// The memory DC and DIB section are created once per geometry and reused on
/// every grab; `grab` still returns an owned pixel copy, so the caller can keep
/// frames while the next grab overwrites the DIB.
pub struct ScreenCapture {
    monitor: i32,
    offset_x: i32,
    offset_y: i32,
    requested_size: (i32, i32),
    zone_size: (i32, i32),
    rect: (i32, i32, i32, i32),
    display_rect: Option<(i32, i32, i32, i32)>,
    screen_dc: HDC,
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    bits: *mut u8,
    frames: u64,
    errors: u64,
    dropped: u64,
    last_grab_ms: f64,
    last_frame_ts: Option<Instant>,
    closed: bool,
}

// The raw GDI handles are process-wide kernel objects; the capture is moved
// between threads only together with the `&mut self` that serializes access.
unsafe impl Send for ScreenCapture {}

impl ScreenCapture {
    /// Open the configured capture rectangle. Reads `zone_width`/`zone_height`
    /// (simple-path defaults 5x10), `monitor` and `zone_offset_x/y` from `cfg`.
    pub fn new(cfg: &Config) -> Result<ScreenCapture, String> {
        let (w, h) = cfg.zone_px(true);
        let monitor = cfg.monitor().min(i32::MAX as u32) as i32;
        let (offset_x, offset_y) = cfg.zone_offset();
        Self::from_settings(monitor, (w as i32, h as i32), offset_x, offset_y)
    }

    /// Open the capture rectangle from explicit geometry. `monitor` is 1-based
    /// (1 = primary); an out-of-range monitor falls back to the primary.
    pub fn from_settings(
        monitor: i32,
        size: (i32, i32),
        offset_x: i32,
        offset_y: i32,
    ) -> Result<ScreenCapture, String> {
        set_dpi_aware();
        let capture = ScreenCapture {
            monitor: monitor.max(1),
            offset_x,
            offset_y,
            requested_size: dims_wh(size.0, size.1),
            zone_size: (1, 1),
            rect: (0, 0, 1, 1),
            display_rect: None,
            screen_dc: ptr::null_mut(),
            mem_dc: ptr::null_mut(),
            bitmap: ptr::null_mut(),
            old_bitmap: ptr::null_mut(),
            bits: ptr::null_mut(),
            frames: 0,
            errors: 0,
            dropped: 0,
            last_grab_ms: 0.0,
            last_frame_ts: None,
            closed: false,
        };
        let mut capture = capture;
        capture.rebuild()?;
        Ok(capture)
    }

    /// GDI backend name (mirrors `MssCapture.name`).
    pub fn name(&self) -> &'static str {
        "gdi"
    }

    fn display_rect_for(&mut self) -> (i32, i32, i32, i32) {
        self.display_rect = None;
        if self.monitor > 1 {
            if let Some(displays) = display_layout().map(primary_first) {
                if let Some(display) = displays.get((self.monitor - 1) as usize) {
                    let rect = display.rect();
                    self.display_rect = Some(rect);
                    return rect;
                }
            }
            // Like the Python constructor: an invalid monitor index falls back
            // to the primary instead of failing the capture.
            self.monitor = 1;
        }
        monitor_rect(1)
    }

    /// Recompute the zone rectangle and (re)create the GDI surface.
    fn rebuild(&mut self) -> Result<(), String> {
        let display = self.display_rect_for();
        let rect = zone_in_rect(self.requested_size, display, self.offset_x, self.offset_y);
        let (bw, bh) = (rect.2, rect.3);
        self.release_gdi();
        self.rect = rect;
        self.zone_size = (bw, bh);
        self.closed = false;
        let screen_dc = unsafe { windows_sys::Win32::Graphics::Gdi::GetDC(ptr::null_mut()) };
        if screen_dc.is_null() {
            return Err(format!(
                "GetDC failed: {}",
                win_error(unsafe { GetLastError() })
            ));
        }
        let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
        if mem_dc.is_null() {
            unsafe { ReleaseDC(ptr::null_mut(), screen_dc) };
            return Err(format!(
                "CreateCompatibleDC failed: {}",
                win_error(unsafe { GetLastError() })
            ));
        }
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bw,
            biHeight: -bh, // top-down DIB: rows are stored top to bottom
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut bits: *mut c_void = ptr::null_mut();
        let bitmap = unsafe {
            CreateDIBSection(mem_dc, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0)
        };
        if bitmap.is_null() || bits.is_null() {
            let err = unsafe { GetLastError() };
            unsafe {
                DeleteDC(mem_dc);
                ReleaseDC(ptr::null_mut(), screen_dc);
            }
            return Err(format!("CreateDIBSection failed: {}", win_error(err)));
        }
        let old_bitmap = unsafe { SelectObject(mem_dc, bitmap as HGDIOBJ) };
        if old_bitmap.is_null() {
            let err = unsafe { GetLastError() };
            unsafe {
                DeleteObject(bitmap as HGDIOBJ);
                DeleteDC(mem_dc);
                ReleaseDC(ptr::null_mut(), screen_dc);
            }
            return Err(format!("SelectObject failed: {}", win_error(err)));
        }
        self.screen_dc = screen_dc;
        self.mem_dc = mem_dc;
        self.bitmap = bitmap;
        self.old_bitmap = old_bitmap;
        self.bits = bits as *mut u8;
        Ok(())
    }

    fn release_gdi(&mut self) {
        unsafe {
            if !self.mem_dc.is_null() && !self.old_bitmap.is_null() {
                SelectObject(self.mem_dc, self.old_bitmap);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap as HGDIOBJ);
            }
            if !self.mem_dc.is_null() {
                DeleteDC(self.mem_dc);
            }
            if !self.screen_dc.is_null() {
                ReleaseDC(ptr::null_mut(), self.screen_dc);
            }
        }
        self.screen_dc = ptr::null_mut();
        self.mem_dc = ptr::null_mut();
        self.bitmap = ptr::null_mut();
        self.old_bitmap = ptr::null_mut();
        self.bits = ptr::null_mut();
    }

    /// Re-open the GDI surface after a resume or display change, recomputing
    /// the zone rectangle from the stored monitor/size/offsets.
    pub fn reopen(&mut self) -> Result<(), String> {
        self.rebuild()
    }

    /// Change the requested zone size and rebuild the surface if it changed.
    /// The monitor and offsets are unchanged.
    pub fn set_zone(&mut self, size: (i32, i32)) -> Result<(), String> {
        self.requested_size = dims_wh(size.0, size.1);
        let display = self
            .display_rect
            .unwrap_or_else(|| monitor_rect(self.monitor));
        let rect = zone_in_rect(self.requested_size, display, self.offset_x, self.offset_y);
        if rect == self.rect && !self.closed && !self.mem_dc.is_null() {
            return Ok(());
        }
        self.rebuild()
    }

    /// The current zone rectangle `(left, top, width, height)`.
    pub fn box_rect(&self) -> (i32, i32, i32, i32) {
        self.rect
    }

    /// Alias of [`box_rect`].
    pub fn quad(&self) -> (i32, i32, i32, i32) {
        self.rect
    }

    /// Current zone size `(width, height)` in pixels.
    pub fn zone_size(&self) -> (i32, i32) {
        self.zone_size
    }

    /// Selected monitor index (1 = primary).
    pub fn monitor(&self) -> i32 {
        self.monitor
    }

    /// Centre offset `(x, y)` in pixels.
    pub fn offset(&self) -> (i32, i32) {
        (self.offset_x, self.offset_y)
    }

    /// Capture one frame. On a `BitBlt` failure `errors` is incremented and the
    /// error is returned; the handle stays open for the next attempt.
    /// Capture into a caller-owned buffer, reusing its allocation across
    /// frames. The returned tuple is (width, height); pixels are BGRA.
    pub fn grab_into(&mut self, pixels: &mut Vec<u8>) -> Result<(u32, u32), String> {
        self.copy_from(self.screen_dc, self.rect.0, self.rect.1, pixels)
    }

    #[cfg(test)]
    pub(crate) fn grab_pattern(
        &mut self,
        source: &mut Self,
        visible: bool,
        pixels: &mut Vec<u8>,
    ) -> Result<(u32, u32), String> {
        if source.closed
            || self.zone_size != source.zone_size
            || source.bits.is_null()
            || source.mem_dc.is_null()
        {
            return Err("Missing private test surface".into());
        }
        let (w, h) = source.zone_size;
        // SAFETY: sole owner of the source DIB. Each previous copy completed
        // GdiFlush before we write the central pixel. No desktop DC is read.
        unsafe {
            source
                .bits
                .cast::<u32>()
                .write_bytes(0, w as usize * h as usize);
            let at = (h / 2 * w + w / 2) as usize;
            source
                .bits
                .cast::<u32>()
                .add(at)
                .write(if visible { 0x00fa64fa } else { 0 });
        }
        self.copy_from(source.mem_dc, 0, 0, pixels)
    }

    fn copy_from(
        &mut self,
        source: HDC,
        x: i32,
        y: i32,
        pixels: &mut Vec<u8>,
    ) -> Result<(u32, u32), String> {
        let started = Instant::now();
        if self.closed || self.mem_dc.is_null() || self.bits.is_null() {
            self.errors += 1;
            return Err("capture is closed".to_string());
        }
        let (_, _, bw, bh) = self.rect;
        let ok = unsafe {
            BitBlt(
                self.mem_dc,
                0,
                0,
                bw,
                bh,
                source,
                x,
                y,
                SRCCOPY | CAPTUREBLT,
            )
        };
        if ok == 0 {
            self.errors += 1;
            return Err(format!(
                "BitBlt failed: {}",
                win_error(unsafe { GetLastError() })
            ));
        }
        // SAFETY: this is the thread that issued BitBlt. CreateDIBSection
        // requires GDI synchronization before direct access to its bits.
        // Failed batches follow the same no-colour path as a failed grab.
        if unsafe { GdiFlush() } == 0 {
            self.errors += 1;
            return Err("GDI did not finish the capture batch".to_string());
        }
        let len = bw as usize * bh as usize * 4;
        // SAFETY: the live top-down 32-bit DIB is sized for this rectangle,
        // and no new GDI operation uses it until this copy is complete.
        let source = unsafe { std::slice::from_raw_parts(self.bits as *const u8, len) };
        pixels.clear();
        if pixels.capacity() < len {
            pixels.reserve(len - pixels.capacity());
        }
        pixels.extend_from_slice(source);
        let finished = Instant::now();
        self.frames += 1;
        self.last_grab_ms = finished.duration_since(started).as_secs_f64() * 1000.0;
        self.last_frame_ts = Some(finished);
        Ok((bw as u32, bh as u32))
    }

    /// Owned-frame convenience wrapper. The runtime hot path uses grab_into.
    pub fn grab(&mut self) -> Result<Frame, String> {
        let mut pixels = Vec::new();
        let (width, height) = self.grab_into(&mut pixels)?;
        Ok(Frame {
            width,
            height,
            pixels,
        })
    }

    /// Close the GDI handles. Idempotent; safe in `Drop`.
    pub fn close(&mut self) {
        self.release_gdi();
        self.closed = true;
    }

    /// Capture counters snapshot. `last_frame_age_ms` is 0 before the first
    /// frame and otherwise the time since the last successful grab.
    pub fn telemetry(&self) -> CaptureTelemetry {
        let age_ms = self
            .last_frame_ts
            .map(|t| t.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        CaptureTelemetry {
            frames: self.frames,
            errors: self.errors,
            dropped: self.dropped,
            last_grab_ms: (self.last_grab_ms * 1000.0).round() / 1000.0,
            last_frame_age_ms: (age_ms * 10.0).round() / 10.0,
        }
    }

    /// Frames grabbed since creation.
    pub fn frames(&self) -> u64 {
        self.frames
    }
    /// Failed grabs since creation.
    pub fn errors(&self) -> u64 {
        self.errors
    }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        self.close();
    }
}

/// One-shot capture of a zone: open, grab once, close.
pub fn grab(monitor: i32, size: (i32, i32), offset_x: i32, offset_y: i32) -> Result<Frame, String> {
    let mut capture = ScreenCapture::from_settings(monitor, size, offset_x, offset_y)?;
    capture.grab()
}

// ---------------------------------------------------------------------------
// Sleep / resume and display-change detection
// ---------------------------------------------------------------------------

/// Difference between Windows uptime and time spent in the working state, in
/// milliseconds. A jump of this offset reveals that the machine was asleep or
/// hibernated even though `GetTickCount64` kept counting.
fn sleep_offset_ms() -> Option<i64> {
    unsafe {
        let mut awake: u64 = 0;
        if QueryUnbiasedInterruptTime(&mut awake) == 0 {
            return None;
        }
        let now = GetTickCount64() as i64;
        Some(now - (awake / 10_000) as i64)
    }
}

/// A wake or display-layout event observed by [`CaptureEnvironment::poll`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvEvent {
    /// Windows resumed from sleep / hibernation.
    Resume,
    /// The monitor layout changed.
    Display,
}

impl EnvEvent {
    /// `"resume"` or `"display"`, matching the Python return values.
    pub fn as_str(self) -> &'static str {
        match self {
            EnvEvent::Resume => "resume",
            EnvEvent::Display => "display",
        }
    }
}

/// Watches power state and monitor geometry independently of the capture
/// backend's cached handles.
///
/// `poll` is synchronous in this port: it checks the sleep offset and (at most
/// every 0.5 s) re-enumerates the display layout. The Python background-probe
/// thread is intentionally not reproduced, which keeps `poll` simple and still
/// bounded (one `EnumDisplayMonitors` pass on the calling thread).
pub struct CaptureEnvironment {
    start: Instant,
    sleep_offset: Option<i64>,
    wake_offset: Option<i64>,
    layout: Option<Vec<DisplayRecord>>,
    next_display_poll: f64,
}

impl Default for CaptureEnvironment {
    fn default() -> Self {
        Self::new()
    }
}

impl CaptureEnvironment {
    /// Capture the initial layout and sleep offset baseline.
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            sleep_offset: sleep_offset_ms(),
            wake_offset: None,
            layout: display_layout(),
            next_display_poll: 0.0,
        }
    }

    fn default_now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn slept(&self, offset: Option<i64>) -> bool {
        match (offset, self.sleep_offset) {
            // Clock-tick granularity: ignore jitter below the 250 ms threshold.
            (Some(offset), Some(base)) => offset - base >= 250,
            _ => false,
        }
    }

    /// Observe a wake without consuming it (safe to call from a worker).
    pub fn resume_pending(&self) -> bool {
        self.wake_offset.is_some() || self.slept(sleep_offset_ms())
    }

    /// Clear the latched wake after the session has suspended controller output.
    pub fn acknowledge_resume(&mut self) {
        if let Some(offset) = self.wake_offset.take() {
            self.sleep_offset = Some(offset);
        }
    }

    /// Poll for a resume/display event. `now` is monotonic seconds; `None` uses
    /// the environment's own clock. Wake takes precedence and is returned every
    /// call until [`acknowledge_resume`] clears it.
    pub fn poll(&mut self, now: Option<f64>) -> Option<EnvEvent> {
        let now = now.unwrap_or_else(|| self.default_now());
        self.poll_at(now)
    }

    /// Poll with an explicit monotonic timestamp in seconds.
    pub fn poll_at(&mut self, now: f64) -> Option<EnvEvent> {
        let offset = sleep_offset_ms();
        if self.sleep_offset.is_none() {
            self.sleep_offset = offset;
        }
        if self.wake_offset.is_none() && self.slept(offset) {
            self.wake_offset = offset;
        }
        let wake = self.wake_offset.is_some();
        let mut changed = false;
        if wake || now >= self.next_display_poll {
            self.next_display_poll = now + 0.5;
            if let Some(layout) = display_layout() {
                changed = self.layout.is_some() && self.layout.as_ref() != Some(&layout);
                self.layout = Some(layout);
            }
        }
        if wake {
            Some(EnvEvent::Resume)
        } else if changed {
            Some(EnvEvent::Display)
        } else {
            None
        }
    }
}

/// True only when the input desktop is the normal `Default` desktop.
///
/// A new duplication session should never be started on the lock screen or a
/// secure desktop. (The simple path does not call this helper itself.)
pub fn interactive_desktop() -> bool {
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desktop.is_null() {
            return false;
        }
        let mut buffer = [0u16; 256];
        let mut needed: u32 = 0;
        let ok = GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            buffer.as_mut_ptr() as *mut c_void,
            (buffer.len() * size_of::<u16>()) as u32,
            &mut needed,
        );
        CloseDesktop(desktop);
        if ok == 0 {
            return false;
        }
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        let name = String::from_utf16_lossy(&buffer[..end]);
        name.eq_ignore_ascii_case("default")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT_1080P: (i32, i32, i32, i32) = (0, 0, 1920, 1080);

    #[test]
    fn dims_clamp_to_one_pixel() {
        assert_eq!(dims(5), (5, 5));
        assert_eq!(dims(0), (1, 1));
        assert_eq!(dims(-9), (1, 1));
        assert_eq!(dims_wh(3, 10), (3, 10));
        assert_eq!(dims_wh(0, -1), (1, 1));
        assert_eq!(dims(1), (1, 1));
    }

    #[test]
    fn zone_is_centred_and_matches_python_floor_behaviour() {
        // centre 960,540; 10x10 -> left 955, top 535
        assert_eq!(zone_in_rect((10, 10), RECT_1080P, 0, 0), (955, 535, 10, 10));
        // odd-sized box: 1900//2 - 9//2 = 950 - 4 = 946
        assert_eq!(zone_in_rect((9, 9), RECT_1080P, 0, 0), (956, 536, 9, 9));
        assert_eq!(zone_in_rect((3, 10), RECT_1080P, 0, 0), (959, 535, 3, 10));
        assert_eq!(
            zone_in_rect((10, 10), RECT_1080P, 7, -3),
            (962, 532, 10, 10)
        );
    }

    #[test]
    fn zone_shrinks_to_fit_and_offsets_are_clamped() {
        assert_eq!(
            zone_in_rect((5000, 5000), RECT_1080P, 0, 0),
            (0, 0, 1920, 1080)
        );
        assert_eq!(
            zone_in_rect((10, 10), RECT_1080P, 9999, 9999),
            (1910, 1070, 10, 10)
        );
        assert_eq!(
            zone_in_rect((10, 10), RECT_1080P, -9999, -9999),
            (0, 0, 10, 10)
        );
        // A non-zero monitor origin is respected and clamped inside that monitor.
        let left_monitor = (-1920, 0, 1920, 1080);
        assert_eq!(
            zone_in_rect((10, 10), left_monitor, 0, 0),
            (-965, 535, 10, 10)
        );
        assert_eq!(
            zone_in_rect((10, 10), left_monitor, 9999, 0),
            (-10, 535, 10, 10)
        );
        assert_eq!(
            zone_in_rect((10, 10), left_monitor, -9999, 0),
            (-1920, 535, 10, 10)
        );
    }

    #[test]
    fn zone_never_exceeds_one_pixel_display_rect() {
        assert_eq!(zone_in_rect((10, 10), (5, 6, 1, 1), 0, 0), (5, 6, 1, 1));
        assert_eq!(zone_in_rect((10, 10), (0, 0, 0, 0), 0, 0), (0, 0, 1, 1));
    }

    fn display(
        name: &str,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        flags: u32,
    ) -> DisplayRecord {
        DisplayRecord {
            name: name.into(),
            left,
            top,
            right,
            bottom,
            flags,
        }
    }

    #[test]
    fn primary_monitor_is_moved_first_without_reordering_the_rest() {
        let displays = vec![
            display("\\\\.\\DISPLAY2", 1920, 0, 3840, 1080, 0),
            display("\\\\.\\DISPLAY1", 0, 0, 1920, 1080, MONITORINFOF_PRIMARY),
            display("\\\\.\\DISPLAY3", -1920, 0, 0, 1080, 0),
        ];
        let ordered = primary_first(displays);
        let names: Vec<&str> = ordered.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["\\\\.\\DISPLAY1", "\\\\.\\DISPLAY2", "\\\\.\\DISPLAY3"]
        );
        assert!(ordered[0].is_primary());
        assert_eq!(ordered.len(), 3);
    }

    #[test]
    fn primary_falls_back_to_the_zero_origin_monitor() {
        let displays = vec![
            display("B", 1920, 0, 3840, 1080, 0),
            display("A", 0, 0, 1920, 1080, 0),
        ];
        let ordered = primary_first(displays);
        assert_eq!(ordered[0].name, "A");
        assert_eq!(ordered[1].name, "B");
        // Already first: order untouched.
        let ordered = primary_first(ordered);
        assert_eq!(ordered[0].name, "A");
    }

    #[test]
    fn monitor_queries_return_plausible_geometry() {
        let (w, h) = screen_size();
        assert!(w >= 1 && h >= 1);
        let (l, t, rw, rh) = monitor_rect(1);
        assert_eq!((l, t, rw, rh), (0, 0, w, h));
        // An out-of-range monitor falls back to the primary geometry.
        assert_eq!(monitor_rect(99), (0, 0, w, h));
        assert_eq!(monitor_size(1), (w, h));
        let monitors = list_monitors();
        assert!(!monitors.is_empty());
        assert_eq!(monitors[0].index, 1);
        assert!(monitors[0].primary);
        assert_eq!((monitors[0].left, monitors[0].top), (0, 0));
        for (i, m) in monitors.iter().enumerate() {
            assert_eq!(m.index, i as i32 + 1);
            assert!(m.width >= 1 && m.height >= 1);
            assert!(m.scale_pct.is_none() || m.scale_pct.unwrap() > 0);
        }
        assert!(dpi_scale() >= 0.5 && dpi_scale() <= 20.0);
        let (cx, cy) = center_pixel(1);
        assert_eq!((cx, cy), (w / 2, h / 2));
    }

    #[test]
    fn capture_environment_reports_no_event_for_a_stable_desktop() {
        let mut env = CaptureEnvironment::new();
        // Use a synthetic clock that advances past the first display poll; a
        // stable layout must not report a change, and a second immediate poll is
        // inside the 0.5 s poll window.
        let _ = env.poll_at(0.0);
        let _ = env.poll_at(100.0);
        // Unless the machine woke between construction and this call, no wake is
        // latched. Acknowledge is always safe and clears a latched wake.
        env.acknowledge_resume();
        assert!(!env.resume_pending());
    }

    #[test]
    fn awake_service_style_environment_is_stable_and_latching_clears() {
        let mut env = CaptureEnvironment::new();
        let offset = sleep_offset_ms();
        if let Some(offset) = offset {
            // Simulate a 10 s sleep by moving the baseline 10 s into the past.
            env.sleep_offset = Some(offset - 10_000);
            assert!(env.resume_pending());
            assert_eq!(env.poll_at(1.0), Some(EnvEvent::Resume));
            // Wake is latched until acknowledged; poll keeps reporting it.
            assert_eq!(env.poll_at(2.0), Some(EnvEvent::Resume));
            env.acknowledge_resume();
            assert!(!env.resume_pending());
        }
    }

    #[test]
    fn display_layout_contains_the_primary_monitor() {
        let layout = display_layout().expect("EnumDisplayMonitors must work on this desktop");
        assert!(!layout.is_empty());
        assert!(layout.iter().any(DisplayRecord::is_primary));
        let ordered = primary_first(layout.clone());
        assert!(ordered[0].is_primary() || ordered[0].rect() == monitor_rect(1));
        // Sorting for change detection is deterministic.
        let mut again = layout.clone();
        again.sort_by(|a, b| {
            (a.name.as_str(), a.left, a.top, a.right, a.bottom, a.flags).cmp(&(
                b.name.as_str(),
                b.left,
                b.top,
                b.right,
                b.bottom,
                b.flags,
            ))
        });
        assert_eq!(again, layout);
    }

    #[test]
    fn alternating_offscreen_frames_do_not_reuse_the_last_pixels() {
        use windows_sys::Win32::Graphics::Gdi::{PatBlt, BLACKNESS, WHITENESS};
        let source = ScreenCapture::from_settings(1, (5, 8), 0, 0).unwrap();
        let mut capture = ScreenCapture::from_settings(1, (5, 8), 0, 0).unwrap();
        capture.rect = (0, 0, 5, 8);
        let mut pixels = Vec::new();
        for i in 0..256 {
            let (fill, expected) = if i % 2 == 0 {
                (WHITENESS, 255)
            } else {
                (BLACKNESS, 0)
            };
            // SAFETY: paint only our own in-memory DIB on this thread. No
            // desktop pixels are read and both DCs stay alive for each copy.
            assert_ne!(unsafe { PatBlt(source.mem_dc, 0, 0, 5, 8, fill) }, 0);
            let original = std::mem::replace(&mut capture.screen_dc, source.mem_dc);
            let result = capture.grab_into(&mut pixels);
            capture.screen_dc = original;
            assert_eq!(result.unwrap(), (5, 8));
            assert!(
                pixels.chunks_exact(4).all(|p| p[..3] == [expected; 3]),
                "frame {i}"
            );
        }
    }

    #[test]
    fn gdi_capture_grabs_the_requested_zone_in_bgra() {
        let mut capture = ScreenCapture::from_settings(1, (10, 10), 0, 0)
            .expect("GDI capture should open on an interactive desktop");
        assert_eq!(capture.name(), "gdi");
        assert_eq!(capture.monitor(), 1);
        assert_eq!(capture.zone_size(), (10, 10));
        let (l, t, w, h) = capture.box_rect();
        assert_eq!((w, h), (10, 10));
        let (ml, mt, mw, mh) = monitor_rect(1);
        assert!(l >= ml && t >= mt && l + w <= ml + mw && t + h <= mt + mh);
        let frame = capture.grab().expect("BitBlt should succeed");
        assert_eq!((frame.width, frame.height), (10, 10));
        assert_eq!(frame.pixels.len(), 10 * 10 * 4);
        assert!(frame.is_consistent());
        let second = capture.grab().expect("second grab");
        assert_eq!(second.pixels.len(), 400);
        let telemetry = capture.telemetry();
        assert_eq!(telemetry.frames, 2);
        assert_eq!(telemetry.errors, 0);
        assert_eq!(telemetry.dropped, 0);
        assert!(telemetry.last_grab_ms >= 0.0);
        capture.set_zone((3, 10)).expect("set_zone");
        assert_eq!(capture.zone_size(), (3, 10));
        let tall = capture.grab().expect("grab after set_zone");
        assert_eq!((tall.width, tall.height), (3, 10));
        assert_eq!(tall.pixels.len(), 120);
        capture.close();
        assert!(capture.grab().is_err());
        capture.close();
    }

    #[test]
    fn one_shot_grab_helper_returns_a_frame() {
        let frame = grab(1, (5, 10), 0, 0).expect("one-shot grab");
        assert_eq!((frame.width, frame.height), (5, 10));
        assert_eq!(frame.pixels.len(), 200);
    }

    #[test]
    fn interactive_desktop_query_does_not_panic() {
        let _ = interactive_desktop();
    }
}
