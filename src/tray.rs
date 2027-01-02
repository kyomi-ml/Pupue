//! The system tray reopens the existing Silune frame or requests a safe exit.
//! Its hidden message receiver never owns a second editor.

#![cfg(windows)]
#[cfg(test)]
mod tests;
mod theme;

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_ERROR, NIIF_INFO,
    NIIF_NOSOUND, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, IsWindowVisible, KillTimer, LoadIconW, PeekMessageW,
    PostMessageW, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
    TrackPopupMenu, TranslateMessage, UnregisterClassW, HMENU, MF_GRAYED, MF_SEPARATOR, MF_STRING,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CONTEXTMENU, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
};

/// True while the modal tray context menu is open. The main loop is inside
/// TrackPopupMenu then, so the watchdog must not treat the user's menu time as
/// a stalled capture loop.
static MENU_OPEN: AtomicBool = AtomicBool::new(false);

pub fn menu_is_open() -> bool {
    MENU_OPEN.load(Ordering::SeqCst)
}

const TRAY_CALLBACK: u32 = WM_APP + 41;
/// Notification-area click event saved by the window procedure. Handled in
/// WndProc (not only via PeekMessage) because the shell may deliver the
/// callback with SendNotifyMessage; the modal menu is opened by poll() next.
static TRAY_EVENT: AtomicU32 = AtomicU32::new(0);
/// Active tray window handle for notifications emitted while the runner is
/// blocked in the firmware wizard (no Tray reference is available there).
static ACTIVE_TRAY: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
static REINSTALL: AtomicBool = AtomicBool::new(false);
const RETRY_TIMER: usize = 1;
const RETRY_DELAYS: [u32; 3] = [500, 1000, 2000];

pub(crate) fn available() -> bool {
    ACTIVE_TRAY.load(Ordering::Acquire) != 0
}
const WM_LBUTTONUP_EVENT: u32 = WM_LBUTTONUP;
const NIN_SELECT: u32 = 0x0400;
const NIN_KEYSELECT: u32 = 0x0401;
const TRAY_ID: u32 = 1;
const CLASS_NAME: &str = "PupueTrayWindow";

const SW_HIDE: i32 = 0;
const IDI_APPLICATION: usize = 32512;

const ID_EXIT: u32 = 109;
const ID_CONTROL_CENTER: u32 = 118;
const ID_REPLAY: u32 = 120;
static REPLAY_OWNER: AtomicIsize = AtomicIsize::new(0);
static MEDIA: std::sync::Mutex<Option<Media>> = std::sync::Mutex::new(None);
#[derive(Clone, PartialEq, Eq)]
struct Media {
    high_contrast: bool,
    status: String,
    save: String,
    exit: String,
    session: Option<u64>,
}
pub(crate) const SAVE_REPLAY: u32 = WM_APP + 43;
pub(crate) fn media_state(frame: isize, app: &silune_desktop::App) {
    let (label, session) = app.capture_badge();
    let high_contrast = app.high_contrast();
    let save = app.t("rec.saveNow");
    let exit = app.t("rec.exitApp");
    REPLAY_OWNER.store(frame, Ordering::Release);
    if let Ok(mut current) = MEDIA.lock() {
        if current.as_ref().is_some_and(|s| {
            s.high_contrast == high_contrast
                && s.status == label
                && s.session == session
                && s.save == save
                && s.exit == exit
        }) {
            return;
        }
        *current = Some(Media {
            high_contrast,
            status: label.into(),
            save: save.into(),
            exit: exit.into(),
            session,
        });
    }
}
pub(crate) fn clear_media(frame: isize) {
    if REPLAY_OWNER
        .compare_exchange(frame, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        if let Ok(mut s) = MEDIA.lock() {
            *s = None;
        }
    }
}

// Cached runner state for the status label. Updated by Runner::sync_tray_state
// before every render; the tray does not keep a second copy of session state.
static MENU_STATE: AtomicU32 = AtomicU32::new(0);
const MENU_PAUSED: u32 = 1 << 0;
const MENU_TRIGGER_ON: u32 = 1 << 1;
const MENU_OBSERVING: u32 = 1 << 2;
const MENU_RESUMABLE: u32 = 1 << 3;
const MENU_STOP_UNCONFIRMED: u32 = 1 << 4;

