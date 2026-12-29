//! Native Win32 controls provide tab order, keyboard activation and
//! accessibility names. The model lives outside reentrant Win32 callbacks.
use super::{
    actions,
    canvas::Canvas,
    model::{Control, Model, CONTROLS},
    paint,
};
use anyhow::{bail, ensure, Context, Result};
use std::{
    cell::{Cell, RefCell},
    path::Path,
};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::*,
        Globalization::GetUserDefaultUILanguage,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::{
            Accessibility::*,
            Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED, WM_MOUSELEAVE},
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
};

const ACTION: u32 = WM_APP + 10;
const HOVER: u32 = WM_APP + 11;
const SCALE: u32 = WM_APP + 12;
const CLASS: PCWSTR = w!("Silune.Capture.Panel");
thread_local! {
    static CANVAS:RefCell<Option<Canvas>>=const{RefCell::new(None)};
    static TRACKING:Cell<usize>=const{Cell::new(0)};
}

unsafe extern "system" fn button(
    w: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    parent: usize,
) -> LRESULT {
    // SAFETY: installed only on our child buttons. The subclass does not
    // retain pointers to a Rust object or send input to any other window.
    unsafe {
        let owner = HWND(parent as _);
        if msg == WM_MOUSEMOVE && TRACKING.with(|v| v.replace(id)) != id {
            let mut leave = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: w,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut leave);
            let _ = PostMessageW(Some(owner), HOVER, WPARAM(id), LPARAM(0));
        } else if msg == WM_MOUSELEAVE && TRACKING.with(|v| v.get()) == id {
            TRACKING.with(|v| v.set(0));
            let _ = PostMessageW(Some(owner), HOVER, WPARAM(0), LPARAM(0));
        } else if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(w, Some(button), id);
        }
        DefSubclassProc(w, msg, wp, lp)
    }
}

unsafe extern "system" fn window(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: all pointers come from documented Win32 messages and are
    // used within the callback only. State transitions run in the outer loop.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(w, &mut ps);
                CANVAS.with(|slot| {
                    if let Ok(canvas) = slot.try_borrow() {
                        if let Some(c) = canvas.as_ref() {
                            c.copy(dc, c.size);
                        }
                    }
                });
                let _ = EndPaint(w, &ps);
                LRESULT(0)
            }
            WM_DRAWITEM if lp.0 != 0 => {
                let draw = &*(lp.0 as *const DRAWITEMSTRUCT);
                if Control::from_id(draw.CtlID as usize).is_none() {
                    return LRESULT(0);
                }
                let mut pos = [POINT::default()];
                MapWindowPoints(Some(draw.hwndItem), Some(w), &mut pos);
                let mut r = draw.rcItem;
                let _ = OffsetRect(&mut r, pos[0].x, pos[0].y);
                CANVAS.with(|slot| {
                    if let Ok(canvas) = slot.try_borrow() {
                        if let Some(c) = canvas.as_ref() {
                            c.copy(draw.hDC, r);
                        }
                    }
                });
                if draw.itemState.0 & ODS_FOCUS.0 != 0 || draw.itemState.0 & ODS_SELECTED.0 != 0 {
                    let mut focus = draw.rcItem;
                    let delta = if draw.itemState.0 & ODS_SELECTED.0 != 0 {
                        5
                    } else {
                        2
                    };
                    let _ = InflateRect(&mut focus, -delta, -delta);
                    let _ = DrawFocusRect(draw.hDC, &focus);
                }
                LRESULT(1)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_LBUTTONDOWN => {
                let y = ((lp.0 >> 16) as i16) as i32;
                if y >= 0 && y < ((GetDpiForWindow(w) * 44 / 96) as i32) {
                    let _ = ReleaseCapture();
                    SendMessageW(
                        w,
                        WM_NCLBUTTONDOWN,
                        Some(WPARAM(HTCAPTION as usize)),
                        Some(LPARAM(0)),
                    );
                }
                LRESULT(0)
            }
            WM_DPICHANGED | WM_SETTINGCHANGE => {
                let _ = PostMessageW(Some(w), SCALE, WPARAM(0), LPARAM(0));
                LRESULT(0)
            }
            WM_CLOSE | WM_COMMAND => {
                let id = if msg == WM_CLOSE {
                    Control::Close as usize
                } else {
                    wp.0 & 65535
                };
                if msg == WM_CLOSE || wp.0 >> 16 == BN_CLICKED as usize {
                    let _ = PostMessageW(Some(w), ACTION, WPARAM(id), LPARAM(0));
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(w, msg, wp, lp),
        }
    }
}

struct Panel(HWND);
impl Drop for Panel {
    fn drop(&mut self) {
        // SAFETY: this STA owns the window and its button children.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
        CANVAS.with(|slot| slot.take());
        // SAFETY: balance this thread's successful CoInitializeEx.
        unsafe {
            CoUninitialize();
        }
    }
}

