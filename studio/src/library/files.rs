//! The library indexes references. Import never moves an original. A
//! pathname from the web layer is not accepted as a playback or erase token.
use crate::replay::{sidecar, Metadata};
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::{
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::path::{Path, PathBuf};
use windows::{
    core::HSTRING,
    Win32::{Foundation::HANDLE, Storage::FileSystem::*},
};

#[derive(Clone, Debug)]
pub struct Entry {
    pub root: PathBuf,
    pub file: String,
    pub signature: [u8; 32],
    pub identity: Vec<u8>,
    pub changed: i64,
    pub bytes: i64,
    pub duration: i64,
    pub markers: i64,
}
/// Walk from the local drive outward. Return the last existing, ordinary
/// directory so a saved path cannot create children through a junction.
pub(crate) fn local_parent(path: &Path) -> Result<&Path> {
    crate::worker::check_path(path)?;
    let len = path.as_os_str().len();
    ensure!(
        len < 2048 && path.file_name().is_some(),
        "Choose a folder on a local disk"
    );
    let root = path.ancestors().last().context("Missing disk")?;
    // SAFETY: the HSTRING is live for this call and contains an absolute drive root.
    ensure!(
        matches!(
            unsafe { GetDriveTypeW(&HSTRING::from(root.as_os_str())) },
            2 | 3 | 6
        ),
        "Choose a local disk"
    );
    let mut existing = root;
    let components = path
        .ancestors()
        .take_while(|p| p.file_name().is_some())
        .collect::<Vec<_>>();
    for p in components.into_iter().rev() {
        let attrs = match p.symlink_metadata() {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => return Err(error.into()),
        };
        ensure!(
            attrs.is_dir() && attrs.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "Linked folders are not supported"
        );
        existing = p;
    }
    Ok(existing)
}
pub fn directory(path: &Path) -> Result<PathBuf> {
    ensure!(local_parent(path)? == path, "Recording folder unavailable");
    let dir = path.canonicalize()?;
    crate::worker::check_path(&dir)?;
    // Keep the normal drive prefix for the user and for SQLite keys.
    let text = dir.to_str().context("Invalid folder name")?;
    Ok(PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text)))
}
pub fn accepted(name: &str) -> bool {
    name.chars().count() <= 255
        && !name.is_empty()
        && !name.contains(['/', '\\', ':', '\0'])
        && !name.chars().any(|c| c.is_control())
        && Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                ["mp4", "m4v", "mov"]
                    .iter()
                    .any(|x| ext.eq_ignore_ascii_case(x))
            })
}
pub(crate) fn open(path: &Path, erase: bool) -> Result<File> {
    open_shared(path, erase, FILE_SHARE_READ.0)
}
pub(super) fn exclusive_for_cleanup(path: &Path) -> Result<File> {
    // A paste target may still be reading with FILE_SHARE_DELETE. Request
    // exclusive access so even that reader blocks automatic removal.
    open_shared(path, true, 0)
}
fn open_shared(path: &Path, erase: bool, share: u32) -> Result<File> {
    let mut op = OpenOptions::new();
    op.read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .share_mode(share);
    if erase {
        op.access_mode(FILE_GENERIC_READ.0 | DELETE.0);
    }
    let f = op.open(path)?;
    let meta = f.metadata()?;
    ensure!(
        meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
        "Choose a regular file"
    );
    Ok(f)
}
pub(crate) fn info(f: &File) -> Result<(Vec<u8>, u32)> {
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: this borrows an open file handle. The structure is writable until return.
    unsafe {
        GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut i)?;
    }
    let identity = [
        i.dwVolumeSerialNumber,
        i.nFileIndexHigh,
        i.nFileIndexLow,
        i.ftCreationTime.dwHighDateTime,
        i.ftCreationTime.dwLowDateTime,
        i.ftLastWriteTime.dwHighDateTime,
        i.ftLastWriteTime.dwLowDateTime,
    ];
    Ok((
        identity.into_iter().flat_map(u32::to_le_bytes).collect(),
        i.nNumberOfLinks,
    ))
}
fn be32(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?))
}
pub(super) fn atom<'a>(mut data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    while data.len() >= 8 {
        let size = be32(data)? as usize;
        if size < 8 {
            return None;
        }
        if data.get(4..8)? == kind {
            return data.get(8..data.len().min(size));
        }
        data = data.get(size..)?;
    }
    None
}
fn duration_from_header(data: &[u8]) -> Option<i64> {
    let mvhd = atom(atom(data, b"moov")?, b"mvhd")?;
    let (scale, ticks) = match mvhd.first()? {
        0 => (be32(mvhd.get(12..)?)?, u64::from(be32(mvhd.get(16..)?)?)),
        1 => (
            be32(mvhd.get(20..)?)?,
            u64::from_be_bytes(mvhd.get(24..32)?.try_into().ok()?),
        ),
        _ => return None,
    };
    let ms = ticks.checked_mul(1000)?.checked_div(u64::from(scale))?;
    (ms <= 31 * 86_400_000).then_some(ms as i64)
}
/// A bounded header and tail sample for move detection. This is not a
/// content authenticity check. Erase also requires an exact NT file identity.
pub(super) fn inspect(file: &mut File) -> Result<([u8; 32], i64)> {
    let len = file.metadata()?.len();
    ensure!(
        (24..=32 * 1024u64.pow(4)).contains(&len),
        "Invalid clip size"
    );
    let mut buf = [0; 4096];
    let head = len.min(buf.len() as u64) as usize;
    file.rewind()?;
    file.read_exact(&mut buf[..head])?;
    ensure!(
        &buf[4..8] == b"ftyp" && be32(&buf).is_some_and(|n| n >= 16 && u64::from(n) <= len),
        "Expected an MP4 family video"
    );
    let duration = duration_from_header(&buf[..head]).unwrap_or_default();
    let mut hash = Sha256::new();
    hash.update(len.to_le_bytes());
    hash.update(&buf[..head]);
    let tail = (len - head as u64).min(buf.len() as u64) as usize;
    if tail > 0 {
        file.seek(SeekFrom::End(-(tail as i64)))?;
        file.read_exact(&mut buf[..tail])?;
        hash.update(&buf[..tail]);
    }
    file.rewind()?;
    Ok((hash.finalize().into(), duration))
}
pub(super) fn markers(path: &Path) -> Option<Metadata> {
    let mut f = open(&sidecar(path), false).ok()?;
    if f.metadata().ok()?.len() > 128 * 1024 {
        return None;
    }
    let mut data = Vec::new();
    f.read_to_end(&mut data).ok()?;
    let meta: Metadata = serde_json::from_slice(&data).ok()?;
    let ms = meta.end_ticks.checked_sub(meta.start_ticks)? / 10_000;
    (meta.schema == 1
        && ms <= 31 * 86_400_000
        && meta.markers_ms.len() <= 10_000
        && meta.markers_ms.iter().all(|n| *n <= ms))
    .then_some(meta)
}
pub fn scan_file(root: &Path, name: &str) -> Result<Entry> {
    ensure!(accepted(name), "Select an MP4, M4V or MOV clip");
    let path = root.join(name);
    let mut f = open(&path, false)?;
    let m = f.metadata()?;
    let (signature, duration) = inspect(&mut f)?;
    let (duration, markers) = markers(&path)
        .map(|m| {
            (
                ((m.end_ticks - m.start_ticks) / 10_000) as i64,
                m.markers_ms.len() as i64,
            )
        })
        .unwrap_or((duration, 0));
    let identity = info(&f)?.0;
    let changed = m
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64;
    Ok(Entry {
        root: root.to_owned(),
        file: name.to_owned(),
        signature,
        identity,
        bytes: m.len() as i64,
        changed,
        duration,
        markers,
    })
}
pub fn single(path: &Path) -> Result<Entry> {
    crate::worker::check_path(path)?;
    let parent = directory(path.parent().context("Missing parent")?)?;
    scan_file(
        &parent,
        path.file_name()
            .and_then(|s| s.to_str())
            .context("Invalid file name")?,
    )
}
pub fn matches(dir: &Path, file: &str, expected: &[u8]) -> Result<File> {
    ensure!(accepted(file), "Invalid file name");
    let mut f = open(&directory(dir)?.join(file), false)?;
    ensure!(
        inspect(&mut f)?.0 == expected,
        "File changed. Rescan the folder."
    );
    Ok(f)
}
pub(super) fn remove_owned(dir: &Path, file: &str, expected: &[u8], identity: &[u8]) -> Result<()> {
    ensure!(
        accepted(file)
            && Path::new(file)
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("mp4")),
        "Only saved MP4 files are eligible"
    );
    let mut f = open(&directory(dir)?.join(file), true)?;
    let (now, links) = info(&f)?;
    ensure!(
        links == 1 && now == identity && !identity.is_empty() && inspect(&mut f)?.0 == expected,
        "This file changed or is linked. Nothing was deleted."
    );
    unlink(&f)
}

/// Call only after checking ownership on the same handle opened for erasure.
pub(crate) fn unlink(f: &File) -> Result<()> {
    let delete = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: the handle is the exact file just checked, held without write
    // or delete sharing. Names cannot be switched between the check and unlink.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(f.as_raw_handle()),
            FileDispositionInfo,
            std::ptr::from_ref(&delete).cast(),
            std::mem::size_of_val(&delete) as u32,
        )?;
    }
    Ok(())
}