pub enum MenuSession {
    Active,
    Paused,
    Observing {
        resumable: bool,
        stop_unconfirmed: bool,
    },
}

pub fn set_menu_state(session: MenuSession, trigger_on: bool) {
    MENU_STATE.store(menu_flags(session, trigger_on), Ordering::SeqCst);
}

fn menu_flags(session: MenuSession, trigger_on: bool) -> u32 {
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
        )
    };
    assert_eq!(flags(true, true), MENU_OBSERVING | MENU_STOP_UNCONFIRMED);
    assert_eq!(flags(false, false), MENU_OBSERVING);
    assert_eq!(flags(false, true), MENU_OBSERVING | MENU_RESUMABLE);
    assert_eq!(menu_flags(MenuSession::Active, true), MENU_TRIGGER_ON);
    assert_eq!(menu_flags(MenuSession::Paused, false), MENU_PAUSED);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    ControlCenter,
    Exit,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_wide<const N: usize>(dst: &mut [u16; N], text: &str) {
    dst.fill(0);
    let mut at = 0;
    for ch in text.chars() {
        let end = at + ch.len_utf16();
        if end >= N {
            break;
        }
        ch.encode_utf16(&mut dst[at..end]);
        at = end;
    }
}

#[test]
fn tray_labels_preserve_complete_utf16_characters_and_the_terminator() {
    let mut dst = [0; 5];
    copy_wide(&mut dst, "A🎞B");
    assert_eq!(String::from_utf16(&dst[..4]).unwrap(), "A🎞B");
    assert_eq!(dst[4], 0);
    copy_wide(&mut dst, "Abi🎞");
    assert_eq!(dst, [65, 98, 105, 0, 0]);
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if (msg != 0 && TASKBAR_CREATED.get() == Some(&msg))
        || (msg == WM_TIMER && wparam == RETRY_TIMER)
    {
        // Explorer discards all notification icons when its taskbar restarts.
        // Reinstall outside the callback: Shell_NotifyIconW can send messages.
        KillTimer(hwnd, RETRY_TIMER);
        ACTIVE_TRAY.store(0, Ordering::Release);
        REINSTALL.store(true, Ordering::Release);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        return 0;
    }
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
            PostMessageW(hwnd, WM_NULL, 0, 0);
        }
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub struct Tray {
    hwnd: HWND,
    icon: isize,
    tooltip: String,
    installed: bool,
    retries: usize,
}