fn create(hidden: bool) -> Result<Panel> {
    // SAFETY: initialization runs before creating any UI on this thread.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = if hidden {
            w!("Silune.Capture.UiFixture")
        } else {
            CLASS
        };
        let icon =
            LoadIconW(Some(instance), PCWSTR(std::ptr::without_provenance(1))).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window),
            hInstance: instance,
            lpszClassName: class,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        ensure!(RegisterClassW(&wc) != 0, "Studio registration failed");
        let w = CreateWindowExW(
            if hidden {
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
            } else {
                WS_EX_APPWINDOW
            },
            class,
            w!("Silune Studio"),
            WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN,
            0,
            0,
            440,
            504,
            None,
            None,
            Some(instance),
            None,
        )?;
        let panel = Panel(w);
        for (attr, v) in [
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0),
            (DWMWA_USE_IMMERSIVE_DARK_MODE, 1),
        ] {
            let _ = DwmSetWindowAttribute(w, attr, std::ptr::addr_of!(v).cast(), 4);
        }
        for c in CONTROLS {
            let child = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("BUTTON"),
                None,
                WS_CHILD | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                0,
                0,
                1,
                1,
                Some(w),
                Some(HMENU(c as usize as _)),
                Some(instance),
                None,
            )?;
            SetWindowSubclass(child, Some(button), c as usize, w.0 as usize).ok()?;
        }
        Ok(panel)
    }
}

fn options(dir: &Path) -> (bool, bool) {
    let file = dir.join("silune-ui.json");
    let prefs = file
        .metadata()
        .ok()
        .filter(|m| m.len() <= 8192)
        .and_then(|_| std::fs::read(file).ok())
        .and_then(|v| serde_json::from_slice::<serde_json::Value>(&v).ok())
        .unwrap_or_default();
    let ru = match prefs["lang"].as_str() {
        Some("ru") => true,
        // SAFETY: reads the user's UI language without changing preferences.
        Some("auto") | None => unsafe { GetUserDefaultUILanguage() & 0x3ff == 0x19 },
        _ => false,
    };
    (ru, !prefs["opaque"].as_bool().unwrap_or(false))
}

fn glass_supported() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: contrast has the documented length and is written only during this call.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some(std::ptr::addr_of_mut!(contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    !contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
}

fn resize(w: HWND, expanded: bool, glass: bool, center: bool) -> Result<()> {
    // SAFETY: work area metrics refer to the monitor nearest our window.
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut info).ok()?;
        let area = info.rcWork;
        let (aw, ah) = (area.right - area.left, area.bottom - area.top);
        let dpi = GetDpiForWindow(w).max(96) as f32 / 96.;
        let scale = (dpi * if expanded { 1.25 } else { 1. })
            .min((aw - 12) as f32 / paint::WIDTH)
            .min((ah - 12) as f32 / paint::HEIGHT);
        let (width, height) = (
            (paint::WIDTH * scale).round() as i32,
            (paint::HEIGHT * scale).round() as i32,
        );
        let canvas = Canvas::new(width, height, scale, glass && glass_supported())?;
        let mut old = RECT::default();
        GetWindowRect(w, &mut old)?;
        let (x, y) = if center {
            (area.left + (aw - width) / 2, area.top + (ah - height) / 2)
        } else {
            (
                old.left.clamp(area.left, area.right - width),
                old.top.clamp(area.top, area.bottom - height),
            )
        };
        CANVAS.with(|slot| slot.replace(Some(canvas)));
        SetWindowPos(w, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE)?;
    }
    Ok(())
}

