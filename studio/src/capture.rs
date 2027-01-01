//! Windows Graphics Capture. A window is bound to the HWND and owning
//! process selected by the user. It never falls back to a desktop capture.
pub(crate) mod display;
pub(crate) mod hdr;
use crate::gpu::Device;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows::core::{factory, IInspectable, Interface};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::{
    Capture::*,
    DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    SizeInt32,
};
use windows::Win32::Foundation::{E_POINTER, HWND, LPARAM, RECT, S_OK};
use windows::Win32::Graphics::{
    Direct3D11::*,
    Dxgi::{Common::*, IDXGIDevice},
    Gdi::*,
};
use windows::Win32::System::WinRT::{
    Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop,
};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    /// A single, explicitly chosen monitor. DXGI where supported, otherwise WGC on that same monitor.
    Auto {
        handle: usize,
    },
    Duplicate {
        handle: usize,
    },
    Monitor {
        handle: usize,
    },
    Window {
        handle: usize,
        pid: u32,
    },
    /// Explicit set at selection time. Never include a newly connected screen.
    Displays {
        handles: [usize; 8],
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct Source {
    pub label: String,
    pub target: Target,
}

pub fn monitors() -> Result<Vec<Source>> {
    unsafe extern "system" fn visit(
        m: HMONITOR,
        _: HDC,
        rect: *mut RECT,
        param: LPARAM,
    ) -> windows::core::BOOL {
        // SAFETY: EnumDisplayMonitors invokes this callback synchronously and
        // supplies a valid monitor rectangle and the original list pointer.
        unsafe {
            let list = &mut *(param.0 as *mut Vec<Source>);
            let r = &*rect;
            let number = list.len() + 1;
            list.push(Source {
                label: format!("{number} · {} × {}", r.right - r.left, r.bottom - r.top),
                target: Target::Monitor {
                    handle: m.0 as usize,
                },
            });
        }
        true.into()
    }
    let mut list = Vec::new();
    // SAFETY: list outlives all callback invocations.
    unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(visit),
            LPARAM(std::ptr::addr_of_mut!(list) as isize),
        )
        .ok()?
    };
    Ok(list)
}

pub fn windows() -> Result<Vec<Source>> {
    unsafe extern "system" fn visit(w: HWND, param: LPARAM) -> windows::core::BOOL {
        // SAFETY: copies only the title of a visible top-level window. The
        // caller keeps the list valid until EnumWindows has returned.
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            if pid == 0
                || pid == std::process::id()
                || !IsWindowVisible(w).as_bool()
                || GetWindowLongW(w, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as i32 != 0
            {
                return true.into();
            }
            let mut title = [0u16; 257];
            let n = GetWindowTextW(w, &mut title);
            if n > 0 {
                let list = &mut *(param.0 as *mut Vec<Source>);
                list.push(Source {
                    label: String::from_utf16_lossy(&title[..n as usize]),
                    target: Target::Window {
                        handle: w.0 as usize,
                        pid,
                    },
                });
            }
        }
        true.into()
    }
    let mut list = Vec::new();
    // SAFETY: list outlives all callback invocations.
    unsafe { EnumWindows(Some(visit), LPARAM(std::ptr::addr_of_mut!(list) as isize))? };
    Ok(list)
}

impl Target {
    pub fn displays(selected: &[Source]) -> Result<Self> {
        ensure!((2..=8).contains(&selected.len()), "Select 2–8 displays");
        let mut handles = [0; 8];
        for (i, source) in selected.iter().enumerate() {
            let Self::Monitor { handle } = source.target else {
                bail!("Expected displays");
            };
            ensure!(!handles.contains(&handle), "Invalid or duplicate display");
            handles[i] = handle;
        }
        Ok(Self::Displays { handles })
    }

    pub(crate) fn display_rects(handles: &[usize; 8]) -> Result<Vec<(Target, RECT)>> {
        let mut out = Vec::new();
        for (i, &handle) in handles.iter().enumerate() {
            if handle == 0 {
                continue;
            }
            ensure!(!handles[..i].contains(&handle), "Duplicate display");
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: the OS validates the borrowed HMONITOR; info lives across the call.
            ensure!(
                unsafe { GetMonitorInfoW(HMONITOR(handle as _), &mut info) }.as_bool(),
                "Display disconnected"
            );
            out.push((Self::Monitor { handle }, info.rcMonitor));
        }
        ensure!(out.len() >= 2, "Select at least two displays");
        Ok(out)
    }

