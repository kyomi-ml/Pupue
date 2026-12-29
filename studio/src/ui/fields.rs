//! Small, system-scaled editor with standard keyboard and accessibility behavior.
//! A template is built on demand so field labels and validation can follow the
//! active language. No edit control receives global keyboard hooks.
use anyhow::{ensure, Result};
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
};

#[derive(Default)]
struct Template(Vec<u16>);
impl Template {
    fn dword(&mut self, n: u32) {
        self.0.extend([n as u16, (n >> 16) as u16]);
    }
    fn string(&mut self, s: &str) {
        self.0.extend(s.encode_utf16().chain([0]));
    }
    fn control(&mut self, id: u16, class: u16, rect: [u16; 4], text: &str, style: u32) {
        if self.0.len() % 2 > 0 {
            self.0.push(0);
        }
        self.dword(WS_CHILD.0 | WS_VISIBLE.0 | style);
        self.dword(if class == 0x81 { WS_EX_CLIENTEDGE.0 } else { 0 });
        self.0.extend(rect);
        self.0.extend([id, 0xffff, class]);
        self.string(text);
        self.0.push(0);
    }
    fn finish(mut self) -> Vec<u32> {
        if self.0.len() % 2 > 0 {
            self.0.push(0);
        }
        self.0
            .chunks_exact(2)
            .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
            .collect()
    }
}

struct Fields<'a> {
    values: [u32; 4],
    validate: &'a dyn Fn([u32; 4]) -> bool,
    error: &'a str,
}

unsafe extern "system" fn dialog(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    // SAFETY: the dialog is modal and the stack-local fields survive until
    // DialogBoxIndirectParamW returns. Do not retain borrows through Win32 calls.
    unsafe {
        match msg {
            WM_INITDIALOG => {
                SetWindowLongPtrW(w, GWLP_USERDATA, lp.0);
                let dark = 1i32;
                let _ = DwmSetWindowAttribute(
                    w,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    std::ptr::addr_of!(dark).cast(),
                    4,
                );
                1
            }
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
                let dc = HDC(wp.0 as _);
                let color = if msg == WM_CTLCOLOREDIT {
                    COLORREF(0x363333)
                } else {
                    COLORREF(0x201e1e)
                };
                let _ = SetBkColor(dc, color);
                let _ = SetTextColor(dc, COLORREF(0xf6f6f6));
                let _ = SetDCBrushColor(dc, color);
                GetStockObject(DC_BRUSH).0 as isize
            }
            WM_CLOSE => {
                let _ = EndDialog(w, 2);
                1
            }
            WM_COMMAND => match wp.0 & 0xffff {
                2 => {
                    let _ = EndDialog(w, 2);
                    1
                }
                1 => {
                    let ptr = GetWindowLongPtrW(w, GWLP_USERDATA) as *mut Fields<'_>;
                    if ptr.is_null() {
                        return 0;
                    }
                    let mut values = [0; 4];
                    let mut good = true;
                    for (i, v) in values.iter_mut().enumerate() {
                        let mut text = [0u16; 12];
                        let n = GetDlgItemTextW(w, 10 + i as i32, &mut text) as usize;
                        let value = String::from_utf16_lossy(&text[..n]);
                        if let Ok(number) = value.parse::<u32>() {
                            good &= n <= 10 && value.bytes().all(|c| c.is_ascii_digit());
                            *v = number;
                        } else {
                            good = false;
                        }
                    }
                    if good && ((*ptr).validate)(values) {
                        (*ptr).values = values;
                        let _ = EndDialog(w, 1);
                    } else {
                        let _ = SetDlgItemTextW(w, 9, &HSTRING::from((*ptr).error));
                    }
                    1
                }
                _ => 0,
            },
            _ => 0,
        }
    }
}

