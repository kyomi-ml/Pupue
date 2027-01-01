//! Treat the monitor as geometry only. WGC still receives a window handle.
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::{
        Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
        Gdi::{
            ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL,
        },
    },
    UI::WindowsAndMessaging::*,
};

fn covers(client: RECT, screen: RECT) -> bool {
    // Allow rounding at a DPI boundary, but reject ordinary maximized windows,
    // windows spanning several displays and windows on another display.
    screen.right > screen.left
        && screen.bottom > screen.top
        && client.left.abs_diff(screen.left) <= 2
        && client.top.abs_diff(screen.top) <= 2
        && client.right.abs_diff(screen.right) <= 2
        && client.bottom.abs_diff(screen.bottom) <= 2
}

pub(super) fn monitor(handle: usize) -> Option<usize> {
    let window = HWND(handle as _);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut client = RECT::default();
    let mut cloaked = 0u32;
    // SAFETY: all handles are borrowed. Each call writes only to the live
    // output of the declared size. An invalid HWND or a display change fails closed.
    unsafe {
        let display = MonitorFromWindow(window, MONITOR_DEFAULTTONULL);
        if display.0.is_null()
            || GetAncestor(window, GA_ROOTOWNER) != window
            || !GetMonitorInfoW(display, &mut info).as_bool()
        {
            return None;
        }
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
        .ok()?;
        if cloaked != 0 {
            return None;
        }
        GetClientRect(window, &mut client).ok()?;
        let mut origin = POINT::default();
        let mut end = POINT {
            x: client.right,
            y: client.bottom,
        };
        ClientToScreen(window, &mut origin).ok().ok()?;
        ClientToScreen(window, &mut end).ok().ok()?;
        let actual = RECT {
            left: origin.x.min(end.x),
            top: origin.y.min(end.y),
            right: origin.x.max(end.x),
            bottom: origin.y.max(end.y),
        };
        covers(actual, info.rcMonitor).then_some(display.0 as usize)
    }
}

#[test]
fn match_the_client_on_its_actual_display_only() {
    let left = RECT {
        left: -2560,
        top: -400,
        right: 0,
        bottom: 1040,
    };
    let primary = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    assert!(covers(left, left));
    assert!(covers(RECT { right: -1, ..left }, left));
    assert!(!covers(left, primary));
    assert!(!covers(
        RECT {
            bottom: 1000,
            ..left
        },
        left
    ));
    assert!(!covers(
        RECT {
            right: 1920,
            ..left
        },
        left
    ));
    assert!(!covers(RECT::default(), RECT::default()));
}