    pub fn dimensions(self) -> Result<(u32, u32)> {
        if let Target::Duplicate { handle } | Target::Auto { handle } = self {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: a borrowed monitor and writable MONITORINFO.
            ensure!(
                unsafe { GetMonitorInfoW(HMONITOR(handle as _), &mut info) }.as_bool(),
                "Display disconnected"
            );
            let r = info.rcMonitor;
            return Ok((r.right.abs_diff(r.left), r.bottom.abs_diff(r.top)));
        }
        if let Target::Displays { handles } = self {
            let rects = Self::display_rects(&handles)?;
            return Ok(crate::input::layout(rects.iter().map(|(_, r)| *r))?.size);
        }
        let size = self.item()?.Size()?;
        check_size(size)?;
        Ok((size.Width as u32, size.Height as u32))
    }

    pub fn check(&self) -> Result<()> {
        // SAFETY: the OS checks validity of the supplied handles. None of the
        // borrowed desktop objects are destroyed or retained by these calls.
        unsafe {
            match *self {
                Self::Displays { handles } => {
                    Self::display_rects(&handles)?;
                }
                Self::Monitor { handle } | Self::Auto { handle } | Self::Duplicate { handle } => {
                    let mut info = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    ensure!(
                        handle != 0 && GetMonitorInfoW(HMONITOR(handle as _), &mut info).as_bool(),
                        "Display disconnected"
                    );
                }
                Self::Window { handle, pid } => {
                    let mut owner = 0;
                    let hwnd = HWND(handle as _);
                    ensure!(
                        handle != 0
                            && pid != 0
                            && GetWindowThreadProcessId(hwnd, Some(&mut owner)) != 0
                            && owner == pid,
                        "Selected window has closed"
                    );
                }
            }
        }
        Ok(())
    }

    fn item(&self) -> Result<GraphicsCaptureItem> {
        self.check()?;
        let f = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY: WGC receives a checked HWND or HMONITOR. The object never
        // changes its source once the session has started.
        unsafe {
            match *self {
                Self::Auto { handle } | Self::Monitor { handle } => {
                    Ok(f.CreateForMonitor(HMONITOR(handle as _))?)
                }
                Self::Window { handle, .. } => Ok(f.CreateForWindow(HWND(handle as _))?),
                Self::Displays { .. } => bail!("A display set requires one session per monitor"),
                Self::Duplicate { .. } => bail!("Select DXGI for duplication"),
            }
        }
    }
}

fn check_size(size: SizeInt32) -> Result<()> {
    ensure!(
        size.Width > 0
            && size.Height > 0
            && size.Width <= 16384
            && size.Height <= 16384
            && size.Width as i64 * size.Height as i64 <= 8192 * 4320,
        "Unsupported capture dimensions ({} × {}). Restore the selected window and check that it is available on this desktop.", size.Width, size.Height
    );
    Ok(())
}

/// Options of the active recording, separate from temporary previews.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CaptureOptions {
    pub borderless: bool,
    pub fast_poll: bool,
}

/// Called only in response to the local user's explicit consent action.
pub(crate) fn request_borderless() -> Result<bool> {
    use windows::Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus;
    let _runtime = crate::mf::MediaRuntime::start()?;
    let request = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)?;
    Ok(request.join()? == AppCapabilityAccessStatus::Allowed)
}

