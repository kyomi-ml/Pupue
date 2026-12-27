//! System-tray interface for the default runtime (no terminal panel, no app
//! window). A hidden message-only window owns a notification-area icon and a
//! context menu; all actions are returned to the runner as compact commands.

#![cfg(windows)]

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_ERROR,
    NIIF_INFO, NIIF_NOSOUND, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, PeekMessageW, PostMessageW,
    RegisterClassW, SetForegroundWindow, TrackPopupMenu, TranslateMessage, UnregisterClassW, HMENU,
    WM_APP, WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

/// True while the modal tray context menu is open. The main loop is inside
/// TrackPopupMenu then, so the watchdog must not treat the user's menu time as
/// a stalled capture loop.
static MENU_OPEN: AtomicBool = AtomicBool::new(false);

pub fn menu_is_open() -> bool {
    MENU_OPEN.load(Ordering::SeqCst)
}

/// The fallback native editor still runs a modal loop.
static UI_BLOCKED: AtomicBool = AtomicBool::new(false);

pub fn ui_is_blocked() -> bool {
    UI_BLOCKED.load(Ordering::SeqCst)
}

pub fn set_ui_blocked(value: bool) {
    UI_BLOCKED.store(value, Ordering::SeqCst);
}

const TRAY_CALLBACK: u32 = WM_APP + 41;
/// Notification-area click event saved by the window procedure. Handled in
/// WndProc (not only via PeekMessage) because the shell may deliver the
/// callback with SendNotifyMessage; the modal menu is opened by poll() next.
static TRAY_EVENT: AtomicU32 = AtomicU32::new(0);
/// Active tray window handle for notifications emitted while the runner is
/// blocked in the firmware wizard (no Tray reference is available there).
static ACTIVE_TRAY: AtomicIsize = AtomicIsize::new(0);
const WM_LBUTTONUP_EVENT: u32 = WM_LBUTTONUP;
const NIN_SELECT: u32 = 0x0400;
const NIN_KEYSELECT: u32 = 0x0401;
const TRAY_ID: u32 = 1;
const CLASS_NAME: &str = "PupueTrayWindow";

const MF_STRING: u32 = 0x0000;
const MF_SEPARATOR: u32 = 0x0800;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_RETURNCMD: u32 = 0x0100;
const TPM_NONOTIFY: u32 = 0x0080;
const SW_HIDE: i32 = 0;
const IDI_APPLICATION: usize = 32512;

const ID_PAUSE: u32 = 101;
const ID_TRIGGER: u32 = 102;
const ID_NEXT_GATE: u32 = 103;
const ID_REPORT: u32 = 104;
const ID_CONFIG: u32 = 105;
const ID_REPORTS: u32 = 106;
const ID_FLASH: u32 = 107;
const ID_HELP: u32 = 108;
const ID_EXIT: u32 = 109;
const ID_STATUS: u32 = 110;
const ID_FLASH_LOG: u32 = 111;
const ID_SUPPORT_BUNDLE: u32 = 112;
const ID_CHECK_UPDATES: u32 = 113;
const ID_OPEN_RELEASES: u32 = 114;
const ID_SOUND_TOGGLE: u32 = 115;
const ID_AUTOSTART_TOGGLE: u32 = 116;
const ID_RECONNECT: u32 = 117;
const ID_CONTROL_CENTER: u32 = 118;
const ID_AIM_TOGGLE: u32 = 119;
const ID_RECOIL_TOGGLE: u32 = 120;
const ID_AIM_PREVIEW: u32 = 121;
const ID_RESUME_SESSION: u32 = 122;

// Cached runner state for check marks. Updated by Runner::sync_tray_state
// before every render; the tray does not keep a second copy of session state.
static MENU_STATE: AtomicU32 = AtomicU32::new(0);
const MENU_PAUSED: u32 = 1 << 0;
const MENU_TRIGGER_ON: u32 = 1 << 1;
const MENU_AIM_ENABLED: u32 = 1 << 2;
const MENU_RECOIL_ENABLED: u32 = 1 << 3;
const MENU_OBSERVING: u32 = 1 << 4;
const MENU_RESUMABLE: u32 = 1 << 5;
const MENU_STOP_UNCONFIRMED: u32 = 1 << 6;

pub enum MenuSession {
    Active,
    Paused,
    Observing {
        resumable: bool,
        stop_unconfirmed: bool,
    },
}

