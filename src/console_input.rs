//! Console input helpers for the native runtime.
//!
//! Crossterm reads raw key events in terminal_panel. These helpers only answer
//! whether a real terminal is attached so redirected runs stay machine-readable.

use std::io::{IsTerminal, Stdin, Stdout};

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
