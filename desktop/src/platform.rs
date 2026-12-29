//! Narrow Win32 services used only by the window thread.
use crate::App;
use windows::{
    core::{w, BOOL},
    Win32::{
        Foundation::*,
        System::{DataExchange::*, Memory::*, Registry::*},
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
};
const UNICODE: u32 = 13;
struct Clipboard;
impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: constructed only after successful OpenClipboard on this thread.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}
pub fn copy(window: HWND, text: &str) -> bool {
    if text.len() > 512 * 1024 {
        return false;
    }
    let units = text.encode_utf16().chain([0]).collect::<Vec<_>>();
    // SAFETY: one allocation owned by this scope until SetClipboardData succeeds.
    unsafe {
        if OpenClipboard(Some(window)).is_err() {
            return false;
        }
        let _clipboard = Clipboard;
        let Ok(data) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) else {
            return false;
        };
        let p = GlobalLock(data).cast::<u16>();
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
            let _ = GlobalUnlock(data);
            if EmptyClipboard().is_ok() && SetClipboardData(UNICODE, Some(HANDLE(data.0))).is_ok() {
                return true;
            }
        }
        let _ = GlobalFree(Some(data));
        false
    }
}
pub fn paste(window: HWND) -> Option<String> {
    // SAFETY: no data escapes the clipboard lock, including the terminating NUL.
    unsafe {
        OpenClipboard(Some(window)).ok()?;
        let _clipboard = Clipboard;
        let data = HGLOBAL(GetClipboardData(UNICODE).ok()?.0);
        let len = (GlobalSize(data) / 2).min(65537);
        let p = GlobalLock(data).cast::<u16>();
        if p.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(p, len);
        let result = bytes
            .iter()
            .position(|u| *u == 0)
            .map(|pos| String::from_utf16_lossy(&bytes[..pos]));
        let _ = GlobalUnlock(data);
        result
    }
}
pub fn preferences(app: &mut App) {
    // SAFETY: read-only system preference queries use fixed size stack values.
    unsafe {
        let mut anim = BOOL(1);
        let mut hc = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let mut transparent = 1u32;
        let mut len = 4;
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut anim as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let _ = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some((&mut hc as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut transparent as *mut u32).cast()),
            Some(&mut len),
        );
        app.accessibility(
            !anim.as_bool(),
            transparent == 0,
            hc.dwFlags.0 & HCF_HIGHCONTRASTON.0 != 0,
        );
    }
}
