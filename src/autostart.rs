//! Per-user "Start with Windows" toggle for the tray app.
//!
//! Disabling removes both a Run-key entry created here and a Startup-folder
//! shortcut created by install.ps1 / the MSI autostart feature, so all three
//! install paths share the same visible state.

use std::path::PathBuf;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Silune";
const LEGACY_NAME: &str = "Pupue";
const NAMES: [&str; 2] = [VALUE_NAME, LEGACY_NAME];

fn startup_shortcuts(base: PathBuf) -> [PathBuf; 2] {
    let dir = base.join(r"Microsoft\Windows\Start Menu\Programs\Startup");
    NAMES.map(|name| dir.join(format!("{name}.lnk")))
}

fn shortcuts() -> impl Iterator<Item = PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .into_iter()
        .flat_map(startup_shortcuts)
}

pub fn is_enabled() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let run_value = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .is_ok_and(|key| {
            NAMES
                .iter()
                .any(|name| key.get_value::<String, _>(name).is_ok())
        });
    run_value || shortcuts().any(|path| path.is_file())
}

fn clear_run_value(key: &winreg::RegKey, name: &str) -> Result<(), String> {
    match key.delete_value(name) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("удалить автозапуск: {error}")),
    }
}

/// Read-only checks never mutate Windows state. Only an explicit toggle
/// consolidates old and new entries and avoids starting the app twice.
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::RegKey;

    let user = RegKey::predef(HKEY_CURRENT_USER);
    if enabled {
        let exe = std::env::current_exe().map_err(|error| format!("current exe: {error}"))?;
        let command = format!("\"{}\"", exe.display());
        let key = user
            .create_subkey(RUN_KEY)
            .map_err(|error| format!("открыть ключ автозапуска: {error}"))?
            .0;
        key.set_value(VALUE_NAME, &command)
            .map_err(|error| format!("записать автозапуск: {error}"))?;
        clear_run_value(&key, LEGACY_NAME)?;
    } else {
        match user.open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE) {
            Ok(key) => {
                for name in NAMES {
                    clear_run_value(&key, name)?;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("открыть ключ автозапуска: {error}")),
        }
    }
    for path in shortcuts() {
        if path.is_file() {
            std::fs::remove_file(&path)
                .map_err(|error| format!("удалить ярлык автозапуска: {error}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_shortcuts_are_resolved_in_the_same_user_folder() {
        let [current, legacy] = startup_shortcuts(PathBuf::from(r"D:\Test User\AppData\Roaming"));
        assert!(current.ends_with(r"Programs\Startup\Silune.lnk"));
        assert!(legacy.ends_with(r"Programs\Startup\Pupue.lnk"));
        assert_eq!(current.parent(), legacy.parent());
    }
}
