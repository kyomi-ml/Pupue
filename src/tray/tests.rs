use super::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMenuItemCount, GetMenuItemInfoW, IsMenu, MENUITEMINFOW, MFS_DISABLED, MFT_OWNERDRAW,
    MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING,
};

fn item(menu: &Popup, position: u32) -> (u32, String, bool) {
    let mut buffer = [0u16; 128];
    let mut info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_STRING,
        dwTypeData: buffer.as_mut_ptr(),
        cch: buffer.len() as u32,
        ..Default::default()
    };
    // SAFETY: the live menu owns its strings. USER32 writes into this bounded buffer.
    assert_ne!(
        unsafe { GetMenuItemInfoW(menu.0, position, 1, &mut info) },
        0
    );
    assert_eq!(info.fType & MFT_OWNERDRAW, 0);
    let text = String::from_utf16(&buffer[..info.cch as usize]).unwrap();
    assert_eq!(text.is_empty(), info.fType & MFT_SEPARATOR != 0);
    (info.wID, text, info.fState & MFS_DISABLED != 0)
}

#[test]
fn popup_uses_system_strings_and_a_real_separator_with_or_without_replay() {
    let mut state = Media {
        high_contrast: false,
        status: "Запись".into(),
        save: "Сохранить повтор".into(),
        exit: "Остановить и выйти".into(),
        session: None,
    };
    let idle = Popup::new(0, Some(&state)).unwrap();
    assert_eq!(unsafe { GetMenuItemCount(idle.0) }, 3);
    assert_eq!(
        item(&idle, 0),
        (ID_CONTROL_CENTER, "Silune · Запись".into(), false)
    );
    assert!(item(&idle, 1).1.is_empty());
    assert_eq!(item(&idle, 2), (ID_EXIT, state.exit.clone(), false));
    let handle = idle.0;
    drop(idle);
    assert_eq!(unsafe { IsMenu(handle) }, 0);

    state.session = Some(8);
    let active = Popup::new(MENU_STOP_UNCONFIRMED, Some(&state)).unwrap();
    assert_eq!(unsafe { GetMenuItemCount(active.0) }, 5);
    assert_eq!(item(&active, 1), (ID_REPLAY, state.save, false));
    let warning = item(&active, 2);
    assert!(warning.2 && warning.1.contains("STOP"));
    assert!(item(&active, 3).1.is_empty());
    assert_eq!(item(&active, 4), (ID_EXIT, state.exit, false));
}

#[test]
fn controller_popup_uses_native_labels_and_preserves_high_contrast() {
    assert!(theme::dark_menu(true).is_none());
    let menu = Popup::new(MENU_PAUSED, None).unwrap();
    assert_eq!(
        item(&menu, 0),
        (ID_CONTROL_CENTER, "Открыть Silune · Пауза".into(), false)
    );
    assert!(item(&menu, 1).1.is_empty());
    assert_eq!(item(&menu, 2), (ID_EXIT, "STOP и выход".into(), false));
}
