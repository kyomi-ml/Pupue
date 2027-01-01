//! Win32 owns keyboard navigation, dismissal, positioning and accessibility.
//! Draw the menu with the same optics as the main window. The two states of
//! each row live only for the lifetime of the popup, with no background timer.
use super::{wide, Media, ID_CONTROL_CENTER, ID_EXIT, ID_REPLAY};
use silune_desktop::{scene::*, Renderer};
use std::cell::RefCell;
use windows::Win32::{
    Foundation::RPC_E_CHANGED_MODE,
    System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::*,
    UI::{
        Accessibility::{MSAAMENUINFO, MSAA_MENU_SIG},
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_FOCUS, ODS_SELECTED, ODT_MENU},
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::*,
    },
};
// In controller mode the tray lives on the runner thread, separate from
// the editor's COM apartment. WIC requires COM even for an off-screen menu.
struct Apartment(bool);
impl Apartment {
    fn enter() -> Option<Self> {
        // SAFETY: this thread creates, renders and drops its own WIC objects.
        let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        (init.is_ok() || init == RPC_E_CHANGED_MODE).then(|| Self(init.is_ok()))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balance only S_OK/S_FALSE after destroying the renderer.
            unsafe { CoUninitialize() };
        }
    }
}
struct Row {
    id: u32,
    _name: Vec<u16>,
    access: MSAAMENUINFO,
    normal: Vec<u8>,
    selected: Vec<u8>,
}
struct Menu {
    size: (i32, i32),
    rows: Box<[Row]>,
}
thread_local! { static ACTIVE:RefCell<Option<Menu>>=const{RefCell::new(None)}; }

pub(super) struct Scope;
impl Drop for Scope {
    fn drop(&mut self) {
        ACTIVE.with_borrow_mut(|s| *s = None);
    }
}

fn frame(id: u32, text: &str, selected: bool, scale: f32) -> Frame {
    let mut f = Frame {
        w: 286.,
        h: 45.,
        scale,
        ..Default::default()
    };
    f.optics.frozen = true;
    f.optics.glass = 88;
    let r = rect(4., 2., 278., 41.);
    f.pane(r, 12.);
    if selected {
        f.fill(r, 12., Ink(0x36ffffff));
        f.edge(r.inset(0.5, 0.5), 11.5, Ink(0x88ffffff), 1.);
    }
    let glyph = match id {
        ID_CONTROL_CENTER => "Monitor",
        ID_REPLAY => "History",
        _ => "X",
    };
    f.icon(
        rect(16., 13., 19., 19.),
        glyph,
        if selected { WHITE } else { SOFT },
    );
    f.text(
        rect(46., 2., 227., 41.),
        text,
        if selected {
            font(13).strong()
        } else {
            font(13)
        },
        WHITE,
    );
    f
}

pub(super) unsafe fn prepare(owner: HWND, h: HMENU, media: &Media) -> Option<Scope> {
    if ACTIVE.with_borrow(Option::is_some) {
        return None;
    }
    // SAFETY: called by the menu owner immediately before TrackPopupMenu.
    let scale = (unsafe { GetDpiForWindow(owner) } as f32 / 96.).clamp(1., 4.);
    let (w, hpx) = ((286. * scale).round() as i32, (45. * scale).round() as i32);
    let _apartment = Apartment::enter()?;
    let mut renderer = Renderer::new(w, hpx).ok()?;
    let mut rows = Vec::new();
    let heading = format!("Silune   ·   {}", media.status);
    for (id, text) in [
        (ID_CONTROL_CENTER, heading.as_str()),
        (ID_REPLAY, &media.save),
        (ID_EXIT, &media.exit),
    ] {
        if id == ID_REPLAY && media.session.is_none() {
            continue;
        }
        renderer.render(&frame(id, text, false, scale)).ok()?;
        let normal = renderer.pixels().to_vec();
        renderer.render(&frame(id, text, true, scale)).ok()?;
        let selected = renderer.pixels().to_vec();
        let mut name = wide(text);
        let access = MSAAMENUINFO {
            dwMSAASignature: MSAA_MENU_SIG as u32,
            cchWText: (name.len() - 1) as u32,
            pszWText: name.as_mut_ptr(),
        };
        rows.push(Row {
            id,
            _name: name,
            access,
            normal,
            selected,
        });
    }
    let menu = Menu {
        size: (w, hpx),
        rows: rows.into_boxed_slice(),
    };
    for row in &menu.rows {
        let item = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_DATA,
            fType: MFT_OWNERDRAW,
            dwItemData: std::ptr::addr_of!(row.access) as usize,
            ..Default::default()
        };
        // SAFETY: boxed rows and their text remain at fixed addresses until
        // after DestroyMenu. A rejected row keeps its original system label.
        unsafe {
            SetMenuItemInfoW(h, row.id, 0, &item);
        }
    }
    ACTIVE.with_borrow_mut(|slot| *slot = Some(menu));
    Some(Scope)
}

pub(super) unsafe fn event(msg: u32, data: isize) -> bool {
    if data == 0 || !matches!(msg, WM_MEASUREITEM | WM_DRAWITEM) {
        return false;
    }
    ACTIVE.with_borrow(|slot| {
        let Some(menu) = slot else { return false };
        let (w, h) = menu.size;
        // SAFETY: these two sent Win32 messages carry writable MEASUREITEMSTRUCT
        // or readable DRAWITEMSTRUCT respectively, only for this callback.
        unsafe {
            if msg == WM_MEASUREITEM {
                let info = &mut *(data as *mut MEASUREITEMSTRUCT);
                if info.CtlType != ODT_MENU || !menu.rows.iter().any(|r| r.id == info.itemID) {
                    return false;
                }
                info.itemWidth = w as u32;
                info.itemHeight = h as u32;
                return true;
            }
            let info = &*(data as *const DRAWITEMSTRUCT);
            if info.CtlType != ODT_MENU {
                return false;
            }
            let Some(row) = menu.rows.iter().find(|r| r.id == info.itemID) else {
                return false;
            };
            let pixels = if info.itemState & (ODS_SELECTED | ODS_FOCUS) != 0 {
                &row.selected
            } else {
                &row.normal
            };
            let rc = info.rcItem;
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            StretchDIBits(
                info.hDC,
                rc.left,
                rc.top,
                rc.right - rc.left,
                rc.bottom - rc.top,
                0,
                0,
                w,
                h,
                pixels.as_ptr().cast(),
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            ) > 0
        }
    })
}

#[test]
fn menu_shares_optics_and_has_a_visible_selection() {
    let normal = frame(ID_REPLAY, "Save replay", false, 1.5);
    let selected = frame(ID_REPLAY, "Save replay", true, 1.5);
    assert_eq!(normal.optics.panes.len(), 1);
    assert_eq!(normal.optics, selected.optics);
    assert!(selected.paint.len() > normal.paint.len());
    assert!(normal.controls.is_empty());
}
