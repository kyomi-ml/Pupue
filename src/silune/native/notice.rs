//! Short, non-interactive save confirmation for a background recorder.
//! Only a successful save creates a surface. No polling, hook or game integration.
use super::*;
use silune_desktop::scene::{font, rect, Ink, MILK, RULE, SOFT, WHITE};

const DISPLAY_MS: u32 = 2100;
const WIDTH: f32 = 284.;
const HEIGHT: f32 = 58.;

fn layout(message: &str, scale: f32) -> Frame {
    let mut frame = Frame {
        w: WIDTH,
        h: HEIGHT,
        scale,
        ..Default::default()
    };
    frame.optics.solid = true;
    let bounds = rect(0., 0., WIDTH, HEIGHT);
    frame.fill(bounds, 0., Ink(0xff19191b));
    frame.edge(bounds.inset(0.5, 0.5), 14., RULE, 1.);
    frame.fill(rect(14., 14., 30., 30.), 15., MILK);
    frame.icon(rect(20., 20., 18., 18.), "Check", Ink(0xff19191b));
    frame.text(rect(56., 7., WIDTH - 68., 18.), "Silune", font(11), SOFT);
    frame.text(
        rect(56., 24., WIDTH - 68., 24.),
        message,
        font(14).strong(),
        WHITE,
    );
    frame
}

pub(super) struct Overlay {
    owner: HWND,
    popup: HWND,
}
impl Overlay {
    pub(super) fn show(owner: HWND, message: &str) -> Option<Self> {
        // SAFETY: this STA creates, presents and destroys its own temporary
        // popup. No foreign window is modified. Nothing is shown on failure.
        unsafe {
            let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return None;
            }
            let work = info.rcWork;
            let popup = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                w!("STATIC"),
                None,
                WS_POPUP,
                work.left,
                work.top,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .ok()?;
            let overlay = Self { owner, popup };
            // Ask Windows to keep the feedback out of the next recording.
            SetWindowDisplayAffinity(popup, WDA_EXCLUDEFROMCAPTURE).ok()?;
            let scale = GetDpiForWindow(popup).max(96) as f32 / 96.;
            let px = |dip: f32| (dip * scale).round() as i32;
            let (width, height) = (px(WIDTH), px(HEIGHT));
            let x = work.right - width - px(18.);
            let y = work.top + px(18.);
            if x < work.left || y + height > work.bottom {
                return None;
            }
            let mut surface = Renderer::new(width, height).ok()?;
            surface.render(&layout(message, scale)).ok()?;
            surface.present_notice(popup).ok()?;
            let d = px(28.);
            let clip = CreateRoundRectRgn(0, 0, width + 1, height + 1, d, d);
            if !clip.is_invalid() && SetWindowRgn(popup, Some(clip), false) == 0 {
                // Only a successful call transfers ownership to USER32.
                let _ = DeleteObject(clip.into());
            }
            if SetTimer(Some(owner), DISMISS_NOTICE, DISPLAY_MS, None) == 0 {
                return None;
            }
            SetWindowPos(
                popup,
                Some(HWND_TOPMOST),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .ok()?;
            Some(overlay)
        }
    }
}
impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: the owner dispatches this single timer on the same thread.
        unsafe {
            let _ = KillTimer(Some(self.owner), DISMISS_NOTICE);
            let _ = DestroyWindow(self.popup);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirmations_are_non_interactive_and_do_not_animate() {
        for scale in [1., 1.25, 1.5, 2.] {
            let frame = layout("Повтор сохранён", scale);
            assert!(frame.controls.is_empty());
            assert!(frame.optics.solid);
            assert_eq!(frame.scale, scale);
        }
    }
}
