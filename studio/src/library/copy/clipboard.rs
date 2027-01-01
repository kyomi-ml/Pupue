//! CF_HDROP points at a real file. Keep that file through paste and shutdown.
//! A later successful copy can retire the previous file by identity only.
use super::files;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{io::Read, os::windows::ffi::OsStrExt, path::Path};
use tempfile::NamedTempFile;
use windows::Win32::{
    Foundation::{GlobalFree, HANDLE, HWND},
    System::{DataExchange::*, Memory::*, Ole::CF_HDROP},
    UI::Shell::DROPFILES,
};

const BUSY: &str = "rec.compactClipboardBusy";
const MAX_RECEIPTS: usize = 64;

pub(super) struct Clipboard {
    window: isize,
    sequence: u32,
}
impl Clipboard {
    pub fn begin(window: isize) -> Result<Self> {
        ensure!(window != 0, BUSY);
        // SAFETY: this reads the change counter only, never clipboard contents.
        let sequence = unsafe { GetClipboardSequenceNumber() };
        ensure!(sequence != 0, BUSY);
        Ok(Self { window, sequence })
    }

    pub fn publish(&self, path: &Path) -> Result<()> {
        let bytes = payload(path)?;
        // SAFETY: the owner is the host's window. Allocate the complete
        // moveable DROPFILES block before opening or clearing the clipboard.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let set = || -> Result<()> {
                let ptr = GlobalLock(memory).cast::<u8>();
                ensure!(!ptr.is_null(), BUSY);
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
                let _ = GlobalUnlock(memory);
                let owner = HWND(self.window as _);
                OpenClipboard(Some(owner)).context(BUSY)?;
                let _close = Open;
                // Do not replace a more recent user copy during a slow encode.
                ensure!(GetClipboardSequenceNumber() == self.sequence, BUSY);
                EmptyClipboard().context(BUSY)?;
                SetClipboardData(u32::from(CF_HDROP.0), Some(HANDLE(memory.0))).context(BUSY)?;
                Ok(())
            };
            let result = set();
            if result.is_err() {
                let _ = GlobalFree(Some(memory));
            }
            // On success the system owns the allocation.
            result
        }
    }
}
struct Open;
impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: constructed once on the thread that opened the clipboard.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn payload(path: &Path) -> Result<Vec<u8>> {
    ensure!(path.is_absolute(), "Missing clip path");
    let mut bytes = vec![0; std::mem::size_of::<DROPFILES>()];
    let offset = bytes.len() as u32;
    bytes[..4].copy_from_slice(&offset.to_le_bytes());
    bytes[16..20].copy_from_slice(&1u32.to_le_bytes()); // fWide
    for ch in path.as_os_str().encode_wide() {
        ensure!(ch != 0, "Invalid clip path");
        bytes.extend_from_slice(&ch.to_le_bytes());
    }
    bytes.extend_from_slice(&[0; 4]);
    Ok(bytes)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    // The path is never supplied by a caller or loaded from the receipt.
    token: u128,
    identity: Vec<u8>,
    signature: [u8; 32],
    // Missing or interrupted records may still back the active clipboard.
    // Only successful replacement or failed publication proves otherwise.
    #[serde(default)]
    superseded: bool,
}
impl Receipt {
    fn name(&self) -> String {
        format!("Silune Clip {:032x}.mp4", self.token)
    }
    fn retire(&self, dir: &Path) -> Result<()> {
        ensure!(files::directory(dir)? == dir, "Clip folder changed");
        let path = dir.join(self.name());
        if path.try_exists()? {
            let mut file = files::exclusive_for_cleanup(&path)?;
            let (id, links) = files::info(&file)?;
            // Forget a changed or linked copy permanently. An open file,
            // however, can be checked again after the next successful copy.
            if links == 1 && id == self.identity && files::inspect(&mut file)?.0 == self.signature {
                files::unlink(&file)?;
            }
        }
        Ok(())
    }
}

fn save(dir: &Path, receipts: &[Receipt]) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, receipts)?;
    tmp.as_file().sync_all()?;
    tmp.persist(dir.join("copies-v1.json"))?;
    Ok(())
}

