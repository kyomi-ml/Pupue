//! Native input is scoped to the main window. Global recorder shortcuts are
//! exclusively owned by the media worker.
use super::*;
const LEAVE: u32 = 0x02a3;
fn point(lp: LPARAM) -> POINT {
    POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    }
}
fn logical(s: &WindowState, p: POINT) -> (f32, f32) {
    let scale = s.frame.scale.max(0.01);
    (p.x as f32 / scale, p.y as f32 / scale)
}
unsafe fn modifiers() -> u8 {
    let key = |v: VIRTUAL_KEY| GetKeyState(v.0 as i32) < 0;
    u8::from(key(VK_MENU)) | u8::from(key(VK_CONTROL)) << 1 | u8::from(key(VK_SHIFT)) << 2
}
fn hit(x: i32, y: i32, w: i32, h: i32, edge: i32) -> u32 {
    match (x < edge, x >= w - edge, y < edge, y >= h - edge) {
        (true, _, true, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, _, _, _) => HTLEFT,
        (_, true, _, _) => HTRIGHT,
        (_, _, true, _) => HTTOP,
        (_, _, _, true) => HTBOTTOM,
        _ => HTCLIENT,
    }
}
/// SAFETY: called only for our live HWND on its creating thread. LPARAM
/// coordinates are packed signed 16-bit integers and never treated as pointers.
pub(super) unsafe fn handle(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_NCHITTEST => {
            let mut p = point(lp);
            let _ = ScreenToClient(h, &mut p);
            let zone = STATE
                .with(|cell| {
                    let slot = cell.try_borrow().ok()?;
                    let s = slot.as_ref()?;
                    if s.original.is_some() || s.lab_restore.is_some() {
                        return Some(HTCLIENT);
                    }
                    let (w, h, dpi) = s.size;
                    Some(hit(p.x, p.y, w, h, (6 * dpi as i32 / 96).max(4)))
                })
                .unwrap_or(HTCLIENT);
            return Some(LRESULT(zone as isize));
        }
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut track);
            change(h, |s| {
                let (x, y) = logical(s, point(lp));
                s.app
                    .mouse_move(&s.frame, x, y, s.clock.elapsed().as_micros() as u64);
            });
        }
        LEAVE => change(h, |s| s.app.mouse_leave()),
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN
        | WM_MBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONUP => {
            let down = matches!(
                msg,
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
            );
            let key = match msg {
                WM_LBUTTONDOWN | WM_LBUTTONUP => 0,
                WM_MBUTTONDOWN | WM_MBUTTONUP => 1,
                WM_RBUTTONDOWN | WM_RBUTTONUP => 2,
                _ if wp.0 >> 16 == 1 => 3,
                _ => 4,
            };
            if down && key == 0 {
                let _ = SetFocus(Some(h));
            }
            let mods = modifiers();
            let mut handled = false;
            change(h, |s| {
                let (x, y) = logical(s, point(lp));
                handled = s.app.button(&s.frame, x, y, key, mods, down);
            });
            if key == 0 {
                if down && handled {
                    SetCapture(h);
                }
                if !down && GetCapture() == h {
                    let _ = ReleaseCapture();
                }
            }
            if key >= 3 {
                return Some(LRESULT(isize::from(handled)));
            }
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let mut p = point(lp);
            let _ = ScreenToClient(h, &mut p);
            change(h, |s| {
                let (x, y) = logical(s, p);
                s.app
                    .wheel(&s.frame, x, y, (wp.0 >> 16) as i16, msg == WM_MOUSEHWHEEL);
            });
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let mods = modifiers();
            let code = wp.0 as u16;
            if msg == WM_SYSKEYDOWN && code == VK_F4.0 {
                return None;
            }
            if code == VK_ESCAPE.0
                && STATE.with_borrow(|slot| {
                    slot.as_ref()
                        .is_some_and(|s| s.original.is_some() && s.app.escape_window())
                })
            {
                toggle_fullscreen(h);
                return Some(LRESULT(0));
            }
            let mut handled = false;
            change(h, |s| {
                handled = s.app.key(&s.frame, code, mods, lp.0 & (1 << 30) != 0)
            });
            if !handled {
                return None;
            }
        }
        WM_CHAR => change(h, |s| s.app.character(&s.frame, wp.0 as u16)),
        WM_PASTE => {
            if let Some(value) = platform::paste(h) {
                change(h, |s| s.app.paste(&s.frame, &value));
            }
        }
        WM_GETDLGCODE => {
            return Some(LRESULT(
                (DLGC_WANTALLKEYS | DLGC_WANTCHARS | DLGC_WANTTAB) as isize,
            ))
        }
        _ => return None,
    }
    Some(LRESULT(0))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resizing_uses_symmetric_edges_and_signed_desktop_coordinates() {
        assert_eq!(hit(0, 0, 888, 576, 6), HTTOPLEFT);
        assert_eq!(hit(887, 575, 888, 576, 6), HTBOTTOMRIGHT);
        assert_eq!(hit(28, 30, 888, 576, 6), HTCLIENT);
        let p = point(LPARAM((-100isize << 16) | 0xfffe));
        assert_eq!((p.x, p.y), (-2, -100));
    }
}