fn template(ru: bool, title: &str, labels: [&str; 4], values: [u32; 4], hint: &str) -> Vec<u32> {
    let mut t = Template::default();
    t.dword(
        WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0 | (DS_CENTER | DS_SETFONT | DS_MODALFRAME) as u32,
    );
    t.dword(0);
    // DLGTEMPLATE, then four label/edit pairs, inline hint, Apply and Cancel.
    t.0.extend([11, 0, 0, 244, 171, 0, 0]);
    t.string(title);
    t.0.push(10);
    t.string("Segoe UI");
    for i in 0..4 {
        let y = 10 + i as u16 * 23;
        t.control(100 + i as u16, 0x82, [12, y + 3, 126, 14], labels[i], 0);
        t.control(
            10 + i as u16,
            0x81,
            [139, y, 92, 17],
            &values[i].to_string(),
            WS_TABSTOP.0 | ES_NUMBER as u32 | ES_AUTOHSCROLL as u32,
        );
    }
    t.control(9, 0x82, [12, 106, 220, 32], hint, 0);
    t.control(
        1,
        0x80,
        [74, 141, 77, 20],
        if ru { "Применить" } else { "Apply" },
        WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
    );
    t.control(
        2,
        0x80,
        [155, 141, 77, 20],
        if ru { "Отмена" } else { "Cancel" },
        WS_TABSTOP.0,
    );
    t.finish()
}

pub fn edit(
    w: HWND,
    ru: bool,
    title: &str,
    labels: [&str; 4],
    values: [u32; 4],
    help: (&str, &str),
    validate: impl Fn([u32; 4]) -> bool,
) -> Result<Option<[u32; 4]>> {
    let aligned = template(ru, title, labels, values, help.0);
    let mut args = Fields {
        values,
        validate: &validate,
        error: help.1,
    };
    // SAFETY: Vec<u32> gives DWORD alignment. DLGTEMPLATE control records are
    // aligned and all variable-length UTF-16 fields are terminated. Both
    // the template and its caller-owned callback data live through the modal loop.
    let result = unsafe {
        DialogBoxIndirectParamW(
            Some(HINSTANCE(GetModuleHandleW(None)?.0)),
            aligned.as_ptr().cast(),
            Some(w),
            Some(dialog),
            LPARAM(std::ptr::addr_of_mut!(args) as isize),
        )
    };
    ensure!(result == 1 || result == 2, "Cannot open recording options");
    Ok((result == 1).then_some(args.values))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_editor_round_trip_and_inline_validation() -> Result<()> {
        let values = [1920, 1080, 60, 20000];
        let t = template(
            true,
            "Разрешение",
            ["Ширина", "Высота", "FPS", "Битрейт"],
            values,
            "px",
        );
        let mut args = Fields {
            values,
            validate: &|v| v[2] > 0 && v[2] <= 240,
            error: "Проверьте FPS",
        };
        // SAFETY: this test creates a hidden modeless instance from the exact
        // production template. All calls are synchronous on its own thread.
        unsafe {
            let w = CreateDialogIndirectParamW(
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                t.as_ptr().cast(),
                None,
                Some(dialog),
                LPARAM(std::ptr::addr_of_mut!(args) as isize),
            )?;
            assert!(!IsWindowVisible(w).as_bool());
            for (i, &v) in values.iter().enumerate() {
                assert_eq!(GetDlgItemInt(w, 10 + i as i32, None, false), v);
            }
            SetDlgItemInt(w, 12, 241, false)?;
            dialog(w, WM_COMMAND, WPARAM(1), LPARAM(0));
            let mut text = [0u16; 64];
            let n = GetDlgItemTextW(w, 9, &mut text);
            assert_eq!(
                String::from_utf16_lossy(&text[..n as usize]),
                "Проверьте FPS"
            );
            assert_eq!(args.values, values);
            SetDlgItemInt(w, 12, 144, false)?;
            dialog(w, WM_COMMAND, WPARAM(1), LPARAM(0));
            assert_eq!(args.values, [1920, 1080, 144, 20000]);
            if IsWindow(Some(w)).as_bool() {
                DestroyWindow(w)?;
            }
        }
        Ok(())
    }
}
