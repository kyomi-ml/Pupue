use anyhow::{ensure, Result};
use std::sync::mpsc;
use windows::{
    core::w,
    Win32::{
        Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
};

unsafe extern "system" fn paint(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: this is our own HWND. Only this thread touches the paint state.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(w, &mut ps);
                let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
                let pos = GetWindowLongW(w, GWLP_USERDATA);
                for (i, color) in [0x3030d0, 0x30d030, 0xd03030, 0xeeeeee].iter().enumerate() {
                    let left = 80 * i as i32;
                    SetDCBrushColor(dc, COLORREF(*color));
                    FillRect(
                        dc,
                        &RECT {
                            left,
                            top: 0,
                            right: left + 80,
                            bottom: 180,
                        },
                        brush,
                    );
                }
                SetDCBrushColor(dc, COLORREF(0x161616));
                FillRect(
                    dc,
                    &RECT {
                        left: pos,
                        top: 120,
                        right: pos + 12,
                        bottom: 160,
                    },
                    brush,
                );
                let _ = EndPaint(w, &ps);
                LRESULT(0)
            }
            WM_TIMER => {
                let n = GetWindowLongW(w, GWLP_USERDATA);
                SetWindowLongW(w, GWLP_USERDATA, (n + 5) % 308);
                let _ = InvalidateRect(Some(w), None, false);
                let _ = UpdateWindow(w);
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

pub fn display(tx: mpsc::SyncSender<usize>) -> Result<()> {
    // SAFETY: the test thread owns this window until its message loop
    // terminates. The recording thread only borrows a numeric handle.
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("Silune.Internal.WgcFixture");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(paint),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        };
        ensure!(
            RegisterClassW(&wc) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS,
            "Cannot register test source"
        );
        // DWM may keep sending black frames for a mostly off-screen HWND.
        // On a shared desktop require room behind the foreground window.
        // Only geometry is queried. Capture only the new fixture handle.
        let background = std::env::var_os("SILUNE_FIXTURE_BACKGROUND").is_some();
        let (x, y) = if background {
            let foreground = GetForegroundWindow();
            let mut r = RECT::default();
            GetWindowRect(foreground, &mut r)?;
            let right = r.right.min(GetSystemMetrics(SM_CXSCREEN));
            let bottom = r.bottom.min(GetSystemMetrics(SM_CYSCREEN));
            let left = r.left.max(0);
            let top = r.top.max(0);
            ensure!(
                right - left >= 440 && bottom - top >= 300 && !IsIconic(foreground).as_bool(),
                "No room for a background fixture"
            );
            ((left + right - 320) / 2, (top + bottom - 180) / 2)
        } else {
            (1, 1)
        };
        let w = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class,
            w!("Silune · WGC test"),
            WS_POPUP,
            x,
            y,
            320,
            180,
            None,
            None,
            Some(instance),
            None,
        )?;
        SetWindowPos(
            w,
            Some(HWND_BOTTOM),
            0,
            0,
            320,
            180,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE,
        )?;
        let _ = InvalidateRect(Some(w), None, false);
        let _ = UpdateWindow(w);
        ensure!(SetTimer(Some(w), 1, 16, None) != 0, "No window timer");
        tx.send(w.0 as usize)?;
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
