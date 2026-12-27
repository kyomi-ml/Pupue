//! Small, reusable file-safety helpers for untrusted JSON/HEX/manifests:
//! read limits, regular-file/reparse/link checks, canonical path containment
//! and simple-name validation.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub const SMALL_READ_LIMIT: u64 = 4 * 1024 * 1024;

#[cfg(windows)]
fn hardlink_count(path: &Path) -> Option<u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
    unsafe { CloseHandle(handle) };
    (ok != 0).then_some(info.nNumberOfLinks)
}

/// Ensure a path exists as an ordinary file (not a symlink/reparse point or
/// directory) and optionally reject hard-linked files.
pub fn regular_file(path: &Path, allow_hardlinks: bool) -> Result<fs::Metadata, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(format!("{} is a reparse point", path.display()));
        }
        if !allow_hardlinks && hardlink_count(path).is_some_and(|links| links > 1) {
            return Err(format!("{} has multiple hard links", path.display()));
        }
    }
    Ok(meta)
}

/// Read a regular file with a hard byte limit. Rejects links/reparse points by
/// default so a seemingly local profile cannot redirect to another target.
pub fn read_limited(path: &Path, limit: u64, allow_hardlinks: bool) -> Result<Vec<u8>, String> {
    read_limited_io(path, limit, allow_hardlinks).map_err(|e| format!("{}: {e}", path.display()))
}

/// Preserve sharing violations so profile reads can retry without losing the byte cap.
pub(crate) fn read_limited_io(
    path: &Path,
    limit: u64,
    allow_hardlinks: bool,
) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, ErrorKind};
    let meta =
        regular_file(path, allow_hardlinks).map_err(|s| Error::new(ErrorKind::InvalidInput, s))?;
    let over = || {
        Error::new(
            ErrorKind::InvalidData,
            format!("file exceeds the {limit} byte limit"),
        )
    };
    if meta.len() > limit {
        return Err(over());
    }
    let mut buf = Vec::with_capacity(meta.len().min(limit) as usize);
    fs::File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > limit {
        return Err(over());
    }
    Ok(buf)
}

pub fn read_small(path: &Path) -> Result<Vec<u8>, String> {
    read_limited(path, SMALL_READ_LIMIT, false)
}

/// Canonicalize a path and require it to stay inside a canonical root.
/// The target must exist.
pub fn canonical_under(path: &Path, root: &Path) -> Result<PathBuf, String> {
    let root_c = fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let path_c = fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !path_c.starts_with(&root_c) {
        return Err(format!("{} escapes {}", path.display(), root.display()));
    }
    Ok(path_c)
}

/// A plain file name with no directory component, drive prefix or traversal.
pub fn simple_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.contains(':') {
        return false;
    }
    if name.contains('/') || name.contains('\\') || name.contains('\0') {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

/// True when a path has any symlink/reparse component. Missing tails are
/// allowed (used before creating a new file).
pub fn has_reparse_component(path: &Path) -> bool {
    let mut current = PathBuf::new();
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    for component in absolute.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if meta.file_attributes() & 0x400 != 0 {
                        return true;
                    }
                }
                if meta.file_type().is_symlink() {
                    return true;
                }
            }
            Err(_) => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn simple_names_reject_traversal_and_separators() {
        for ok in ["pupue.exe", "manifest.json", "leonardo.hex"] {
            assert!(simple_name(ok), "{ok}");
        }
        for bad in ["", ".", "..", "a/b", "a\\b", "C:evil", "..\\x", "a\0b"] {
            assert!(!simple_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn read_limit_and_regular_file_checks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.bin");
        fs::write(&path, b"hello").unwrap();
        assert_eq!(read_small(&path).unwrap(), b"hello");
        assert!(read_limited(&path, 3, false).unwrap_err().contains("limit"));
        assert!(read_small(&dir.path().join("missing")).is_err());
        assert!(read_small(dir.path()).is_err());
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"!").unwrap();
        assert_eq!(read_small(&path).unwrap(), b"hello!");
    }

    #[test]
    fn canonical_under_rejects_escape_and_accepts_children() {
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("inside.txt");
        fs::write(&inside, b"x").unwrap();
        let outside = tempfile::NamedTempFile::new().unwrap();
        assert!(canonical_under(&inside, dir.path()).is_ok());
        assert!(canonical_under(outside.path(), dir.path()).is_err());
    }
}
