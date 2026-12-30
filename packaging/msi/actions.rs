//! Windows Installer resolves INSTALLFOLDER only after costing. Check the
//! user's final destination in the execute sequence, including silent setup.
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

#[link(name = "msi")]
extern "system" {
    fn MsiGetTargetPathW(handle: u32, folder: *const u16, path: *mut u16, size: *mut u32) -> u32;
    fn MsiGetPropertyW(handle: u32, name: *const u16, value: *mut u16, size: *mut u32) -> u32;
    fn MsiSetPropertyW(handle: u32, name: *const u16, value: *const u16) -> u32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn conflicts(dir: &Path) -> bool {
    // Fail closed on access errors and broken links. An unregistered ZIP
    // (install.ps1 -NoRegistry) owns the directory just like a registered one.
    !matches!(
        dir.join(".pupue-install.json").symlink_metadata(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    )
}

#[no_mangle]
pub extern "system" fn CheckSiluneTarget(handle: u32) -> u32 {
    let mut buf = vec![0u16; 32768];
    let mut size = buf.len() as u32;
    // SAFETY: MSI provides the active session handle. The input is NUL
    // terminated and the output capacity is in UTF-16 code units.
    let status = unsafe {
        MsiGetTargetPathW(
            handle,
            wide("INSTALLFOLDER").as_ptr(),
            buf.as_mut_ptr(),
            &mut size,
        )
    };
    if status != 0 || size == 0 || size as usize >= buf.len() {
        return 1603; // ERROR_INSTALL_FAILURE
    }
    let path = PathBuf::from(OsString::from_wide(&buf[..size as usize]));
    let blocked = !path.is_absolute() || conflicts(&path);
    // SAFETY: both UTF-16 strings live for the complete MSI call.
    unsafe {
        MsiSetPropertyW(
            handle,
            wide("SiluneZipConflict").as_ptr(),
            wide(if blocked { "1" } else { "" }).as_ptr(),
        )
    }
}

// Per-user major upgrades keep the old Run value during removal. At commit
// the owner marker points to the new folder. Read Run again to respect a user
// who disabled startup or chose another installation during setup.
const OWNER: &str = r"Software\Kyomi-ml\Silune";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const HKCU: isize = -2147483647;
#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(
        root: isize,
        subkey: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u16,
        bytes: *mut u32,
    ) -> i32;
    fn RegSetKeyValueW(
        root: isize,
        subkey: *const u16,
        name: *const u16,
        kind: u32,
        data: *const u16,
        bytes: u32,
    ) -> i32;
}
fn read_string(subkey: &str, name: &str) -> Option<String> {
    let mut buffer = vec![0u16; 32768];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: RRF_RT_REG_SZ requires a string, size includes its terminator.
    let status = unsafe {
        RegGetValueW(
            HKCU,
            wide(subkey).as_ptr(),
            wide(name).as_ptr(),
            2,
            std::ptr::null_mut(),
            buffer.as_mut_ptr(),
            &mut bytes,
        )
    };
    if status != 0 || bytes < 2 || bytes % 2 != 0 || bytes as usize > buffer.len() * 2 {
        return None;
    }
    String::from_utf16(&buffer[..bytes as usize / 2 - 1]).ok()
}
fn relocated(old: &str, new: &str, command: &str) -> Option<String> {
    let exe = |dir: &str| Path::new(dir).join("Silune.exe");
    if !Path::new(old).is_absolute()
        || !Path::new(new).is_absolute()
        || old.contains(['\0', '"'])
        || new.contains(['\0', '"'])
    {
        return None;
    }
    let raw = command
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(command);
    let next = exe(new);
    if exe(old).to_str()?.to_lowercase() != raw.to_lowercase()
        || next.to_str()?.to_lowercase() == raw.to_lowercase()
    {
        return None;
    }
    Some(format!("\"{}\"", next.display()))
}

#[no_mangle]
pub extern "system" fn RelocateSiluneRun(handle: u32) -> u32 {
    let mut buf = vec![0u16; 32768];
    let mut size = buf.len() as u32;
    // SAFETY: the MSI commit session exposes CustomActionData, measured in UTF-16 units.
    if unsafe {
        MsiGetPropertyW(
            handle,
            wide("CustomActionData").as_ptr(),
            buf.as_mut_ptr(),
            &mut size,
        )
    } != 0
        || size == 0
        || size as usize >= buf.len()
    {
        return 1603;
    }
    let Ok(old) = String::from_utf16(&buf[..size as usize]) else {
        return 1603;
    };
    let (Some(new), Some(command)) = (
        read_string(OWNER, "MsiInstallFolder"),
        read_string(RUN, "Silune"),
    ) else {
        return 0;
    };
    let Some(next) = relocated(&old, &new, &command) else {
        return 0;
    };
    let data = wide(&next);
    // SAFETY: HKCU only, with terminated names and an exact REG_SZ byte count.
    let status = unsafe {
        RegSetKeyValueW(
            HKCU,
            wide(RUN).as_ptr(),
            wide("Silune").as_ptr(),
            1,
            data.as_ptr(),
            (data.len() * 2) as u32,
        )
    };
    if status == 0 {
        0
    } else {
        1603
    }
}

#[test]
fn move_only_the_previous_owners_exact_command() {
    let old = r"C:\Old folder\";
    let new = r"D:\Screen capture";
    for run in [r#""c:\Old Folder\Silune.exe""#, r"C:\Old folder\Silune.exe"] {
        assert_eq!(
            relocated(old, new, run).as_deref(),
            Some(r#""D:\Screen capture\Silune.exe""#)
        );
        assert_eq!(relocated(old, old, run), None);
    }
    for run in [
        "",
        r"C:\Other\Silune.exe",
        r#""C:\Old folder\Silune.exe" --flag"#,
    ] {
        assert_eq!(relocated(old, new, run), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_even_an_empty_or_corrupt_receipt() {
        let dir = std::env::temp_dir().join(format!("silune-msi-action-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let receipt = dir.join(".pupue-install.json");
        assert!(!conflicts(&dir));
        std::fs::write(&receipt, b"").unwrap();
        assert!(conflicts(&dir));
        std::fs::remove_file(receipt).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
