//! The STA owns one top-level Rust/Direct2D window. Workers communicate through
//! bounded queues and never access mutable presentation state.
mod input;
mod notice;
#[cfg(test)]
mod paint_test;
mod playback;
mod replies;
use super::*;
use silune_desktop::{
    platform,
    scene::{Frame, WindowOp},
    Access, App, Effect, Renderer,
};
use silune_studio::library::{stream::MediaGate, Job};
use std::cell::RefCell;
use std::sync::atomic::AtomicBool;
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};
const REPLY: u32 = WM_APP + 10;
const RESTORE: u32 = WM_APP + 11;
const QUIT: u32 = WM_APP + 12;

const ACTION: u32 = WM_APP + 13;
const VIDEO: u32 = WM_APP + 14;
const REDRAW: u32 = WM_APP + 15;
const TICK: usize = 11;
const DISMISS_NOTICE: usize = 12;
enum Work {
    Message(Value),
    Placement(placement::Placement),
}

struct Queue {
    profile: mpsc::SyncSender<Work>,
    media: mpsc::SyncSender<(u64, Value)>,
    clips: mpsc::SyncSender<Job>,
    updates: mpsc::SyncSender<(u64, Value)>,
    pending: Arc<AtomicBool>,
    pause: mpsc::SyncSender<(u64, u64)>,
    live: bool,
}
impl Queue {
    fn send(&self, seq: u64, data: Value) -> bool {
        match data["action"].as_str() {
            Some("clips") => self
                .clips
                .try_send(Job::Request(seq, data["request"].clone()))
                .is_ok(),
            Some("recording") => self.media.try_send((seq, data["request"].clone())).is_ok(),
            Some("pause") if data["enabled"] == true && self.live => self
                .pause
                .try_send((seq, data["connection"].as_u64().unwrap_or_default()))
                .is_ok(),
            Some("updates" | "distribution") => {
                if self.pending.swap(true, Ordering::AcqRel) {
                    false
                } else if self.updates.try_send((seq, data)).is_err() {
                    self.pending.store(false, Ordering::Release);
                    false
                } else {
                    true
                }
            }
            Some(action) if !action.is_empty() && action.len() <= 64 && action.is_ascii() => {
                self.profile.try_send(Work::Message(data)).is_ok()
            }
            _ => false,
        }
    }
}
struct WindowState {
    app: App,
    frame: Frame,
    renderer: Option<Renderer>,
    access: Access,
    player: playback::Panel,
    feedback: crate::sounds::Feedback,
    notice: Option<notice::Overlay>,
    clock: Instant,
    bus: Queue,
    results: replies::Receiver,
    original: Option<RECT>,
    lab_restore: Option<RECT>,
    lab_moving: bool,
    clip: Option<(i32, i32, i32)>,
    size: (i32, i32, u32),
    timer: Option<Instant>,
    redraw: bool,
    composed: bool,
    has_tray: bool,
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
    let Some(radius) = STATE.with_borrow_mut(|state| {
        let s = state.as_mut()?;
        let full = s.original.is_some() || s.lab_restore.is_some();
        let radius = if full { 0 } else { corner_radius(width, dpi) };
        let next = (width, height, radius);
        if s.clip == Some(next) {
            return None;
        }
        // SetWindowRgn can synchronously re-enter the window procedure.
        s.clip = Some(next);
        Some(radius)
    }) else {
        return;
    };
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
    let mut r = RECT::default();
    let visible = IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool();
    if GetClientRect(h, &mut r).is_err() {
        return;
    }
    if r.right > 0 && r.bottom > 0 && !IsIconic(h).as_bool() {
        clip_frame(h, r.right, r.bottom);
    }
    let dpi = GetDpiForWindow(h);
    change(h, |s| {
        if r.right > 0 && r.bottom > 0 {
            s.size = (r.right, r.bottom, dpi);
        }
        s.app.set_visible(visible);
        if !visible {
            s.renderer = None;
            s.frame = Frame::default();
            s.composed = false;
        }
    });
}
unsafe fn toggle_fullscreen(h: HWND) {
    let mut bounds = RECT::default();
    if GetWindowRect(h, &mut bounds).is_err() {
        return;
    }
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(
        MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST),
        &mut monitor,
    )
    .as_bool()
    {
        return;
    }
    let target = STATE.with_borrow_mut(|state| {
        let state = state.as_mut()?;
        Some(state.original.take().unwrap_or_else(|| {
            state.original = Some(bounds);
            monitor.rcMonitor
        }))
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
                if state.lab_restore.is_some() {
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
    if STATE.with_borrow(|slot| slot.as_ref().is_some_and(|s| s.lab_restore.is_some())) {
        let _ = lab_window(h, None);
        change(h, |s| s.app.display_closed());
    }
}

fn change(h: HWND, action: impl FnOnce(&mut WindowState)) {
    let wake = STATE.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(s) = slot.as_mut() else { return false };
        s.app.set_time(s.clock.elapsed().as_millis() as u64);
        action(s);
        !std::mem::replace(&mut s.redraw, true)
    });
    if wake {
        // SAFETY: arguments carry no borrowed or owned data.
        unsafe {
            let _ = PostMessageW(Some(h), REDRAW, WPARAM(0), LPARAM(0));
        }
    }
}
unsafe fn schedule(h: HWND) {
    STATE.with_borrow_mut(|slot| {
        let Some(s) = slot else { return };
        let wanted = s
            .app
            .next_delay()
            .map(|delay| Duration::from_millis(delay.max(10) as u64));
        let now = Instant::now();
        if let Some(old) = s.timer {
            if wanted.is_some_and(|after| old <= now + after) {
                return;
            }
            let _ = KillTimer(Some(h), TICK);
            s.timer = None;
        }
        if let Some(delay) = wanted {
            if SetTimer(Some(h), TICK, delay.as_millis() as u32, None) != 0 {
                s.timer = Some(now + delay);
            }
        }
    });
}
fn minimize_to_tray() -> bool {
    crate::tray::available()
        && STATE.with(|slot| {
            slot.try_borrow().ok().is_some_and(|s| {
                s.as_ref()
                    .is_some_and(|state| state.has_tray && state.app.minimize_to_tray())
            })
        })
}
unsafe fn window_command(h: HWND, op: WindowOp) {
    match op {
        WindowOp::Quit => {
            let _ = DestroyWindow(h);
        }
        WindowOp::Close => {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        WindowOp::Minimize => {
            let _ = ShowWindow(
                h,
                if minimize_to_tray() {
                    SW_HIDE
                } else {
                    SW_MINIMIZE
                },
            );
            resize(h);
        }
        WindowOp::Maximize => toggle_fullscreen(h),
        WindowOp::Hide => {
            // Keep a taskbar entry while Explorer is rebuilding its tray.
            let _ = ShowWindow(
                h,
                if crate::tray::available() {
                    SW_HIDE
                } else {
                    SW_MINIMIZE
                },
            );
            resize(h);
        }
        WindowOp::Drag => {
            let _ = ReleaseCapture();
            let _ = PostMessageW(
                Some(h),
                WM_SYSCOMMAND,
                WPARAM(SC_MOVE as usize + HTCAPTION as usize),
                LPARAM(0),
            );
        }
    }
}
unsafe fn dispatch_ready(h: HWND) {
    STATE.with_borrow_mut(|slot| {
        if let Some(s) = slot {
            s.redraw = false;
        }
    });
    // Release the state borrow before operations that may synchronously dispatch
    // another window message, including the clipboard and UI Automation.
    while let Some(effect) = STATE.with_borrow_mut(|slot| slot.as_mut()?.app.effect()) {
        match effect {
            Effect::SaveNotice(message) => {
                if GetForegroundWindow() == h {
                    change(h, |s| s.app.inline_save_notice(message));
                } else if !cfg!(test) && std::env::var_os("SILUNE_QUIET").is_none() {
                    // Do not hold a RefCell borrow while creating or removing windows.
                    let old = STATE.with_borrow_mut(|s| s.as_mut()?.notice.take());
                    drop(old);
                    if let Some(notice) = notice::Overlay::show(h, &message) {
                        STATE.with_borrow_mut(|s| {
                            if let Some(state) = s {
                                state.notice = Some(notice);
                            }
                        });
                    } else {
                        crate::tray::notify_global("Silune", &message, "INFO");
                    }
                }
            }
            Effect::Feedback(cue, volume) => STATE.with_borrow_mut(|slot| {
                if let Some(s) = slot {
                    s.feedback.play(cue, volume);
                }
            }),
            Effect::Request { seq, data } => {
                if data["action"] == "labDisplay" || data["action"] == "labRestore" {
                    let reply = lab_window(h, (data["action"] == "labDisplay").then_some(&data));
                    change(h, |s| s.app.reply(seq, reply));
                } else {
                    if !STATE
                        .with_borrow(|slot| slot.as_ref().is_some_and(|s| s.bus.send(seq, data)))
                    {
                        change(h, |s| {
                            s.app
                                .reply(seq, Err("Предыдущая операция ещё выполняется.".into()))
                        });
                    }
                }
            }
            Effect::Window(op) => {
                window_command(h, op);
                if op == WindowOp::Quit {
                    return;
                }
            }
            Effect::Paste => {
                if let Some(text) = platform::paste(h) {
                    change(h, |s| s.app.paste(&s.frame, &text));
                }
            }
            Effect::Clipboard(text) => {
                if !platform::copy(h, &text) {
                    change(h, |s| s.app.clipboard_error());
                }
            }
            Effect::Player(action) => change(h, |s| s.player.action(action, &mut s.app)),
        }
    }
    let (events, repaint) = STATE.with_borrow_mut(|slot| {
        let Some(s) = slot else {
            return (None, false);
        };
        if s.has_tray {
            crate::tray::media_state(h.0 as isize, &s.app);
        }
        if !s.app.is_dirty() || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return (None, false);
        }
        let (w, h, dpi) = s.size;
        s.frame = s.app.layout(w, h, dpi);
        s.composed = false;
        let events = s.access.update(&s.app, &s.frame);
        s.player.place(&s.frame);
        (events, true)
    });
    if let Some(events) = events {
        events.raise();
    }
    if repaint {
        let _ = InvalidateRect(Some(h), None, false);
    }
    schedule(h);
}
unsafe fn draw(h: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(h, &mut ps);
    let ok = STATE.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(s) = slot.as_mut() else { return false };
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return false;
        }
        let (w, h, _) = s.size;
        if w < 1 || h < 1 || s.frame.w < 1. {
            return false;
        }
        for _ in 0..2 {
            if s.renderer.is_none() {
                s.renderer = Renderer::new(w, h).ok();
                s.composed = false;
            }
            let Some(renderer) = s.renderer.as_mut() else {
                break;
            };
            if !s.composed {
                if renderer
                    .resize(w, h)
                    .and_then(|_| renderer.render(&s.frame))
                    .is_err()
                {
                    s.renderer = None;
                    continue;
                }
                s.composed = true;
            }
            s.player.draw(&s.frame, renderer);
            return renderer.copy_to(dc).is_ok();
        }
        false
    });
    if !ok {
        FillRect(dc, &ps.rcPaint, HBRUSH(GetStockObject(BLACK_BRUSH).0));
    }
    let _ = EndPaint(h, &ps);
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // The entire window is our client area. Prevent the system from
        // painting a second silver sizing frame during activation or resize.
        WM_NCCALCSIZE | WM_NCPAINT => return LRESULT(0),
        WM_NCACTIVATE => return DefWindowProcW(h, msg, wp, LPARAM(-1)),
        WM_GETMINMAXINFO => {
            if lp.0 != 0 {
                (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 362, y: 216 };
            }
            return LRESULT(0);
        }
        WM_SYSCOMMAND if wp.0 as u32 & 0xfff0 == SC_MINIMIZE && minimize_to_tray() => {
            window_command(h, WindowOp::Hide);
            return LRESULT(0);
        }
        WM_SIZE => {
            resize(h);
        }
        // WM_SHOWWINDOW arrives *before* WS_VISIBLE changes. Use the final
        // window position so the first show keeps the prepared frame.
        WM_WINDOWPOSCHANGED
            if lp.0 != 0
                && (*(lp.0 as *const WINDOWPOS)).flags.0 & (SWP_SHOWWINDOW | SWP_HIDEWINDOW).0
                    != 0 =>
        {
            resize(h);
        }
        WM_DPICHANGED if lp.0 != 0 => {
            if STATE.with_borrow(|slot| slot.as_ref().is_some_and(|s| s.lab_moving)) {
                return LRESULT(0);
            }
            let r = *(lp.0 as *const RECT);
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
        WM_DISPLAYCHANGE if !IsIconic(h).as_bool() => {
            cancel_lab_window(h);
        }
        WM_EXITSIZEMOVE if !IsIconic(h).as_bool() && !IsZoomed(h).as_bool() => {
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_ok() {
                let position = placement::Placement::from_window(
                    r,
                    windows::Win32::UI::HiDpi::GetDpiForWindow(h),
                );
                STATE.with_borrow(|slot| {
                    let Some(state) = slot else { return };
                    if state.original.is_none() && state.lab_restore.is_none() {
                        {
                            let tx = &state.bus.profile;
                            let _ = tx.try_send(Work::Placement(position));
                        }
                    }
                });
            }
        }

        WM_ERASEBKGND => return LRESULT(1),
        #[cfg(test)]
        paint_test::GESTURE => {
            paint_test::gesture(h, wp.0);
            return LRESULT(0);
        }
        WM_PAINT => {
            #[cfg(test)]
            let start = Instant::now();
            draw(h);
            #[cfg(test)]
            paint_test::paint(start);
            return LRESULT(0);
        }
        WM_GETOBJECT => {
            let result = STATE.with(|s| {
                let mut slot = s.try_borrow_mut().ok()?;
                let state = slot.as_mut()?;
                state.access.object(wp, lp, &state.app, &state.frame)
            });
            if let Some(obj) = result {
                return obj.into();
            }
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            if let Some(events) = STATE.with(|s| {
                s.try_borrow_mut()
                    .ok()?
                    .as_mut()?
                    .access
                    .window_focus(msg == WM_SETFOCUS)
            }) {
                events.raise();
            }
            if msg == WM_KILLFOCUS {
                change(h, |s| s.app.blur());
            }
        }
        WM_SETTINGCHANGE => change(h, |s| platform::preferences(&mut s.app)),
        crate::tray::SAVE_REPLAY => {
            change(h, |s| s.app.save_from_tray(wp.0 as u64));
            return LRESULT(0);
        }
        WM_CLOSE => {
            change(h, |s| s.app.request_close(false));
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == DISMISS_NOTICE => {
            let old = STATE.with_borrow_mut(|s| s.as_mut()?.notice.take());
            drop(old);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TICK => {
            let _ = KillTimer(Some(h), TICK);
            change(h, |s| {
                s.timer = None;
                s.app.advance(s.clock.elapsed().as_millis() as u64);
            });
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
            change(h, |s| {
                for _ in 0..96 {
                    let Ok(mut result) = s.results.try_recv() else {
                        break;
                    };
                    let seq = result["seq"].as_u64().unwrap_or_default();
                    if let Some(error) = result["error"].as_str() {
                        s.app.reply(seq, Err(error.into()));
                    } else {
                        s.app.reply(seq, Ok(result["data"].take()));
                    }
                }
            });
            return LRESULT(0);
        }
        ACTION => {
            change(h, |s| s.access.dispatch(&mut s.app, &s.frame));
            return LRESULT(0);
        }
        VIDEO => {
            change(h, |s| {
                if s.player.tick(&mut s.app) && s.frame.player.is_some() {
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        REDRAW => {
            dispatch_ready(h);
            return LRESULT(0);
        }
        _ => {
            if let Some(result) = input::handle(h, msg, wp, lp) {
                return result;
            }
        }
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
        let state = STATE.with_borrow_mut(Option::take);
        drop(state);
        CoUninitialize();
        result.map_err(|e| format!("Silune · Windows: {e}"))
    }
}
fn answer(tx: &replies::Sender, id: isize, seq: u64, result: Result<Value, String>) {
    let message = match result {
        Ok(value) => json!({"seq":seq,"data":value}),
        Err(e) => json!({"seq":seq,"error":e}),
    };
    if tx.push(message) {
        unsafe {
            let _ = PostMessageW(Some(hwnd(id)), REPLY, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe fn run(
    cfg: Config,
    link: Option<Link>,
    handle: Arc<AtomicIsize>,
    first_run: bool,
) -> anyhow::Result<()> {
    let instance: HINSTANCE = GetModuleHandleW(None)?.into();
    let class = w!("Silune.Native.1");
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
        None,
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
    // A second DWM outline is visible outside the custom frame on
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

    let media_gate = MediaGate::default();
    let player = playback::Panel::new(h, media_gate.clone());
    // Load persisted appearance before the first frame, including language
    // and motion preferences. The worker keeps ownership of future writes.
    let appearance = super::preferences::Preferences::load(&crate::paths::app_data_dir()).initial();
    let mut app = App::with_appearance(
        link.is_some(),
        &silune_desktop::system_locale(),
        appearance,
        first_run,
    );
    platform::preferences(&mut app);
    let dpi = GetDpiForWindow(h);
    let frame = app.layout(width, height, dpi);
    let mut renderer = Renderer::new(width, height)?;
    renderer.render(&frame)?;
    let access = Access::new(h, ACTION);
    let (respond, results) = replies::channel();
    let (send, requests) = mpsc::sync_channel::<Work>(24);

    let tray = link.is_some();
    // The device runner owns its existing icon. Standalone recording needs
    // neither the controller nor a background polling thread for its tray.
    let mut local_tray = if !tray && !cfg!(test) && std::env::var_os("SILUNE_QUIET").is_none() {
        crate::tray::Tray::new().ok()
    } else {
        None
    };
    let replies = respond.clone();
    let (media, media_rx) = mpsc::sync_channel::<(u64, Value)>(24);
    let media_replies = respond.clone();
    let (clips, clip_rx) = mpsc::sync_channel::<silune_studio::library::Job>(64);
    let index = clips.clone();
    let stop_index = clips.clone();
    let library_replies = respond.clone();
    let library = std::thread::Builder::new()
        .name("silune-clips".into())
        .spawn(move || {
            silune_studio::library::serve_with_window(
                &crate::paths::app_data_dir(),
                media_gate,
                clip_rx,
                id,
                move |seq, result| {
                    answer(&library_replies, id, seq, result);
                },
            );
        })?;
    let recorder = std::thread::Builder::new()
        .name("silune-media-control".into())
        .spawn(move || {
            silune_studio::ui::serve(
                &crate::paths::app_data_dir(),
                media_rx,
                index,
                move |seq, result| {
                    answer(&media_replies, id, seq, result);
                },
            );
        })?;
    let (updates, checks) = mpsc::sync_channel::<(u64, Value)>(1);
    let pending = Arc::new(AtomicBool::new(false));
    let busy = pending.clone();
    let update_thread = std::thread::Builder::new()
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

    let bus = Queue {
        profile: send,
        media,
        clips,
        updates,
        pending,
        pause: pause_tx,
        live: tray,
    };
    STATE.with_borrow_mut(|slot| {
        *slot = Some(WindowState {
            app,
            frame,
            clock: Instant::now(),
            bus,
            renderer: Some(renderer),
            access,
            player,
            feedback: Default::default(),
            notice: None,
            results,
            original: None,
            lab_restore: None,
            lab_moving: false,
            clip: None,
            size: (width, height, dpi),
            timer: None,
            redraw: false,
            composed: true,
            has_tray: tray || local_tray.is_some(),
        });
    });
    dispatch_ready(h);
    // The test harness, screen readers and launchers can discover a window
    // by caption before ShowWindow. Do not expose it while Direct2D and the
    // custom UI Automation provider are still being created.
    let _ = SetWindowTextW(h, w!("Silune"));
    let _ = ShowWindow(h, SW_SHOW);
    resize(h);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
        if let Some(local) = local_tray.as_mut() {
            if msg.message == REDRAW {
                let tip = STATE
                    .with_borrow(|slot| local.status_change(slot.as_ref()?.app.capture_badge().0));
                // Shell_NotifyIconW may synchronously dispatch window messages.
                if let Some(tip) = tip {
                    local.update_tooltip(&tip);
                }
            }
            match local.event() {
                Some(crate::tray::TrayCommand::ControlCenter) => signal(id, false),
                Some(crate::tray::TrayCommand::Exit) => {
                    signal(id, false);
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                None => {}
            }
        }
    }
    crate::tray::clear_media(id);
    drop(local_tray);
    handle.store(-1, Ordering::Release);
    // Drop queue senders and the AccessKit provider outside any RefCell borrow.
    let state = STATE.with_borrow_mut(Option::take);
    drop(state);
    let _ = recorder.join();
    let _ = stop_index.send(Job::Shutdown);
    let _ = library.join();
    let _ = worker.join();
    if let Some(priority) = emergency {
        let _ = priority.join();
    }
    let _ = update_thread.join();
    Ok(())
}
