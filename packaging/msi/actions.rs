//! Windows Installer resolves INSTALLFOLDER only after costing. Check the
//! user's final destination in the execute sequence, including silent setup.
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

#[link(name = "msi")]
extern "system" {
    fn MsiGetTargetPathW(handle: u32, folder: *const u16, path: *mut u16, size: *mut u32) -> u32;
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