fn render(w: HWND, m: &Model, hover: Option<Control>, layout: bool) -> Result<()> {
    let scale = CANVAS.with(|slot| -> Result<f32> {
        let mut canvas = slot.borrow_mut();
        let c = canvas.as_mut().context("Studio renderer unavailable")?;
        paint::draw(c, m, hover)?;
        Ok(c.scale)
    })?;
    // SAFETY: native control names and focus states are updated only after
    // releasing the canvas borrow, as USER32 can synchronously ask to paint.
    unsafe {
        if layout {
            for c in CONTROLS {
                let b = GetDlgItem(Some(w), c as i32)?;
                SetWindowTextW(b, &HSTRING::from(m.label(c)))?;
                let _ = EnableWindow(b, m.available(c));
                if c == Control::Pause && !m.active() {
                    let _ = ShowWindow(b, SW_HIDE);
                    continue;
                }
                let r = c.area(m.active()).px(scale);
                SetWindowPos(
                    b,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_SHOWWINDOW | SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
            }
        }
        let _ = RedrawWindow(Some(w), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
    Ok(())
}

pub fn run(dir: &Path) -> Result<()> {
    // SAFETY: a second launch restores the existing panel rather than
    // creating duplicate hotkeys, audio subscriptions or encoder workers.
    unsafe {
        if let Ok(existing) = FindWindowW(CLASS, None) {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
            return Ok(());
        }
    }
    let panel = create(false)?;
    let w = panel.0;
    let (ru, glass) = options(dir);
    let mut m = Model::new(dir, ru)?;
    let mut keys = super::keys::Keys::new(w);
    if let Err(e) = keys.set(m.prefs.shortcuts) {
        m.prefs.shortcuts = super::keys::Set::Off;
        m.fail(format!(
            "{} · {e}",
            m.tr("Сочетание занято", "Shortcut unavailable")
        ));
    }
    resize(w, false, glass, true)?;
    render(w, &m, None, true)?;
    let mut hover = None;
    let mut timer = false;
    // SAFETY: the GUI loop is bound to the creating thread. Custom actions
    // are handled outside window procedures to avoid reentrant borrows.
    unsafe {
        let _ = ShowWindow(w, SW_NORMAL);
        let mut msg = MSG::default();
        loop {
            let rc = GetMessageW(&mut msg, None, 0, 0).0;
            if rc == 0 {
                break;
            }
            ensure!(rc > 0, "Studio message loop failed");
            let mut layout = false;
            match msg.message {
                ACTION if msg.hwnd == w => {
                    if let Some(c) = Control::from_id(msg.wParam.0) {
                        if let Err(e) = actions::activate(&mut m, w, c, &mut keys) {
                            m.fail(format!("{e:#}"));
                        }
                        if c == Control::Expand {
                            resize(w, m.expanded, glass, false)?;
                        }
                        layout = true;
                    }
                }
                WM_HOTKEY if msg.hwnd == w => {
                    if let Some(c) = keys.action(msg.wParam.0) {
                        // Never open a popup or steal focus from the game.
                        if m.source.is_some() && m.available(c) {
                            if let Err(e) = actions::activate(&mut m, w, c, &mut keys) {
                                m.fail(format!("{e:#}"));
                            }
                            layout = true;
                        }
                    }
                }
                HOVER if msg.hwnd == w => {
                    hover = Control::from_id(msg.wParam.0);
                }
                SCALE if msg.hwnd == w => {
                    resize(w, m.expanded, glass, false)?;
                    layout = true;
                }
                WM_TIMER if msg.hwnd == w && msg.wParam.0 == 1 => {
                    let before = (
                        m.client.is_some(),
                        m.pending,
                        m.stats.paused,
                        m.photo.is_some(),
                    );
                    let mut changed = false;
                    loop {
                        match m.poll() {
                            Ok(true) => changed = true,
                            Ok(false) => break,
                            Err(e) => {
                                m.fail(format!("{e:#}"));
                                changed = true;
                                break;
                            }
                        }
                    }
                    if !changed {
                        continue;
                    }
                    layout = before
                        != (
                            m.client.is_some(),
                            m.pending,
                            m.stats.paused,
                            m.photo.is_some(),
                        );
                    if !layout && IsIconic(w).as_bool() {
                        continue;
                    }
                }
                WM_KEYDOWN if msg.wParam.0 == VK_TAB.0 as usize => {
                    let reverse = GetKeyState(VK_SHIFT.0 as i32) < 0;
                    let next = GetNextDlgTabItem(w, Some(GetFocus()), reverse)?;
                    let _ = SetFocus(Some(next));
                    continue;
                }
                WM_KEYDOWN if msg.wParam.0 == VK_RETURN.0 as usize => {
                    let id = GetDlgCtrlID(GetFocus());
                    if id > 0 {
                        let _ = PostMessageW(Some(w), ACTION, WPARAM(id as usize), LPARAM(0));
                    }
                    continue;
                }
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    continue;
                }
            }
            if m.closing && !m.busy() {
                break;
            }
            if timer != m.busy() {
                timer = m.busy();
                if timer {
                    if SetTimer(Some(w), 1, 60, None) == 0 {
                        bail!("Cannot monitor recording");
                    }
                } else {
                    let _ = KillTimer(Some(w), 1);
                }
            }
            render(w, &m, hover, layout)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_buttons_match_layout_and_accessible_names() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let panel = create(true)?;
        let w = panel.0;
        let m = Model::new(dir.path(), true)?;
        assert_eq!(Control::Lab as usize, 109);
        assert!(m.label(Control::Lab).contains("Lab"));
        assert!(!m.label(Control::Primary).contains("Lab"));
        for expanded in [false, true, false] {
            resize(w, expanded, true, true)?;
            render(w, &m, None, true)?;
            for c in CONTROLS {
                // SAFETY: only our own hidden controls are queried.
                unsafe {
                    let b = GetDlgItem(Some(w), c as i32)?;
                    ensure!(GetWindowTextLengthW(b) > 0, "Button has no accessible name");
                    if c != Control::Pause {
                        let mut r = RECT::default();
                        GetWindowRect(b, &mut r)?;
                        ensure!(
                            r.right - r.left >= 16 && r.bottom - r.top >= 20,
                            "Button clipped"
                        );
                    }
                }
            }
        }
        Ok(())
    }
}
