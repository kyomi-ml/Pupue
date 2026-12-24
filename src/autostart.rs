//! Per-user "Start with Windows" toggle for the tray app.
//!
//! Disabling removes both a Run-key entry created here and a Startup-folder
//! shortcut created by install.ps1 / the MSI autostart feature, so all three
//! install paths share the same visible state.

use std::path::PathBuf;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Pupue";

fn startup_shortcut() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| {
        PathBuf::from(base)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup")
            .join("Pupue.lnk")
    })
}

pub fn is_enabled() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let run_value = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|key| key.get_value::<String, _>(VALUE_NAME))
        .is_ok();
    run_value || startup_shortcut().is_some_and(|path| path.is_file())
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::RegKey;

    if enabled {
        let exe = std::env::current_exe().map_err(|error| format!("current exe: {error}"))?;
        let command = format!("\"{}\"", exe.display());
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(RUN_KEY)
            .map_err(|error| format!("открыть ключ автозапуска: {error}"))?
            .0;
        key.set_value(VALUE_NAME, &command)
            .map_err(|error| format!("записать автозапуск: {error}"))?;
        // Prefer the Run entry; drop an older Startup shortcut to avoid a
        // duplicate launch when the user turns autostart back on.
        if let Some(path) = startup_shortcut() {
            if path.is_file() {
                let _ = std::fs::remove_file(path);
            }
        }
    } else {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE)
            .map_err(|error| format!("открыть ключ автозапуска: {error}"))?;
        match key.delete_value(VALUE_NAME) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("удалить автозапуск: {error}")),
        }
        if let Some(path) = startup_shortcut() {
            if path.is_file() {
                std::fs::remove_file(&path)
                    .map_err(|error| format!("удалить ярлык автозапуска: {error}"))?;
            }
        }
    }
    Ok(())
}