pub struct Capture {
    pub(crate) border_declined: bool,
    item: GraphicsCaptureItem,
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    device: IDirect3DDevice,
    target: Target,
    signal: Arc<AtomicBool>,
    arrival: i64,
    closed: Arc<AtomicBool>,
    closed_token: i64,
    pub size: SizeInt32,
    texture: Option<ID3D11Texture2D>,
    format: DirectXPixelFormat,
    pq: bool,
    mapper: Option<hdr::Mapper>,
    pub received: u64,
}

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
impl Capture {
    pub fn start(gpu: &Device, target: Target, cursor: bool, fps: u32) -> Result<Self> {
        Self::open(gpu, target, cursor, fps, false, Default::default())
    }
    pub(crate) fn open(
        gpu: &Device,
        target: Target,
        cursor: bool,
        fps: u32,
        pq: bool,
        options: CaptureOptions,
    ) -> Result<Self> {
        ensure!(
            GraphicsCaptureSession::IsSupported()?,
            "Windows Graphics Capture unavailable"
        );
        ensure!((1..=240).contains(&fps), "Invalid capture rate");
        let item = target.item()?;
        let mut size = item.Size()?;
        // A newly mapped HWND may not have a compositor surface yet.
        if matches!(target, Target::Window { .. }) {
            for delay in [16, 32, 64, 120] {
                if size.Width > 0 && size.Height > 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(delay));
                target.check()?;
                size = item.Size()?;
            }
        }
        check_size(size)?;
        let dxgi: IDXGIDevice = gpu.device.cast()?;
        // SAFETY: the WinRT device is created on the capture device and outlives the pool.
        let device: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let format = if hdr::enabled(target) {
            DirectXPixelFormat::R16G16B16A16Float
        } else {
            FORMAT
        };
        ensure!(
            !pq || format != FORMAT,
            "HDR recording needs an HDR window or display with HDR enabled in Windows"
        );
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, format, 2, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        // Another capture may still require an indicator on this source.
        let border_declined = options.borderless
            && (session.SetIsBorderRequired(false).is_err()
                || session.IsBorderRequired().unwrap_or(true));
        if let Err(e) = session.SetIsCursorCaptureEnabled(cursor) {
            if !cursor {
                return Err(e).context("This Windows version cannot exclude the pointer");
            }
        }
        // Older versions do not support MinUpdateInterval. The scheduler
        // always enforces the requested output cadence independently.
        let _ = session.SetMinUpdateInterval(windows::Foundation::TimeSpan {
            Duration: 10_000_000 / i64::from(fps) / if options.fast_poll { 2 } else { 1 },
        });
        let signal = Arc::new(AtomicBool::new(false));
        let next = Arc::clone(&signal);
        let arrival = pool.FrameArrived(&TypedEventHandler::<
            Direct3D11CaptureFramePool,
            IInspectable,
        >::new(move |_, _| {
            next.store(true, Ordering::Release);
            Ok(())
        }))?;
        let closed = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&closed);
        let closed_token = item.Closed(
            &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                stop.store(true, Ordering::Release);
                Ok(())
            }),
        )?;
        let capture = Self {
            border_declined,
            item,
            session,
            pool,
            device,
            target,
            signal,
            arrival,
            closed,
            closed_token,
            size,
            texture: None,
            format,
            pq,
            mapper: None,
            received: 0,
        };
        capture
            .session
            .StartCapture()
            .context("Start Windows Graphics Capture")?;
        Ok(capture)
    }

    pub fn latest(&mut self, gpu: &Device) -> Result<Option<&ID3D11Texture2D>> {
        ensure!(
            !self.closed.load(Ordering::Acquire),
            "Capture source closed"
        );
        self.target.check()?;
        if self.signal.swap(false, Ordering::AcqRel) {
            let mut newest: Option<Direct3D11CaptureFrame> = None;
            for _ in 0..2 {
                let frame = match self.pool.TryGetNextFrame() {
                    Ok(f) => f,
                    Err(e) if e.code() == E_POINTER || e.code() == S_OK => break,
                    Err(e) => return Err(e.into()),
                };
                if let Some(stale) = newest.replace(frame) {
                    stale.Close()?;
                }
            }
            // Only copy the most recent image when both pool slots filled
            // during a single output interval.
            if let Some(frame) = newest {
                let size = frame.ContentSize()?;
                if size.Width <= 0 || size.Height <= 0 {
                    frame.Close()?;
                    return Ok(self.texture.as_ref());
                }
                if size != self.size {
                    check_size(size)?;
                    frame.Close()?;
                    self.pool.Recreate(&self.device, self.format, 2, size)?;
                    self.mapper = None;
                    self.texture = None;
                    self.size = size;
                    return Ok(None);
                }
                let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
                // SAFETY: validate both BGRA8 and FP16 input surfaces. Copy while
                // the frame is held so it can be released before encoding.
                unsafe {
                    let source: ID3D11Texture2D = access.GetInterface()?;
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    source.GetDesc(&mut desc);
                    let hdr = self.format != FORMAT;
                    let expected = if hdr {
                        DXGI_FORMAT_R16G16B16A16_FLOAT
                    } else {
                        DXGI_FORMAT_B8G8R8A8_UNORM
                    };
                    if desc.Format != expected
                        || desc.Width != size.Width as u32
                        || desc.Height != size.Height as u32
                    {
                        bail!("Unexpected WGC texture");
                    }
                    if self.texture.is_none() {
                        let target = crate::input::colour_surface(
                            gpu,
                            (desc.Width, desc.Height),
                            false,
                            self.pq,
                        )?;
                        if hdr {
                            self.mapper = Some(hdr::Mapper::new(gpu, &target)?);
                        }
                        self.texture = Some(target);
                    }
                    if let Some(mapper) = &self.mapper {
                        mapper.draw(gpu, &source);
                    } else {
                        gpu.context.CopyResource(
                            self.texture.as_ref().context("Capture surface")?,
                            &source,
                        );
                    }
                }
                self.received += 1;
                frame.Close()?;
            }
        }
        Ok(self.texture.as_ref())
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.pool.RemoveFrameArrived(self.arrival);
        let _ = self.session.Close();
        let _ = self.pool.Close();
        let _ = self.device.Close();
    }
}