impl Tray {
    pub fn new() -> Result<Self, String> {
        unsafe {
            TASKBAR_CREATED.get_or_init(|| RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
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
            let title = wide("Silune · tray");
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
                UnregisterClassW(class.as_ptr(), module);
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
                tooltip,
                installed: false,
                retries: 0,
            };
            tray.install()?;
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

    fn install(&mut self) -> Result<(), String> {
        let data = self.notify_data(NIF_MESSAGE | NIF_ICON | NIF_TIP);
        // A duplicate TaskbarCreated broadcast can arrive after a successful add.
        // SAFETY: data owns all strings and the receiver window is still alive.
        let ok = unsafe {
            Shell_NotifyIconW(NIM_ADD, &data) != 0 || Shell_NotifyIconW(NIM_MODIFY, &data) != 0
        };
        if !ok {
            return Err("Shell_NotifyIconW(NIM_ADD) failed".into());
        }
        self.installed = true;
        self.retries = 0;
        ACTIVE_TRAY.store(self.hwnd as isize, Ordering::SeqCst);
        Ok(())
    }

    pub(crate) fn status_change(&self, label: &str) -> Option<String> {
        (self.tooltip.split_once(" · ").map(|(_, text)| text) != Some(label))
            .then(|| format!("Silune {} · {label}", crate::VERSION))
    }

    pub fn update_tooltip(&mut self, tooltip: &str) {
        if self.tooltip == tooltip {
            return;
        }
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
        self.event()
    }
    pub(crate) fn event(&mut self) -> Option<TrayCommand> {
        if REINSTALL.swap(false, Ordering::AcqRel) {
            self.installed = false;
            if self.install().is_err() {
                // Only a taskbar restart needs retries. Do not poll while idle.
                // SAFETY: the tray owns this timer and cancels it on drop.
                let retry = RETRY_DELAYS.get(self.retries).is_some_and(|delay| unsafe {
                    SetTimer(self.hwnd, RETRY_TIMER, *delay, None) != 0
                });
                if retry {
                    self.retries += 1;
                } else {
                    self.retries = 0;
                    let frame = REPLAY_OWNER.load(Ordering::Acquire);
                    // SAFETY: IsWindowVisible checks the handle without borrowing it.
                    if frame != 0 && unsafe { IsWindowVisible(frame as HWND) } == 0 {
                        return Some(TrayCommand::ControlCenter);
                    }
                }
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

    unsafe fn show_menu(&mut self) -> Option<TrayCommand> {
        let menu_state = MENU_STATE.load(Ordering::SeqCst);
        let media = MEDIA.lock().ok().and_then(|state| state.clone());
        let target = REPLAY_OWNER.load(Ordering::Acquire);
        let mut point = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        if GetCursorPos(&mut point) == 0 {
            return None;
        }
        let selected = {
            let _theme = theme::dark_menu(media.as_ref().is_some_and(|s| s.high_contrast));
            let menu = Popup::new(menu_state, media.as_ref())?;
            SetForegroundWindow(self.hwnd);
            MENU_OPEN.store(true, Ordering::SeqCst);
            let id = TrackPopupMenu(
                menu.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                self.hwnd,
                std::ptr::null(),
            ) as u32;
            MENU_OPEN.store(false, Ordering::SeqCst);
            id
        };
        PostMessageW(self.hwnd, WM_NULL, 0, 0);
        match selected {
            ID_REPLAY => {
                if target != 0 && REPLAY_OWNER.load(Ordering::Acquire) == target {
                    if let Some(session) = media.and_then(|m| m.session) {
                        PostMessageW(target as _, SAVE_REPLAY, session as usize, 0);
                    }
                }
                None
            }
            ID_CONTROL_CENTER => Some(TrayCommand::ControlCenter),
            ID_EXIT => Some(TrayCommand::Exit),
            _ => None,
        }
    }
}

/// Keep every item a native string, including the optional replay command.
/// USER32 owns the metrics, selection, separators and accessibility labels.
struct Popup(HMENU);

impl Popup {
    fn new(menu_state: u32, media: Option<&Media>) -> Option<Self> {
        // SAFETY: the popup is owned by this scope and never attached to a window.
        let handle = unsafe { CreatePopupMenu() };
        if handle.is_null() {
            return None;
        }
        let menu = Self(handle);
        let label = if menu_state & MENU_STOP_UNCONFIRMED != 0 {
            "Открыть Silune · STOP не подтверждён"
        } else if menu_state & MENU_OBSERVING != 0 {
            "Открыть Silune · Наблюдение"
        } else if menu_state & MENU_PAUSED != 0 {
            "Открыть Silune · Пауза"
        } else if menu_state & MENU_TRIGGER_ON != 0 {
            "Открыть Silune · Триггер включён"
        } else {
            "Открыть Silune"
        };
        if let Some(s) = media {
            menu.append(
                MF_STRING,
                ID_CONTROL_CENTER,
                &format!("Silune · {}", s.status),
            )?;
            if s.session.is_some() {
                menu.append(MF_STRING, ID_REPLAY, &s.save)?;
            }
            if menu_state & MENU_STOP_UNCONFIRMED != 0 {
                menu.append(MF_STRING | MF_GRAYED, 0, label)?;
            }
        } else {
            menu.append(MF_STRING, ID_CONTROL_CENTER, label)?;
        }
        menu.append(MF_SEPARATOR, 0, "")?;
        menu.append(
            MF_STRING,
            ID_EXIT,
            media.map_or("STOP и выход", |s| &s.exit),
        )?;
        Some(menu)
    }

    fn append(&self, flags: u32, id: u32, label: &str) -> Option<()> {
        let text = wide(label);
        // SAFETY: USER32 copies the terminated label before returning.
        (unsafe { AppendMenuW(self.0, flags, id as usize, text.as_ptr()) } != 0).then_some(())
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: this is the only owner, including after a partial build.
        unsafe { DestroyMenu(self.0) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            KillTimer(self.hwnd, RETRY_TIMER);
            REINSTALL.store(false, Ordering::Release);
            TRAY_EVENT.store(0, Ordering::Release);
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
