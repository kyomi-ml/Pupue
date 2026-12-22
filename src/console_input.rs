//! Console input helpers for the native runtime.
//!
//! Crossterm reads raw key events in terminal_panel. These helpers only answer
//! whether a real terminal is attached so redirected runs stay machine-readable.

use std::io::{IsTerminal, Stdin, Stdout};
use std::sync::atomic::{AtomicBool, Ordering};

pub fn interactive() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

pub fn stdin_tty(_stdin: &Stdin) -> bool {
    std::io::stdin().is_terminal()
}

pub fn stdout_tty(_stdout: &Stdout) -> bool {
    std::io::stdout().is_terminal()
}

/// True when the process console currently owns the foreground window.
#[cfg(windows)]
pub fn console_focused() -> bool {
    use windows_sys::Win32::System::Console::GetConsoleWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    unsafe {
        let console = GetConsoleWindow();
        if console.is_null() {
            return false;
        }
        let foreground = GetForegroundWindow();
        if foreground.is_null() {
            return false;
        }
        if foreground == console {
            return true;
        }
        // Windows Terminal hosts the console in a different top-level window;
        // match it by process id as a best effort.
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        let mut pid = 0u32;
        GetWindowThreadProcessId(foreground, &mut pid);
        pid == GetCurrentProcessId()
    }
}

#[cfg(not(windows))]
pub fn console_focused() -> bool {
    true
}

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
unsafe extern "system" fn console_ctrl_handler(event: u32) -> i32 {
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT,
    };
    if matches!(
        event,
        CTRL_C_EVENT
            | CTRL_BREAK_EVENT
            | CTRL_CLOSE_EVENT
            | CTRL_LOGOFF_EVENT
            | CTRL_SHUTDOWN_EVENT
    ) {
        SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
        1
    } else {
        0
    }
}

/// Install a console control handler for Ctrl+C/Break, console close, logoff
/// and shutdown. The handler only sets an atomic flag; the main loop performs
/// the confirmed STOP and cleanup. Returns true when Windows accepted the
/// handler.
#[cfg(windows)]
pub fn install_shutdown_handler() -> bool {
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(console_ctrl_handler), 1)
            != 0
    }
}

#[cfg(not(windows))]
pub fn install_shutdown_handler() -> bool {
    false
}

/// True after Ctrl+C/Break/Close/Logoff/Shutdown was observed.
pub fn shutdown_requested() -> bool {
    SHUTDOWN_REQUESTED.load(Ordering::SeqCst)
}

/// Clear the flag at the start of a new Run (tests / embedded use).
pub fn reset_shutdown_requested() {
    SHUTDOWN_REQUESTED.store(false, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shutdown_flag_round_trips() {
        reset_shutdown_requested();
        assert!(!shutdown_requested());
        SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
        assert!(shutdown_requested());
        reset_shutdown_requested();
        assert!(!shutdown_requested());
    }
}
