//! A small, non-modal Win32 tool window on the tray thread. No global
//! hooks, input injection, user files, or direct access to the board.
use super::{
    geometry::{Area, Layout},
    paint,
    trial::Stage,
};
use std::cell::RefCell;
use std::ptr::null_mut;
use std::time::Instant;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::*,
    System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount64},
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_ESCAPE, VK_XBUTTON2,
        },
        WindowsAndMessaging::*,
    },
};

const CLASS: *const u16 = windows_sys::w!("Silune.Lab.Pixel");
const CAPTION: *const u16 = windows_sys::w!("Silune Lab · XButton 2");
const MAX_EVENTS: usize = 64;

// RegisterClassW and UnregisterClassW operate on a process-wide class.
#[cfg(test)]
pub(super) static TEST_CLASS: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) enum Event {
    Start,
    Click(Instant, Option<u32>),
    Release,
    Cancel,
}
struct View {
    layout: Layout,
    lang: String,
    stage: Stage,
    events: Vec<Event>,
    failed: bool,
}
impl View {
    fn push(&mut self, event: Event) {
        if self.events.len() < MAX_EVENTS {
            self.events.push(event)
        } else {
            self.failed = true;
        }
    }
}

// One trial at a time, owned by the runner. No references to Rust structs
// cross Win32 callbacks. Re-entrant Win32 calls happen outside RefCell borrows.
thread_local! { static VIEW:RefCell<Option<View>>=const{RefCell::new(None)}; }

fn record(event: Event) {
    VIEW.with_borrow_mut(|v| {
        if let Some(view) = v {
            view.push(event)
        }
    });
}

