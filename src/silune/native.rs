//! Single STA for the webview. No worker thread owns an HWND or COM interface.
use super::*;
use preferences::CompactSize;
use std::cell::RefCell;
use std::sync::atomic::AtomicBool;
use webview2_com::{
    CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::{
    core::{w, Interface, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::WindowsAndMessaging::*,
    },
};

// Only this in-memory document may access the native bridge.
const EDITOR_URL: &str = "https://silune.invalid/editor";
const EDITOR: &[u8] = include_bytes!("../../frontend/silune.html");
const REPLY: u32 = WM_APP + 10;
const RESTORE: u32 = WM_APP + 11;
const QUIT: u32 = WM_APP + 12;
const WINDOW: u32 = WM_APP + 13;
enum Work {
    Message(Value),
    Placement(placement::Placement),
}

struct WindowState {
    storage: Option<mpsc::SyncSender<Work>>,
    controller: ICoreWebView2Controller,
    web: ICoreWebView2,
    results: mpsc::Receiver<Value>,
    tray: bool,
    original: Option<RECT>,
    compact: Option<(RECT, Option<CompactSize>)>,
    lab_restore: Option<RECT>,
    lab_moving: bool,
    clip: Option<(i32, i32, i32)>,
}
thread_local! {static STATE: RefCell<Option<WindowState>> =const { RefCell::new(None) };}
fn hwnd(id: isize) -> HWND {
    HWND(id as _)
}
pub(super) fn signal(id: isize, quit: bool) {
    if id > 0 {
        unsafe {
            let _ = PostMessageW(
                Some(hwnd(id)),
                if quit { QUIT } else { RESTORE },
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}
// This is the outer radius in device-independent pixels, before content zoom.
fn corner_radius(width: i32, dpi: i32) -> i32 {
    let logical = (width * 96 + dpi / 2) / dpi;
    let radius = ((logical * 36 + 711) / 1422).clamp(22, 36);
    (radius * dpi + 48) / 96
}
unsafe fn clip_frame(h: HWND, width: i32, height: i32) {
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(h).max(96) as i32;
    let Some((radius, changed_mode, web)) = STATE.with_borrow_mut(|state| {
        let s = state.as_mut()?;
        let full = (s.original.is_some() || s.lab_restore.is_some()) && s.compact.is_none();
        let radius = if full { 0 } else { corner_radius(width, dpi) };
        let next = (width, height, radius);
        if s.clip == Some(next) {
            return None;
        }
        // SetWindowRgn can synchronously re-enter the window procedure.
        let previous = s.clip.replace(next);
        Some((
            radius,
            previous.is_some_and(|(_, _, r)| (r == 0) != full),
            s.web.clone(),
        ))
    }) else {
        return;
    };
    if changed_mode {
        let message = json!({"fullscreen":radius==0});
        let _ = web.PostWebMessageAsJson(&HSTRING::from(message.to_string()));
    }
    if radius == 0 {
        SetWindowRgn(h, None, true);
        return;
    }
    // GDI excludes the lower/right edges of round rectangles. Use an even
    // ellipse diameter so the four corner masks have matching scanlines.
    let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, radius * 2, radius * 2);
    if region.is_invalid() || SetWindowRgn(h, Some(region), true) == 0 {
        // Only a successful SetWindowRgn transfers ownership to the system.
        if !region.is_invalid() {
            let _ = DeleteObject(region.into());
        }
        STATE.with_borrow_mut(|slot| {
            if let Some(s) = slot.as_mut() {
                s.clip = None;
            }
        });
    }
}
unsafe fn resize(h: HWND) {
    let ctrl = STATE.with_borrow(|slot| slot.as_ref().map(|s| s.controller.clone()));
    if let Some(ctrl) = ctrl {
        let mut r = RECT::default();
        if GetClientRect(h, &mut r).is_ok() && r.right > 0 && r.bottom > 0 {
            if !IsIconic(h).as_bool() {
                clip_frame(h, r.right, r.bottom);
            }
            let _ = ctrl.SetBounds(r);
        }
        let _ = ctrl.SetIsVisible(IsVisible::test(h));
    }
}
struct IsVisible;
impl IsVisible {
    unsafe fn test(h: HWND) -> bool {
        IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool()
    }
}
/// The application and widget have independent geometries. Switching between
/// widget sizes must never replace the restore rectangle of the editor.
enum Presentation {
    Full,
    ToggleCompact(Option<CompactSize>),
    ResizeCompact(CompactSize),
    RefitCompact { suggested: Option<RECT>, snap: bool },
}

unsafe fn presentation(h: HWND, change: Presentation) {
    let mut bounds = RECT::default();
    if GetWindowRect(h, &mut bounds).is_err() {
        return;
    }
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let anchor = match &change {
        Presentation::RefitCompact {
            suggested: Some(r), ..
        } => *r,
        _ => bounds,
    };
    if !GetMonitorInfoW(
        MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST),
        &mut monitor,
    )
    .as_bool()
    {
        return;
    }
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(h);
    let target = STATE.with_borrow_mut(|state| {
        let state = state.as_mut()?;
        match change {
            Presentation::Full if state.compact.is_none() => {
                Some(state.original.take().unwrap_or_else(|| {
                    state.original = Some(bounds);
                    monitor.rcMonitor
                }))
            }
            Presentation::Full => None,
            Presentation::ToggleCompact(size) => {
                if let Some((previous, _)) = state.compact.take() {
                    return Some(previous);
                }
                let next = placement::widget_rect(anchor, monitor.rcWork, dpi, size, false)?;
                state.compact = Some((bounds, size));
                Some(next)
            }
            Presentation::ResizeCompact(size) => {
                let (_, active) = state.compact.as_mut()?;
                let next = placement::widget_rect(anchor, monitor.rcWork, dpi, Some(size), false)?;
                *active = Some(size);
                Some(next)
            }
            Presentation::RefitCompact { snap, .. } => {
                placement::widget_rect(anchor, monitor.rcWork, dpi, state.compact?.1, snap)
            }
        }
    });
    if let Some(r) = target {
        let _ = SetWindowPos(
            h,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}
// A Lab pattern temporarily covers one physical screen. Preserve the editor's
// own full-screen restore rectangle and never persist the temporary position.
unsafe fn lab_window(h: HWND, request: Option<&Value>) -> Result<Value, String> {
    const FAILED: &str = "Не удалось показать образец на выбранном экране.";
    let active = request.is_some();
    let target = if let Some(data) = request {
        let displays = crate::screen::primary_first(crate::screen::display_layout().ok_or(FAILED)?);
        let target = lab::display_target(data, &displays).ok_or(FAILED)?;
        let mut current = RECT::default();
        GetWindowRect(h, &mut current).map_err(|_| FAILED)?;
        STATE
            .with_borrow_mut(|slot| {
                let state = slot.as_mut()?;
                if state.compact.is_some() || state.lab_restore.is_some() {
                    return None;
                }
                state.lab_restore = Some(current);
                Some(())
            })
            .ok_or(FAILED)?;
        target
    } else {
        let Some(saved) = STATE.with_borrow_mut(|slot| slot.as_mut()?.lab_restore.take()) else {
            return Ok(json!({"active":false}));
        };
        if MonitorFromRect(&saved, MONITOR_DEFAULTTONULL).is_invalid() {
            // The original monitor may have been unplugged during a test.
            let mut monitor = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(
                MonitorFromRect(&saved, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
            .as_bool()
            {
                STATE.with_borrow_mut(|slot| {
                    if let Some(state) = slot {
                        state.original = None;
                    }
                });
                monitor.rcWork
            } else {
                saved
            }
        } else {
            saved
        }
    };
    // SetWindowPos may synchronously dispatch WM_DPICHANGED. The target is
    // already in physical pixels, so do not apply a second suggested resize.
    STATE
        .with_borrow_mut(|slot| {
            slot.as_mut()?.lab_moving = true;
            Some(())
        })
        .ok_or(FAILED)?;
    let moved = SetWindowPos(
        h,
        None,
        target.left,
        target.top,
        target.right - target.left,
        target.bottom - target.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    STATE.with_borrow_mut(|slot| {
        if let Some(state) = slot {
            state.lab_moving = false;
            if moved.is_err() {
                state.lab_restore = (!active).then_some(target);
            }
        }
    });
    resize(h);
    moved.map_err(|_| FAILED)?;
    Ok(json!({"active":active}))
}

unsafe fn cancel_lab_window(h: HWND) {
    let web = STATE.with_borrow(|slot| {
        let s = slot.as_ref()?;
        s.lab_restore.map(|_| s.web.clone())
    });
    if let Some(web) = web {
        let _ = lab_window(h, None);
        let _ = web.PostWebMessageAsJson(&HSTRING::from(r#"{"labDisplayClosed":true}"#));
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // The entire window is our client area. Prevent the system from
        // painting a second silver sizing frame during activation or resize.
        WM_NCCALCSIZE | WM_NCPAINT => return LRESULT(0),
        WM_NCACTIVATE => return DefWindowProcW(h, msg, wp, LPARAM(-1)),
        WM_GETMINMAXINFO => {
            if lp.0 != 0 {
                let widget =
                    STATE.with_borrow(|slot| slot.as_ref().is_some_and(|s| s.compact.is_some()));
                (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = if widget {
                    POINT { x: 1, y: 1 }
                } else {
                    POINT { x: 362, y: 216 }
                };
            }
            return LRESULT(0);
        }
        WM_SIZE | WM_SHOWWINDOW => {
            resize(h);
        }
        WM_DPICHANGED if lp.0 != 0 => {
            if STATE.with_borrow(|slot| slot.as_ref().is_some_and(|s| s.lab_moving)) {
                return LRESULT(0);
            }
            let r = *(lp.0 as *const RECT);
            if STATE.with_borrow(|slot| slot.as_ref().is_some_and(|s| s.compact.is_some())) {
                presentation(
                    h,
                    Presentation::RefitCompact {
                        suggested: Some(r),
                        snap: false,
                    },
                );
                return LRESULT(0);
            }
            let _ = SetWindowPos(
                h,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE if !IsIconic(h).as_bool() => {
            if msg == WM_DISPLAYCHANGE {
                cancel_lab_window(h);
            }
            if STATE.with_borrow(|slot| slot.as_ref().is_some_and(|s| s.compact.is_some())) {
                presentation(
                    h,
                    Presentation::RefitCompact {
                        suggested: None,
                        snap: false,
                    },
                );
            }
        }
        WM_EXITSIZEMOVE if !IsIconic(h).as_bool() && !IsZoomed(h).as_bool() => {
            if STATE.with_borrow(|slot| slot.as_ref().is_some_and(|s| s.compact.is_some())) {
                presentation(
                    h,
                    Presentation::RefitCompact {
                        suggested: None,
                        snap: true,
                    },
                );
                return LRESULT(0);
            }
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_ok() {
                let position = placement::Placement::from_window(
                    r,
                    windows::Win32::UI::HiDpi::GetDpiForWindow(h),
                );
                STATE.with_borrow(|slot| {
                    let Some(state) = slot else { return };
                    if state.original.is_none()
                        && state.compact.is_none()
                        && state.lab_restore.is_none()
                    {
                        if let Some(tx) = &state.storage {
                            let _ = tx.try_send(Work::Placement(position));
                        }
                    }
                });
            }
        }
        WM_CLOSE => {
            cancel_lab_window(h);
            let tray = STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.tray));
            if tray {
                let _ = ShowWindow(h, SW_HIDE);
                resize(h);
            } else {
                let _ = DestroyWindow(h);
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        QUIT => {
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        RESTORE => {
            let _ = ShowWindow(
                h,
                if IsIconic(h).as_bool() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            resize(h);
            let _ = SetForegroundWindow(h);
            return LRESULT(0);
        }
        REPLY => {
            while let Some((web, reply)) = STATE.with_borrow(|s| {
                let s = s.as_ref()?;
                Some((s.web.clone(), s.results.try_recv().ok()?))
            }) {
                let _ = web.PostWebMessageAsJson(&HSTRING::from(reply.to_string()));
            }
            return LRESULT(0);
        }
        WINDOW => {
            if wp.0 != 0
                && STATE.with_borrow(|slot| slot.as_ref().is_some_and(|s| s.lab_restore.is_some()))
            {
                return LRESULT(0);
            }
            match wp.0 {
                1 => {
                    let _ = ShowWindow(h, SW_MINIMIZE);
                }
                2 => presentation(h, Presentation::Full),
                3 | 8 => {
                    let size = match lp.0 {
                        1 => Some(CompactSize::Nano),
                        2 => Some(CompactSize::Mini),
                        3 => Some(CompactSize::Compact),
                        _ => None,
                    };
                    if wp.0 == 3 {
                        presentation(h, Presentation::ToggleCompact(size));
                    } else if let Some(size) = size {
                        presentation(h, Presentation::ResizeCompact(size));
                    }
                }
                4 | 5 => {
                    let _ = SetWindowPos(
                        h,
                        Some(if wp.0 == 4 {
                            HWND_TOPMOST
                        } else {
                            HWND_NOTOPMOST
                        }),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                6 => {
                    if STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.original.is_some())) {
                        presentation(h, Presentation::Full);
                    }
                }
                7 => {
                    if STATE.with_borrow(|slot| slot.as_ref().is_some_and(|s| s.compact.is_some()))
                    {
                        return LRESULT(0);
                    }
                    let _ = PostMessageW(
                        Some(h),
                        WM_SYSCOMMAND,
                        WPARAM(SC_SIZE as usize + lp.0 as usize),
                        LPARAM(0),
                    );
                }
                0 => {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                _ => {}
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

pub(super) fn show(
    cfg: Config,
    link: Option<Link>,
    handle: Arc<AtomicIsize>,
    first_run: bool,
) -> Result<(), String> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        let result = run(cfg, link, handle, first_run);
        STATE.with_borrow_mut(|slot| {
            if let Some(s) = slot.take() {
                let _ = s.controller.Close();
            }
        });
        CoUninitialize();
        result.map_err(|e| format!("Silune · WebView2: {e}"))
    }
}
fn answer(tx: &mpsc::Sender<Value>, id: isize, seq: u64, result: Result<Value, String>) {
    let message = match result {
        Ok(value) => json!({"seq":seq,"data":value}),
        Err(e) => json!({"seq":seq,"error":e}),
    };
    if tx.send(message).is_ok() {
        unsafe {
            let _ = PostMessageW(Some(hwnd(id)), REPLY, WPARAM(0), LPARAM(0));
        }
    }
}
fn valid_lab_export(uri: &str, filename: &str) -> bool {
    let ext = std::path::Path::new(filename)
        .extension()
        .and_then(|v| v.to_str());
    uri.starts_with("blob:https://silune.invalid/")
        && matches!(ext, Some("csv" | "png" | "json" | "pdf"))
}
unsafe fn run(
    cfg: Config,
    link: Option<Link>,
    handle: Arc<AtomicIsize>,
    first_run: bool,
) -> anyhow::Result<()> {
    let instance: HINSTANCE = GetModuleHandleW(None)?.into();
    let class = w!("Silune.WebView2.1");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        lpszClassName: class,
        hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
        ..Default::default()
    };
    RegisterClassW(&wc);
    crate::screen::set_dpi_aware();
    let mut work = RECT::default();
    SystemParametersInfoW(
        SPI_GETWORKAREA,
        0,
        Some((&mut work as *mut RECT).cast()),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    )?;
    let (wmax, hmax) = (work.right - work.left, work.bottom - work.top);
    let scale = ((wmax - 48) as f64 / 888.)
        .min((hmax - 48) as f64 / 576.)
        .min(crate::screen::dpi_scale());
    let (width, height) = ((888. * scale) as i32, (576. * scale) as i32);
    let mut x = work.left + (wmax - width) / 2;
    let mut y = work.top + (hmax - height) / 2;
    let (mut width, mut height) = (width, height);
    if let Some(saved) = placement::Placement::restore(&crate::paths::app_data_dir()) {
        x = saved.left;
        y = saved.top;
        width = saved.right - x;
        height = saved.bottom - y;
    }
    let h = CreateWindowExW(
        WS_EX_APPWINDOW,
        class,
        w!("Silune"),
        WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_CLIPCHILDREN,
        x,
        y,
        width,
        height,
        None,
        None,
        Some(instance),
        None,
    )?;
    // A second DWM outline is visible outside the silver webview stroke on
    // Windows 11. Older Windows versions simply ignore these optional hints.
    for (attr, value) in [
        (DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE),
        (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0 as u32),
    ] {
        let _ = DwmSetWindowAttribute(h, attr, (&value as *const u32).cast(), 4);
    }
    let id = h.0 as isize;
    if handle
        .compare_exchange(0, id, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        let _ = DestroyWindow(h);
        return Ok(());
    }
    let dir = HSTRING::from(
        crate::paths::app_data_dir()
            .join("SiluneWebView")
            .as_os_str(),
    );
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| {
            // The first appearance of new controls stalled the GPU raster worker
            // on Windows. Use CPU raster only in this WebView2 profile, while
            // keeping compositing available for transform/opacity animations.
            let options = webview2_com::CoreWebView2EnvironmentOptions::default();
            // The options are local and have not yet been shared with WebView2.
            options.set_additional_browser_arguments("--disable-gpu-rasterization".into());
            let options: ICoreWebView2EnvironmentOptions = options.into();
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &dir, &options, &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |err, env| {
            err?;
            let _ = tx.send(env);
            Ok(())
        }),
    )?;
    let env = rx
        .recv()?
        .ok_or_else(|| anyhow::anyhow!("WebView2 Runtime отсутствует"))?;
    let (tx, rx) = mpsc::channel();
    let resources = env.clone();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| {
            env.CreateCoreWebView2Controller(h, &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |err, ctrl| {
            err?;
            let _ = tx.send(ctrl);
            Ok(())
        }),
    )?;
    let controller = rx
        .recv()?
        .ok_or_else(|| anyhow::anyhow!("Контроллер WebView2 недоступен"))?;
    let web = controller.CoreWebView2()?;
    let settings = web.Settings()?;
    settings.SetAreDevToolsEnabled(false)?;
    settings.SetAreDefaultContextMenusEnabled(false)?;
    settings.SetIsZoomControlEnabled(false)?;
    settings.SetAreHostObjectsAllowed(false)?;
    if let Ok(s) = settings.cast::<ICoreWebView2Settings3>() {
        s.SetAreBrowserAcceleratorKeysEnabled(false)?;
    }
    if let Ok(s) = settings.cast::<ICoreWebView2Settings9>() {
        s.SetIsNonClientRegionSupportEnabled(true)?;
    }
    if let Ok(c) = controller.cast::<ICoreWebView2Controller2>() {
        let _ = c.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
            A: 0,
            R: 0,
            G: 0,
            B: 0,
        });
    }
    let mut token = 0;
    // NavigateToString rejects large UTF-16 documents. Stream the bundled editor
    // directly from the executable, without a loopback server or writable UI files.
    // Unknown HTTP(S) requests never fall through to the network.
    for pattern in [w!("https://*"), w!("http://*")] {
        web.AddWebResourceRequestedFilter(pattern, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
    }
    web.add_WebResourceRequested(
        &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {return Ok(())};
            let mut uri = PWSTR::null();
            args.Request()?.Uri(&mut uri)?;
            let local = CoTaskMemPWSTR::from(uri).to_string() == EDITOR_URL;
            let response = if local {
                // SHCreateMemStream copies the immutable resource and owns its cursor.
                let input = windows::Win32::UI::Shell::SHCreateMemStream(Some(EDITOR))
                    .ok_or_else(|| windows::core::Error::from_hresult(E_OUTOFMEMORY))?;
                resources.CreateWebResourceResponse(&input,200,w!("OK"),w!("Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff"))?
            } else {
                resources.CreateWebResourceResponse(None,403,w!("Forbidden"),w!("Cache-Control: no-store"))?
            };
            args.SetResponse(&response)
        })), &mut token
    )?;
    let first = std::cell::Cell::new(true);
    web.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                if CoTaskMemPWSTR::from(uri).to_string() != EDITOR_URL || !first.replace(false) {
                    args.SetCancel(true)?;
                }
            }
            Ok(())
        })),
        &mut token,
    )?;
    web.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
            if let Some(args) = args {
                args.SetHandled(true)?;
            }
            Ok(())
        })),
        &mut token,
    )?;
    // Keep WebView2's own download UI and path selection. Do not give the
    // embedded page an arbitrary file-writing primitive through the bridge.
    let mut download_token = 0;
    let downloads = web.cast::<ICoreWebView2_4>().ok();
    if let Some(api) = &downloads {
        api.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                args.SetCancel(true)?;
                let mut uri = PWSTR::null();
                args.DownloadOperation()?.Uri(&mut uri)?;
                let uri = CoTaskMemPWSTR::from(uri).to_string();
                let mut name = PWSTR::null();
                args.ResultFilePath(&mut name)?;
                let filename = CoTaskMemPWSTR::from(name).to_string();
                if valid_lab_export(&uri, &filename) {
                    args.SetHandled(false)?;
                    args.SetCancel(false)?;
                }
                Ok(())
            })),
            &mut download_token,
        )?;
    }
    let (respond, results) = mpsc::channel();
    let (send, requests) = mpsc::sync_channel::<Work>(24);
    let storage = Some(send.clone());
    let tray = link.is_some();
    let replies = respond.clone();
    let (updates, checks) = mpsc::sync_channel::<(u64, Value)>(1);
    let pending = Arc::new(AtomicBool::new(false));
    let busy = pending.clone();
    std::thread::Builder::new()
        .name("silune-release".into())
        .spawn(move || {
            while let Ok((seq, request)) = checks.recv() {
                let result = if request["action"] == "distribution" {
                    Ok(crate::distribution::execute(&request))
                } else {
                    crate::update_check::check_latest()
                        .map(|r| json!({"version":r.map(|info|info.version)}))
                };
                busy.store(false, Ordering::Release);
                answer(&replies, id, seq, result);
            }
        })?;
    let replies = respond.clone();
    // A user pause goes straight to the priority queue even while the profile
    // worker compresses a support archive or waits for disk I/O.
    let (pause_tx, pause_rx) = mpsc::sync_channel::<(u64, u64)>(1);
    let emergency = if let Some(priority) = link.clone() {
        let reply = respond.clone();
        Some(
            std::thread::Builder::new()
                .name("silune-pause".into())
                .spawn(move || {
                    while let Ok((seq, connection)) = pause_rx.recv() {
                        let result = priority.send(Command::Pause(true, seq, connection));
                        answer(&reply, id, seq, result);
                    }
                })?,
        )
    } else {
        drop(pause_rx);
        None
    };
    let worker = std::thread::Builder::new()
        .name("silune-profile".into())
        .spawn(move || {
            let mut backend = Backend {
                base: cfg,
                live: link,
                probes: probe::ProbeHistory::default(),
                first_run,
            };
            while let Ok(job) = requests.recv() {
                match job {
                    Work::Placement(position) => {
                        let _ = position.save(&crate::paths::app_data_dir());
                    }
                    Work::Message(data) => {
                        let seq = data["seq"].as_u64().unwrap_or_default();
                        answer(&replies, id, seq, backend.execute(&data));
                    }
                }
            }
        })?;
    web.add_WebMessageReceived(
        &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut value = PWSTR::null();
            let mut source = PWSTR::null();
            args.Source(&mut source)?;
            if CoTaskMemPWSTR::from(source).to_string() != EDITOR_URL {
                return Ok(());
            }
            args.WebMessageAsJson(&mut value)?;
            let text = CoTaskMemPWSTR::from(value).to_string();
            let (seq, data) = match protocol::decode(&text) {
                Some(protocol::Message::Frame(op, edge)) => {
                    let _ = PostMessageW(Some(h), WINDOW, WPARAM(op), LPARAM(edge));
                    return Ok(());
                }
                Some(protocol::Message::Request { seq, data }) => (seq, data),
                None => return Ok(()),
            };
            if data["action"] == "labDisplay" || data["action"] == "labRestore" {
                let request = (data["action"] == "labDisplay").then_some(&data);
                answer(&respond, id, seq, lab_window(h, request));
                return Ok(());
            }
            let queued = if data["action"] == "pause" && data["enabled"] == true && tray {
                pause_tx
                    .try_send((seq, data["connection"].as_u64().unwrap_or_default()))
                    .is_ok()
            } else if data["action"] == "updates" || data["action"] == "distribution" {
                if pending.swap(true, Ordering::AcqRel) {
                    false
                } else if updates.try_send((seq, data)).is_ok() {
                    true
                } else {
                    pending.store(false, Ordering::Release);
                    false
                }
            } else {
                send.try_send(Work::Message(data)).is_ok()
            };
            if !queued {
                answer(
                    &respond,
                    id,
                    seq,
                    Err("Предыдущая операция ещё выполняется.".into()),
                );
            }
            Ok(())
        })),
        &mut token,
    )?;
    web.Navigate(&HSTRING::from(EDITOR_URL))?;
    STATE.with_borrow_mut(|slot| {
        *slot = Some(WindowState {
            storage,
            controller: controller.clone(),
            web: web.clone(),
            results,
            tray,
            original: None,
            compact: None,
            lab_restore: None,
            lab_moving: false,
            clip: None,
        })
    });
    resize(h);
    let _ = ShowWindow(h, SW_SHOW);
    resize(h);
    let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let _ = web.remove_WebMessageReceived(token);
    if let Some(api) = downloads {
        let _ = api.remove_DownloadStarting(download_token);
    }
    handle.store(-1, Ordering::Release);
    STATE.with_borrow_mut(|slot| {
        if let Some(state) = slot.as_mut() {
            state.storage.take();
        }
    });
    let _ = worker.join();
    if let Some(emergency) = emergency {
        let _ = emergency.join();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn downloads_require_local_blobs_and_expected_extensions() {
        for ext in ["pdf", "json", "csv", "png"] {
            assert!(valid_lab_export(
                "blob:https://silune.invalid/id",
                &format!("Silune-Lab.{ext}")
            ));
        }
        assert!(!valid_lab_export(
            "blob:https://silune.invalid/id",
            "Silune-Lab.csv.exe"
        ));
        assert!(!valid_lab_export(
            "blob:https://unrelated.invalid/x",
            "Silune-Lab.csv"
        ));
        assert!(!valid_lab_export("https://example.com", "Silune-Lab.png"));
        assert!(!valid_lab_export("file:///data", "Silune-Lab.pdf"));
    }
}