pub fn set_menu_state(
    session: MenuSession,
    trigger_on: bool,
    aim_enabled: bool,
    recoil_enabled: bool,
) {
    MENU_STATE.store(
        menu_flags(session, trigger_on, aim_enabled, recoil_enabled),
        Ordering::SeqCst,
    );
}

fn menu_flags(
    session: MenuSession,
    trigger_on: bool,
    aim_enabled: bool,
    recoil_enabled: bool,
) -> u32 {
    let mut bits = match session {
        MenuSession::Active => 0,
        MenuSession::Paused => MENU_PAUSED,
        MenuSession::Observing {
            stop_unconfirmed: true,
            ..
        } => MENU_OBSERVING | MENU_STOP_UNCONFIRMED,
        MenuSession::Observing {
            resumable: true, ..
        } => MENU_OBSERVING | MENU_RESUMABLE,
        MenuSession::Observing { .. } => MENU_OBSERVING,
    };
    if trigger_on && bits & MENU_OBSERVING == 0 {
        bits |= MENU_TRIGGER_ON;
    }
    if aim_enabled {
        bits |= MENU_AIM_ENABLED;
    }
    if recoil_enabled {
        bits |= MENU_RECOIL_ENABLED;
    }
    bits
}

#[test]
fn observation_tray_never_marks_the_trigger_live_or_offers_an_unsafe_resume() {
    let flags = |stop_unconfirmed, resumable| {
        menu_flags(
            MenuSession::Observing {
                stop_unconfirmed,
                resumable,
            },
            true,
            false,
            false,
        )
    };
    assert_eq!(flags(true, true), MENU_OBSERVING | MENU_STOP_UNCONFIRMED);
    assert_eq!(flags(false, false), MENU_OBSERVING);
    assert_eq!(flags(false, true), MENU_OBSERVING | MENU_RESUMABLE);
    assert_eq!(
        menu_flags(MenuSession::Active, true, false, false),
        MENU_TRIGGER_ON
    );
    assert_eq!(
        menu_flags(MenuSession::Paused, false, false, false),
        MENU_PAUSED
    );
}