fn mouse_position(lp: LPARAM) -> POINT {
    POINT {
        x: lp as i16 as i32,
        y: (lp >> 16) as i16 as i32,
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: this is our registered WNDPROC. Win32 supplies a live HWND
    // and message-specific values. No user-provided pointers are read.
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            VIEW.with_borrow_mut(|slot| {
                if let Some(view) = slot {
                    if dc.is_null() || !paint::draw(dc, view.layout, view.stage, &view.lang) {
                        view.failed = true;
                    }
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_CLOSE | WM_KILLFOCUS | WM_CANCELMODE | WM_CAPTURECHANGED | WM_DISPLAYCHANGE
        | WM_DPICHANGED => {
            record(Event::Cancel);
            0
        }
        WM_KEYDOWN if wp == VK_ESCAPE as usize => {
            record(Event::Cancel);
            0
        }
        WM_XBUTTONDOWN if (wp >> 16) == 2 => {
            let inside = VIEW.with_borrow(|slot| {
                slot.as_ref().is_some_and(|v| {
                    v.stage == Stage::Ready && v.layout.contains_pad(mouse_position(lp))
                })
            });
            if inside {
                SetCapture(hwnd);
                record(Event::Start);
            }
            1
        }
        WM_XBUTTONUP if (wp >> 16) == 2 => {
            record(Event::Release);
            1
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let point = mouse_position(lp);
            let close = VIEW.with_borrow(|slot| {
                slot.as_ref().is_some_and(|v| {
                    let l = v.layout;
                    point.x >= l.w - l.px(58) && point.y < l.px(58)
                })
            });
            record(if close {
                Event::Cancel
            } else {
                // Keep the high-resolution receipt time for scoring. The
                // low DWORD of the system tick counter wraps every 49 days.
                // The coarse queue age is diagnostic only, never subtracted
                // from the scored time or used to discard any click.
                let received = Instant::now();
                let queued = (GetTickCount64() as u32).wrapping_sub(GetMessageTime() as u32);
                Event::Click(received, (queued <= 120_000).then_some(queued))
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub(super) fn dpi(area: Area) -> u32 {
    let mut x = 96;
    let mut y = 96;
    // SAFETY: the display center is in the physical desktop coordinate space.
    unsafe {
        let monitor = MonitorFromPoint(
            POINT {
                x: area.0 + area.2 / 2,
                y: area.1 + area.3 / 2,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) < 0 {
            96
        } else {
            x
        }
    }
}

pub(super) struct Window {
    handle: HWND,
    opened: Instant,
    pub layout: Layout,
}

impl Window {
    pub fn open(layout: Layout, lang: String) -> Option<Self> {
        let window = Self::create_hidden(layout, lang)?;
        // SAFETY: this is the live, caller-requested window on its owner thread.
        unsafe {
            ShowWindow(window.handle, SW_SHOW);
            SetForegroundWindow(window.handle);
            UpdateWindow(window.handle);
        }
        Some(window)
    }

    pub(super) fn create_hidden(layout: Layout, lang: String) -> Option<Self> {
        if VIEW.with_borrow(Option::is_some) {
            return None;
        }
        // SAFETY: class name and title are static NUL-terminated strings. All
        // resources and the callback stay on the owner thread until Drop.
        unsafe {
            let module = GetModuleHandleW(null_mut());
            let class = WNDCLASSW {
                hInstance: module,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: CLASS,
                lpfnWndProc: Some(procedure),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return None;
            }
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS,
                CAPTION,
                WS_POPUP,
                layout.x,
                layout.y,
                layout.w,
                layout.h,
                null_mut(),
                null_mut(),
                module,
                null_mut(),
            );
            if h.is_null() {
                UnregisterClassW(CLASS, module);
                return None;
            }
            let window = Self {
                handle: h,
                opened: Instant::now(),
                layout,
            };
            VIEW.set(Some(View {
                layout,
                lang,
                stage: Stage::Ready,
                events: Vec::new(),
                failed: false,
            }));
            let radius = layout.px(44);
            let clip = CreateRoundRectRgn(0, 0, layout.w + 1, layout.h + 1, radius, radius);
            if !clip.is_null() && SetWindowRgn(h, clip, 0) == 0 {
                DeleteObject(clip);
            }
            Some(window)
        }
    }

    pub fn now(&self) -> u64 {
        self.timestamp(Instant::now())
    }

    pub fn timestamp(&self, event: Instant) -> u64 {
        event.saturating_duration_since(self.opened).as_millis() as u64
    }

    pub fn events(&self) -> Result<Vec<Event>, &'static str> {
        VIEW.with_borrow_mut(|slot| {
            let view = slot.as_mut().filter(|v| !v.failed).ok_or("interrupted")?;
            Ok(std::mem::take(&mut view.events))
        })
    }

    pub fn display(&self, stage: Stage) {
        VIEW.with_borrow_mut(|slot| {
            if let Some(view) = slot {
                view.stage = stage
            }
        });
        // SAFETY: invalidation only targets the live tool window. Returning
        // from WM_PAINT does not mean the desktop has presented that frame.
        unsafe {
            InvalidateRect(self.handle, null_mut(), 0);
            UpdateWindow(self.handle);
        }
    }

    pub fn focused(&self) -> bool {
        let l = self.layout;
        let mut r = RECT::default();
        // SAFETY: all window queries run on the window thread.
        unsafe {
            GetForegroundWindow() == self.handle
                && IsWindowVisible(self.handle) != 0
                && GetWindowRect(self.handle, &mut r) != 0
                && (r.left, r.top, r.right - r.left, r.bottom - r.top) == (l.x, l.y, l.w, l.h)
                && WindowFromPoint(POINT {
                    x: l.zone.0 + l.zone.2 / 2,
                    y: l.zone.1 + l.zone.3 / 2,
                }) == self.handle
        }
    }

    pub fn safe_pad(&self) -> bool {
        let mut pt = POINT::default();
        // SAFETY: read button state only for the lifetime of a focused test.
        unsafe {
            self.focused()
                && GetCapture() == self.handle
                && GetCursorPos(&mut pt) != 0
                && WindowFromPoint(pt) == self.handle
                && GetAsyncKeyState(i32::from(VK_XBUTTON2)) < 0
                && self.layout.contains_pad(POINT {
                    x: pt.x - self.layout.x,
                    y: pt.y - self.layout.y,
                })
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the runner is the sole owner. Never release another
        // window's capture. The system owns the successfully assigned region.
        unsafe {
            if GetCapture() == self.handle {
                ReleaseCapture();
            }
            DestroyWindow(self.handle);
            UnregisterClassW(CLASS, GetModuleHandleW(null_mut()));
        }
        VIEW.set(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queued_click_preserves_its_wait_time_even_if_the_message_pump_is_busy() {
        let _guard = TEST_CLASS.lock().unwrap_or_else(|e| e.into_inner());
        let layout = Layout::new(
            (0, 0, 1920, 1080),
            (958, 536, 5, 8),
            96,
            &crate::detect::Detector::default(),
        )
        .unwrap();
        let window = Window::create_hidden(layout, "en".into()).unwrap();
        let h = window.handle;
        // SAFETY: simulate one event solely on our invisible tool window.
        // The queue is filtered by this HWND, with no global input or hooks.
        unsafe {
            assert_ne!(PostMessageW(h, WM_LBUTTONDOWN, 0, 0), 0);
            std::thread::sleep(std::time::Duration::from_millis(45));
            let mut msg = MSG::default();
            assert_ne!(
                PeekMessageW(&mut msg, h, WM_LBUTTONDOWN, WM_LBUTTONDOWN, PM_REMOVE),
                0
            );
            DispatchMessageW(&msg);
        }
        let events = window.events().unwrap();
        let [Event::Click(received, Some(wait))] = events.as_slice() else {
            panic!("missing click timestamp")
        };
        assert!(*wait >= 25, "dispatch time lost the queued event time");
        assert!(
            window.timestamp(*received) >= 40,
            "receipt must not be backdated"
        );
    }

    #[test]
    fn hidden_window_handles_messages_and_releases_resources() {
        let _guard = TEST_CLASS.lock().unwrap_or_else(|e| e.into_inner());
        let layout = Layout::new(
            (0, 0, 1920, 1080),
            (958, 536, 5, 8),
            96,
            &crate::detect::Detector::default(),
        )
        .unwrap();
        for _ in 0..3 {
            let window = Window::create_hidden(layout, "ru".into()).unwrap();
            let h = window.handle;
            assert!(Window::create_hidden(layout, "en".into()).is_none());
            // SAFETY: send window-local messages only to our invisible HWND.
            // No activation, capture, cursor movement, or global input.
            unsafe {
                assert_eq!(IsWindowVisible(h), 0);
                SendMessageW(h, WM_LBUTTONDOWN, 0, 0);
                SendMessageW(h, WM_XBUTTONUP, 2 << 16, 0);
                SendMessageW(h, WM_KEYDOWN, VK_ESCAPE as usize, 0);
                SendMessageW(h, WM_KILLFOCUS, 0, 0);
                SendMessageW(h, WM_CAPTURECHANGED, 0, 0);
            }
            assert!(matches!(
                window.events().unwrap().as_slice(),
                [
                    Event::Click(..),
                    Event::Release,
                    Event::Cancel,
                    Event::Cancel,
                    Event::Cancel
                ]
            ));
            for _ in 0..=MAX_EVENTS {
                record(Event::Cancel);
            }
            assert!(matches!(window.events(), Err("interrupted")));
            drop(window);
            // SAFETY: query only, the window handle was just destroyed.
            assert_eq!(unsafe { IsWindow(h) }, 0);
        }
    }
}
