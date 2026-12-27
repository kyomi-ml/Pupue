//! Per-user "Start with Windows" toggle for the tray app.
//!
//! Disabling removes both a Run-key entry created here and a Startup-folder
//! shortcut created by install.ps1 / the MSI autostart feature, so all three
//! install paths share the same visible state.

use std::path::{Path, PathBuf};
use windows::{
    core::{Interface, HSTRING},
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED, STGM_READ,
        },
        UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH},
    },
};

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

// A matching filename or a stale entry for another installation is not ours.
// Compare the entire command, including quoting, without resolving network paths.
fn targets_exe(command: &str, exe: &Path) -> bool {
    let target = command
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(command);
    exe.to_str()
        .is_some_and(|s| s.to_lowercase() == target.to_lowercase())
}

fn with_shell_link(read: impl FnOnce(IShellLinkW) -> Option<bool>) -> Option<bool> {
    // SAFETY: this thread owns all interfaces for the duration of the call.
    // An existing apartment with a different model also permits COM calls.
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if init.is_err() && init != RPC_E_CHANGED_MODE {
        return None;
    }
    // SAFETY: ShellLink is the in-process Windows shell class for IShellLinkW.
    let result = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
        .ok()
        .and_then(read);
    if init.is_ok() {
        // SAFETY: balance this thread's S_OK or S_FALSE after releasing the link.
        unsafe { CoUninitialize() };
    }
    result
}

fn owns_shortcut(path: &Path, exe: &Path) -> bool {
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return false;
    }
    with_shell_link(|link| {
        let file: IPersistFile = link.cast().ok()?;
        let mut buf = vec![0u16; 32768];
        // SAFETY: the UTF-16 filename lives for Load. GetPath writes only to
        // our buffer. No Resolve call, UI, executable launch or link mutation.
        unsafe {
            file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)
                .ok()?;
            link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
                .ok()?;
        }
        let end = buf.iter().position(|v| *v == 0)?;
        Some(targets_exe(&String::from_utf16(&buf[..end]).ok()?, exe))
    })
    .unwrap_or(false)
}

pub fn is_enabled() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let run_value = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .is_ok_and(|key| {
            NAMES.iter().any(|name| {
                key.get_value::<String, _>(name)
                    .is_ok_and(|s| targets_exe(&s, &exe))
            })
        });
    run_value || shortcuts().any(|path| owns_shortcut(&path, &exe))
}

fn clear_run_value(key: &winreg::RegKey, name: &str, exe: &Path) -> Result<(), String> {
    match key.get_value::<String, _>(name) {
        Ok(s) if targets_exe(&s, exe) => {}
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("проверить автозапуск: {e}")),
    }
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
    let exe = std::env::current_exe().map_err(|error| format!("current exe: {error}"))?;
    if enabled {
        let command = format!("\"{}\"", exe.display());
        let key = user
            .create_subkey(RUN_KEY)
            .map_err(|error| format!("открыть ключ автозапуска: {error}"))?
            .0;
        match key.get_value::<String, _>(VALUE_NAME) {
            Ok(s) if targets_exe(&s, &exe) => {}
            Ok(_) => return Err("Автозапуск уже использует другая копия Silune.".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("проверить автозапуск: {e}")),
        }
        key.set_value(VALUE_NAME, &command)
            .map_err(|error| format!("записать автозапуск: {error}"))?;
        clear_run_value(&key, LEGACY_NAME, &exe)?;
    } else {
        match user.open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE) {
            Ok(key) => {
                for name in NAMES {
                    clear_run_value(&key, name, &exe)?;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("открыть ключ автозапуска: {error}")),
        }
    }
    for path in shortcuts() {
        if owns_shortcut(&path, &exe) {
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

    #[test]
    fn run_ownership_requires_the_current_executable() {
        let exe = Path::new(r"D:\Тест User\Silune.exe");
        assert!(targets_exe(r#""d:\тест User\silune.EXE""#, exe));
        assert!(targets_exe(r"D:\Тест User\Silune.exe", exe));
        assert!(!targets_exe(r"D:\elsewhere\Silune.exe", exe));
        assert!(!targets_exe(r#""D:\Тест User\Silune.exe" --version"#, exe));
        assert!(!targets_exe(r#"D:\Тест User\Silune.exe.old"#, exe));
    }

    #[test]
    fn shortcut_ownership_uses_the_embedded_target() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Silune.lnk");
        let exe = temp.path().join("Silune.exe");
        std::fs::write(&exe, b"fixture").unwrap();
        let exe = std::fs::canonicalize(exe).unwrap();
        let exe = PathBuf::from(exe.to_str().unwrap().trim_start_matches(r"\\?\"));
        with_shell_link(|link| {
            let file: IPersistFile = link.cast().ok()?;
            // SAFETY: both paths are in the isolated temporary directory and
            // both UTF-16 strings live for their respective calls.
            unsafe {
                link.SetPath(&HSTRING::from(exe.as_os_str())).ok()?;
                file.Save(&HSTRING::from(path.as_os_str()), true).ok()?;
                Some(true)
            }
        })
        .expect("create isolated shortcut");
        assert!(owns_shortcut(&path, &exe));
        assert!(!owns_shortcut(&path, Path::new(r"C:\Other\Silune.exe")));
        std::fs::write(&path, b"invalid").unwrap();
        assert!(!owns_shortcut(&path, &exe));
    }
}