const fn checked_if(bits: u32, mask: u32) -> u32 {
    MF_STRING
        | if bits & mask != 0 {
            windows_sys::Win32::UI::WindowsAndMessaging::MF_CHECKED
        } else {
            0
        }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Pause,
    ResumeSession,
    Trigger,
    NextGate,
    Reconnect,
    ControlCenter,
    ToggleAim,
    ToggleRecoil,
    AimPreview,
    Report,
    Flash,
    Help,
    Exit,
    OpenConfig,
    OpenReports,
    OpenFlashLog,
    SupportBundle,
    CheckUpdates,
    OpenReleases,
    ToggleSound,
    ToggleAutostart,
    ShowStatus,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_wide<const N: usize>(dst: &mut [u16; N], text: &str) {
    dst.fill(0);
    for (slot, ch) in dst
        .iter_mut()
        .take(N.saturating_sub(1))
        .zip(text.encode_utf16())
    {
        *slot = ch;
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == TRAY_CALLBACK {
        let event = (lparam & 0xFFFF) as u32;
        if matches!(
            event,
            WM_RBUTTONUP
                | WM_CONTEXTMENU
                | WM_LBUTTONUP_EVENT
                | WM_LBUTTONDBLCLK
                | NIN_SELECT
                | NIN_KEYSELECT
        ) {
            TRAY_EVENT.store(event, Ordering::SeqCst);
        }
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Ask uxtheme (Windows 10 1903+/11) to render classic menu popups in dark
/// mode. The release exe has no manifest dark-mode opt-in, so on a dark Windows
/// theme TrackPopupMenu otherwise stays light. Undocumented ordinals fail
/// gracefully on older Windows builds (menu simply stays system-default).
fn enable_dark_menus() {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemes = unsafe extern "system" fn();
    unsafe {
        let name = wide("uxtheme.dll");
        let module = LoadLibraryW(name.as_ptr());
        if module.is_null() {
            return;
        }
        // uxtheme ordinals: 135 = SetPreferredAppMode, 136 = FlushMenuThemes.
        if let Some(proc) = GetProcAddress(module, 135usize as *const u8) {
            let set_mode: SetPreferredAppMode = std::mem::transmute(proc);
            let _ = set_mode(2); // ForceDark
        }
        if let Some(proc) = GetProcAddress(module, 136usize as *const u8) {
            let flush: FlushMenuThemes = std::mem::transmute(proc);
            flush();
        }
    }
}

pub struct Tray {
    hwnd: HWND,
    icon: isize,
    tooltip: String,
    installed: bool,
}

impl Tray {
    pub fn new() -> Result<Self, String> {
        enable_dark_menus();
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let class = wide(CLASS_NAME);
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: module,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);
            let title = wide("Silune");
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                module,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err("CreateWindowExW failed".into());
            }
            // Our own icon resource (ID 1) compiled into the exe by build.rs;
            // fall back to the stock icon only if resource loading failed.
            let mut icon = LoadIconW(module, std::ptr::without_provenance::<u16>(1));
            if icon.is_null() {
                icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION as *const u16);
            }
            let icon = icon as isize;
            let tooltip = format!("Silune {} · запуск", crate::VERSION);
            let mut tray = Self {
                hwnd,
                icon,
                tooltip: tooltip.clone(),
                installed: false,
            };
            tray.install(&tooltip)?;
            Ok(tray)
        }
    }

    fn notify_data(&self, flags: u32) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = TRAY_ID;
        data.uFlags = flags;
        data.uCallbackMessage = TRAY_CALLBACK;
        data.hIcon = self.icon as _;
        if flags & NIF_TIP != 0 {
            copy_wide(&mut data.szTip, &self.tooltip);
        }
        data
    }

    fn install(&mut self, tooltip: &str) -> Result<(), String> {
        self.tooltip = tooltip.to_string();
        let data = self.notify_data(NIF_MESSAGE | NIF_ICON | NIF_TIP);
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
        if ok == 0 {
            return Err("Shell_NotifyIconW(NIM_ADD) failed".into());
        }
        self.installed = true;
        ACTIVE_TRAY.store(self.hwnd as isize, Ordering::SeqCst);
        Ok(())
    }

    pub fn update_tooltip(&mut self, tooltip: &str) {
        let trimmed: String = tooltip.chars().take(115).collect();
        if trimmed == self.tooltip {
            return;
        }
        self.tooltip = trimmed;
        if self.installed {
            let data = self.notify_data(NIF_TIP);
            unsafe {
                Shell_NotifyIconW(NIM_MODIFY, &data);
            }
        }
    }

    pub fn notify(&mut self, title: &str, body: &str) {
        if !self.installed {
            return;
        }
        let mut data = self.notify_data(NIF_INFO);
        copy_wide(&mut data.szInfoTitle, title);
        copy_wide(
            &mut data.szInfo,
            &body.chars().take(240).collect::<String>(),
        );
        data.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    pub fn notify_level(&mut self, level: &str, title: &str, body: &str) {
        if !self.installed {
            return;
        }
        match level {
            "ERROR" => crate::sounds::play(crate::sounds::Sound::Error),
            "WARN" => crate::sounds::play(crate::sounds::Sound::Warning),
            _ => {}
        }
        let mut data = self.notify_data(NIF_INFO);
        copy_wide(&mut data.szInfoTitle, title);
        copy_wide(
            &mut data.szInfo,
            &body.chars().take(240).collect::<String>(),
        );
        data.dwInfoFlags = NIIF_NOSOUND
            | match level {
                "ERROR" => NIIF_ERROR,
                "WARN" => NIIF_WARNING,
                _ => NIIF_INFO,
            };
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    /// Pump tray messages. Returns one command per call; remaining messages are
    /// left queued for the next loop iteration.
    pub fn poll(&mut self) -> Option<TrayCommand> {
        unsafe {
            let mut msg: windows_sys::Win32::UI::WindowsAndMessaging::MSG = std::mem::zeroed();
            // Dispatch every message, including TRAY_CALLBACK: the window
            // procedure records the click event. This works for both
            // PostMessage and SendNotifyMessage delivery from the shell.
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, 1) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let event = TRAY_EVENT.swap(0, Ordering::SeqCst);
        if matches!(
            event,
            WM_LBUTTONUP_EVENT | WM_LBUTTONDBLCLK | NIN_SELECT | NIN_KEYSELECT
        ) {
            return Some(TrayCommand::ControlCenter);
        }
        if matches!(event, WM_RBUTTONUP | WM_CONTEXTMENU) {
            let command = unsafe { self.show_menu() };
            // Clicks that landed inside the modal menu must not reopen it later.
            TRAY_EVENT.store(0, Ordering::SeqCst);
            return command;
        }
        None
    }

    unsafe fn append(menu: HMENU, flags: u32, id: u32, label: &str) {
        let text = wide(label);
        AppendMenuW(menu, flags, id as usize, text.as_ptr());
    }

    unsafe fn show_menu(&mut self) -> Option<TrayCommand> {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        let menu_state = MENU_STATE.load(Ordering::SeqCst);
        Self::append(menu, MF_STRING, ID_CONTROL_CENTER, "Silune");
        let observing = menu_state & MENU_OBSERVING != 0;
        if observing {
            Self::append(
                menu,
                MF_STRING | windows_sys::Win32::UI::WindowsAndMessaging::MF_GRAYED,
                0,
                if menu_state & MENU_STOP_UNCONFIRMED != 0 {
                    "Наблюдение · STOP не подтверждён"
                } else {
                    "Наблюдение · клики остановлены"
                },
            );
            if menu_state & MENU_RESUMABLE != 0 {
                Self::append(
                    menu,
                    MF_STRING,
                    ID_RESUME_SESSION,
                    "Проверить и возобновить",
                );
            }
        }
        Self::append(
            menu,
            checked_if(menu_state, MENU_PAUSED),
            ID_PAUSE,
            if menu_state & MENU_PAUSED != 0 {
                "Продолжить"
            } else {
                "Пауза"
            },
        );
        Self::append(menu, MF_SEPARATOR, 0, "");
        Self::append(
            menu,
            checked_if(menu_state, MENU_TRIGGER_ON)
                | if observing {
                    windows_sys::Win32::UI::WindowsAndMessaging::MF_GRAYED
                } else {
                    0
                },
            ID_TRIGGER,
            "Триггер",
        );
        Self::append(
            menu,
            checked_if(menu_state, MENU_AIM_ENABLED),
            ID_AIM_TOGGLE,
            "Наведение",
        );
        Self::append(
            menu,
            checked_if(menu_state, MENU_RECOIL_ENABLED),
            ID_RECOIL_TOGGLE,
            "Отдача",
        );
        Self::append(menu, MF_STRING, ID_RECONNECT, "Переподключить");
        let extra = CreatePopupMenu();
        if !extra.is_null() {
            for (id, label) in [
                (ID_AIM_PREVIEW, "Предпросмотр"),
                (ID_NEXT_GATE, "Следующая кнопка"),
                (ID_REPORT, "Отчёт"),
                (ID_CONFIG, "Файл настроек"),
                (ID_REPORTS, "Папка отчётов"),
                #[cfg(not(feature = "desktop-only"))]
                (ID_FLASH_LOG, "Журнал прошивки"),
                (ID_SUPPORT_BUNDLE, "Пакет поддержки"),
                #[cfg(not(feature = "desktop-only"))]
                (ID_FLASH, "Прошивка"),
                (ID_STATUS, "Состояние"),
                (ID_HELP, "Справка"),
                (ID_CHECK_UPDATES, "Обновления"),
                (ID_OPEN_RELEASES, "GitHub Releases"),
            ] {
                Self::append(extra, MF_STRING, id, label);
            }
            Self::append(
                extra,
                checked_if(crate::sounds::is_enabled() as u32, 1),
                ID_SOUND_TOGGLE,
                "Звуки",
            );
            Self::append(
                extra,
                checked_if(crate::autostart::is_enabled() as u32, 1),
                ID_AUTOSTART_TOGGLE,
                "Автозапуск",
            );
            let label = wide("Ещё");
            if AppendMenuW(
                menu,
                windows_sys::Win32::UI::WindowsAndMessaging::MF_POPUP,
                extra as usize,
                label.as_ptr(),
            ) == 0
            {
                DestroyMenu(extra);
            }
        }
        Self::append(menu, MF_SEPARATOR, 0, "");
        Self::append(menu, MF_STRING, ID_EXIT, "STOP и выход");

        // Keep a check mark on pause/trigger for discoverability.
        let mut point = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(self.hwnd);
        MENU_OPEN.store(true, Ordering::SeqCst);
        crate::sounds::play(crate::sounds::Sound::MenuOpen);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            self.hwnd,
            std::ptr::null(),
        ) as u32;
        MENU_OPEN.store(false, Ordering::SeqCst);
        crate::sounds::play(crate::sounds::Sound::MenuClose);
        DestroyMenu(menu);
        PostMessageW(self.hwnd, WM_NULL, 0, 0);
        match selected {
            ID_PAUSE => Some(TrayCommand::Pause),
            ID_RESUME_SESSION => Some(TrayCommand::ResumeSession),
            ID_TRIGGER => Some(TrayCommand::Trigger),
            ID_NEXT_GATE => Some(TrayCommand::NextGate),
            ID_RECONNECT => Some(TrayCommand::Reconnect),
            ID_CONTROL_CENTER => Some(TrayCommand::ControlCenter),
            ID_AIM_TOGGLE => Some(TrayCommand::ToggleAim),
            ID_RECOIL_TOGGLE => Some(TrayCommand::ToggleRecoil),
            ID_AIM_PREVIEW => Some(TrayCommand::AimPreview),
            ID_REPORT => Some(TrayCommand::Report),
            ID_CONFIG => Some(TrayCommand::OpenConfig),
            ID_REPORTS => Some(TrayCommand::OpenReports),
            ID_FLASH_LOG => Some(TrayCommand::OpenFlashLog),
            ID_SUPPORT_BUNDLE => Some(TrayCommand::SupportBundle),
            ID_FLASH => Some(TrayCommand::Flash),
            ID_STATUS => Some(TrayCommand::ShowStatus),
            ID_HELP => Some(TrayCommand::Help),
            ID_CHECK_UPDATES => Some(TrayCommand::CheckUpdates),
            ID_OPEN_RELEASES => Some(TrayCommand::OpenReleases),
            ID_SOUND_TOGGLE => Some(TrayCommand::ToggleSound),
            ID_AUTOSTART_TOGGLE => Some(TrayCommand::ToggleAutostart),
            ID_EXIT => Some(TrayCommand::Exit),
            _ => None,
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            if self.installed {
                let data = self.notify_data(0);
                Shell_NotifyIconW(NIM_DELETE, &data);
            }
            let _ = ACTIVE_TRAY.compare_exchange(
                self.hwnd as isize,
                0,
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
            DestroyWindow(self.hwnd);
            let class = wide(CLASS_NAME);
            UnregisterClassW(class.as_ptr(), GetModuleHandleW(std::ptr::null()));
        }
    }
}

/// Show a balloon notification on the currently active tray icon. Used by the
/// tray-driven firmware wizard while the runner loop is blocked. No-op if no
/// tray icon is installed.
pub fn notify_global(title: &str, body: &str, level: &str) -> bool {
    let raw = ACTIVE_TRAY.load(Ordering::SeqCst);
    if raw == 0 {
        return false;
    }
    match level {
        "ERROR" => crate::sounds::play(crate::sounds::Sound::Error),
        "WARN" => crate::sounds::play(crate::sounds::Sound::Warning),
        _ => {}
    }
    let hwnd = raw as HWND;
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = TRAY_ID;
    data.uFlags = NIF_INFO;
    data.uCallbackMessage = TRAY_CALLBACK;
    copy_wide(&mut data.szInfoTitle, title);
    copy_wide(
        &mut data.szInfo,
        &body.chars().take(240).collect::<String>(),
    );
    data.dwInfoFlags = NIIF_NOSOUND
        | match level {
            "ERROR" => NIIF_ERROR,
            "WARN" => NIIF_WARNING,
            _ => NIIF_INFO,
        };
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 }
}

/// Open a local file or folder in the shell's default handler. Only called from trusted tray commands.
pub fn shell_open(path: &Path) {
    let target = wide(&path.to_string_lossy());
    let verb = wide("open");
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        );
    }
}

/// Hide and detach from the console when the default (tray) mode starts from a
/// console-subsystem executable. CLI commands never call this.
pub fn hide_console_window() {
    use windows_sys::Win32::System::Console::{
        FreeConsole, GetConsoleProcessList, GetConsoleWindow,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow;
    unsafe {
        let hwnd = GetConsoleWindow();
        if !hwnd.is_null() {
            // Never hide a terminal that belongs to the user's shell: if more
            // than this process is attached, just detach from it. An
            // Explorer-created console (process list == 1) is ours to hide.
            let mut list = [0u32; 4];
            let count = GetConsoleProcessList(list.as_mut_ptr(), list.len() as u32);
            let own_console = count <= 1;
            let _ = FreeConsole();
            if own_console {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

// Keep imported constants referenced even when only some menu entries are used.
#[allow(dead_code)]
fn _unused_message_helpers() {
    let _ = (GetMessageW, NIIF_INFO, NIIF_WARNING, NIIF_ERROR);
}