pub(super) fn publish(
    mut file: NamedTempFile,
    dir: &Path,
    set: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    ensure!(
        files::directory(dir)? == dir && file.path().parent() == Some(dir),
        "Clip folder changed"
    );
    let manifest = dir.join("copies-v1.json");
    let mut receipts: Vec<Receipt> = if manifest.try_exists()? {
        let f = files::open(&manifest, false)?;
        ensure!(f.metadata()?.len() <= 32768, "Invalid clip history");
        serde_json::from_reader(f.take(32768))?
    } else {
        Vec::new()
    };
    if receipts.len() >= MAX_RECEIPTS {
        // A paste that held a file open at the last replacement may have
        // finished since then. Do not permanently lock out future copies.
        receipts.retain(|r| !r.superseded || r.retire(dir).is_err());
        ensure!(receipts.len() < MAX_RECEIPTS, BUSY);
    }
    let (identity, links) = files::info(file.as_file())?;
    ensure!(links == 1, "Linked clip");
    let mut newest = Receipt {
        token: rand::random(),
        identity,
        signature: files::inspect(file.as_file_mut())?.0,
        superseded: false,
    };
    let path = dir.join(newest.name());
    drop(file.persist_noclobber(&path)?);
    let mut locked = files::open(&path, false)?;
    let (id, links) = files::info(&locked)?;
    ensure!(
        links == 1
            && id.starts_with(&newest.identity[..20])
            && files::inspect(&mut locked)?.0 == newest.signature,
        "Clip changed before copy"
    );
    // Last-write time may settle only when the writer handle closes.
    newest.identity = id;
    // Record provenance before exposing the new path to the clipboard.
    receipts.push(newest);
    let result = save(dir, &receipts).and_then(|_| set(&path));
    drop(locked);
    let mut newest = receipts.pop().context("Missing clip receipt")?;
    if result.is_ok() {
        receipts.retain_mut(|r| {
            r.superseded = true;
            r.token != newest.token && r.retire(dir).is_err()
        });
        receipts.push(newest);
    } else if newest.retire(dir).is_err() {
        newest.superseded = true;
        receipts.push(newest);
    }
    let _ = save(dir, &receipts);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write, path::PathBuf};

    #[test]
    fn dropfiles_has_one_absolute_wide_path_and_two_terminators() -> Result<()> {
        let path = Path::new(r"D:\Мои клипы\🎞.mp4");
        let data = payload(path)?;
        assert_eq!(u32::from_le_bytes(data[..4].try_into()?), 20);
        assert_eq!(&data[4..16], &[0; 12]);
        assert_eq!(&data[16..20], &[1, 0, 0, 0]);
        let actual: Vec<u16> = data[20..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let expected: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
        assert_eq!(actual, expected);
        assert!(payload(Path::new("relative.mp4")).is_err());
        assert!(payload(Path::new("D:\\injected\0file.mp4")).is_err());
        Ok(())
    }

    fn candidate(dir: &Path) -> Result<NamedTempFile> {
        let mut f = NamedTempFile::new_in(dir)?;
        f.write_all(b"\0\0\0\x18ftypisom\0\0\0\x02isommp42")?;
        f.as_file().sync_all()?;
        Ok(f)
    }

    #[test]
    fn a_full_history_retries_expired_locks_without_retiring_the_active_copy() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = files::directory(tmp.path())?;
        let mut active = PathBuf::new();
        publish(candidate(&dir)?, &dir, |path| {
            active = path.to_owned();
            Ok(())
        })?;
        let history = || -> Result<Vec<Receipt>> {
            Ok(serde_json::from_reader(fs::File::open(
                dir.join("copies-v1.json"),
            )?)?)
        };
        let mut receipts = history()?;
        for token in 1..MAX_RECEIPTS {
            receipts.push(Receipt {
                token: token as u128,
                identity: vec![0; 28],
                signature: [0; 32],
                superseded: true,
            });
        }
        save(&dir, &receipts)?;
        let mut called = false;
        assert!(publish(candidate(&dir)?, &dir, |_| {
            called = true;
            anyhow::bail!("Clipboard changed")
        })
        .is_err());
        assert!(called && active.exists());
        assert_eq!(history()?.len(), 1);
        publish(candidate(&dir)?, &dir, |_| Ok(()))?;
        assert!(!active.exists());
        Ok(())
    }

    #[test]
    fn replacement_only_retires_confirmed_owned_copies() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = files::directory(tmp.path())?;
        let copy = || -> Result<PathBuf> {
            let mut observed = PathBuf::new();
            publish(candidate(&dir)?, &dir, |path| {
                assert!(path.exists());
                observed = path.to_owned();
                Ok(())
            })?;
            Ok(observed)
        };
        let other = dir.join("Silune Clip 00000000000000000000000000000001.mp4");
        fs::write(&other, b"unrelated")?;
        let a = copy()?;
        assert!(a.exists());
        let mut failed = PathBuf::new();
        assert!(publish(candidate(&dir)?, &dir, |path| {
            failed = path.to_owned();
            anyhow::bail!("Clipboard changed")
        })
        .is_err());
        assert!(!failed.exists() && a.exists());
        let b = copy()?;
        assert!(!a.exists() && b.exists());
        let moved = dir.join("moved.mp4");
        fs::rename(&b, &moved)?;
        fs::copy(&moved, &b)?;
        let c = copy()?;
        assert!(b.exists() && moved.exists());
        fs::hard_link(&c, dir.join("linked.mp4"))?;
        let d = copy()?;
        assert!(c.exists());
        fs::write(&d, b"edited")?;
        let e = copy()?;
        assert_eq!(fs::read(&d)?, b"edited");
        assert_eq!(fs::read(other)?, b"unrelated");
        assert!(c.exists() && e.exists());
        let reader = fs::File::open(&e)?;
        let f = copy()?;
        assert!(e.exists());
        drop(reader);
        let g = copy()?;
        assert!(!e.exists() && !f.exists() && g.exists());
        Ok(())
    }
}
