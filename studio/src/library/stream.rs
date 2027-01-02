//! A short-lived token selects a revocable, seekable, read-only stream.
//! File selection and identity checks remain inside the library worker.
use anyhow::{ensure, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use windows::{
    core::{implement, Error, Ref, HRESULT},
    Win32::{Foundation::*, System::Com::*},
};

#[derive(Default, Clone)]
pub struct MediaGate(Arc<Mutex<Option<Grant>>>);
struct Grant {
    token: String,
    clip: Option<i64>,
    size: u64,
    reader: Arc<Reader>,
}
struct Reader {
    live: AtomicBool,
    file: Mutex<File>,
}
impl MediaGate {
    pub fn enable(&self, file: File) -> Result<String> {
        self.enable_for_clip(file, None)
    }
    pub(super) fn enable_for_clip(&self, file: File, clip: Option<i64>) -> Result<String> {
        let size = file.metadata()?.len();
        ensure!(size > 0, "Empty video");
        let token = format!("{:032x}", rand::random::<u128>());
        let reader = Arc::new(Reader {
            file: Mutex::new(file),
            live: AtomicBool::new(true),
        });
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = slot.replace(Grant {
            token: token.clone(),
            clip,
            size,
            reader,
        }) {
            old.reader.live.store(false, Ordering::Release);
        }
        Ok(token)
    }
    pub fn revoke(&self, token: Option<&str>) {
        self.revoke_if(|g| token.is_none_or(|t| t == g.token));
    }
    pub(super) fn revoke_clip(&self, id: i64) {
        self.revoke_if(|g| g.clip == Some(id));
    }
    fn revoke_if(&self, matches: impl FnOnce(&Grant) -> bool) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(matches) {
            if let Some(old) = slot.take() {
                old.reader.live.store(false, Ordering::Release);
            }
        }
    }
    pub fn stream(&self, token: &str) -> Option<IStream> {
        self.without_tracks(token, Vec::new())
    }
    pub(super) fn without_tracks(&self, token: &str, skip: Vec<u64>) -> Option<IStream> {
        let slot = self.0.lock().ok()?;
        let grant = slot.as_ref().filter(|g| g.token == token)?;
        Some(
            ClipStream {
                skip: skip.into(),
                reader: grant.reader.clone(),
                start: 0,
                length: grant.size,
                cursor: Mutex::new(0),
            }
            .into(),
        )
    }
}

#[implement(IStream)]
struct ClipStream {
    skip: Arc<[u64]>,
    reader: Arc<Reader>,
    start: u64,
    length: u64,
    cursor: Mutex<u64>,
}
impl ISequentialStream_Impl for ClipStream_Impl {
    fn Read(&self, data: *mut core::ffi::c_void, count: u32, read: *mut u32) -> HRESULT {
        // SAFETY: ISequentialStream supplies a writable buffer of count bytes
        // and optionally an output DWORD. Do not retain either borrow.
        if !read.is_null() {
            unsafe { read.write(0) }
        }
        if count == 0 {
            return S_OK;
        }
        if data.is_null() {
            return E_POINTER;
        }
        if !self.reader.live.load(Ordering::Acquire) {
            return STG_E_REVERTED;
        }
        let Ok(mut pos) = self.cursor.lock() else {
            return STG_E_READFAULT;
        };
        let Ok(mut f) = self.reader.file.lock() else {
            return STG_E_READFAULT;
        };
        let size = self.length.saturating_sub(*pos).min(u64::from(count)) as usize;
        if size == 0 {
            return S_FALSE;
        }
        if f.seek(SeekFrom::Start(self.start + *pos)).is_err() {
            return STG_E_READFAULT;
        }
        // SAFETY: size <= count, nonzero and the caller owns this output span.
        let dst = unsafe {
            data.cast::<u8>().write_bytes(0, size);
            std::slice::from_raw_parts_mut(data.cast::<u8>(), size)
        };
        if f.read_exact(dst).is_err() {
            return STG_E_READFAULT;
        }
        // In an audio-only view, signal unrelated audio track headers as
        // four-byte 'free' boxes. Payload sizes and every offset stay valid.
        // Changes are confined to this output span, even across a split read.
        for &offset in self.skip.iter() {
            let first = self.start + *pos;
            let begin = offset.max(first);
            let end = (offset + 4).min(first + size as u64);
            if begin < end {
                dst[(begin - first) as usize..(end - first) as usize]
                    .copy_from_slice(&b"free"[(begin - offset) as usize..(end - offset) as usize]);
            }
        }
        *pos += size as u64;
        if !read.is_null() {
            unsafe { read.write(size as u32) }
        }
        if size == count as usize {
            S_OK
        } else {
            S_FALSE
        }
    }
    fn Write(&self, _: *const core::ffi::c_void, _: u32, _: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}
impl IStream_Impl for ClipStream_Impl {
    fn Seek(
        &self,
        delta: i64,
        origin: STREAM_SEEK,
        new_pos: *mut u64,
    ) -> windows::core::Result<()> {
        let mut pos = self
            .cursor
            .lock()
            .map_err(|_| Error::from_hresult(STG_E_READFAULT))?;
        let base = match origin {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => *pos,
            STREAM_SEEK_END => self.length,
            _ => return Err(Error::from_hresult(STG_E_INVALIDFUNCTION)),
        };
        *pos = base
            .checked_add_signed(delta)
            .ok_or_else(|| Error::from_hresult(STG_E_SEEKERROR))?;
        // SAFETY: user of IStream may omit the result pointer.
        if !new_pos.is_null() {
            unsafe { new_pos.write(*pos) }
        }
        Ok(())
    }
    fn Stat(&self, out: *mut STATSTG, _: &STATFLAG) -> windows::core::Result<()> {
        if out.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        // SAFETY: caller provides an output STATSTG. Stream has no physical name.
        unsafe {
            out.write(STATSTG {
                cbSize: self.length,
                r#type: STGTY_STREAM.0 as u32,
                ..Default::default()
            })
        };
        Ok(())
    }
    fn Clone(&self) -> windows::core::Result<IStream> {
        let at = *self
            .cursor
            .lock()
            .map_err(|_| Error::from_hresult(STG_E_READFAULT))?;
        Ok(ClipStream {
            skip: self.skip.clone(),
            reader: self.reader.clone(),
            start: self.start,
            length: self.length,
            cursor: Mutex::new(at),
        }
        .into())
    }
    fn SetSize(&self, _: u64) -> windows::core::Result<()> {
        Err(Error::from_hresult(STG_E_ACCESSDENIED))
    }
    fn CopyTo(
        &self,
        _: Ref<IStream>,
        _: u64,
        _: *mut u64,
        _: *mut u64,
    ) -> windows::core::Result<()> {
        Err(Error::from_hresult(E_NOTIMPL))
    }
    fn Commit(&self, _: &STGC) -> windows::core::Result<()> {
        Err(Error::from_hresult(STG_E_ACCESSDENIED))
    }
    fn Revert(&self) -> windows::core::Result<()> {
        Err(Error::from_hresult(E_NOTIMPL))
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> windows::core::Result<()> {
        Err(Error::from_hresult(E_NOTIMPL))
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> windows::core::Result<()> {
        Err(Error::from_hresult(E_NOTIMPL))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn only_a_selected_file_can_be_read_and_ranges_are_bounded() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"0123456789").unwrap();
        let gate = MediaGate::default();
        let token = gate.enable(file).unwrap();
        assert_eq!(token.len(), 32);
        assert!(gate.stream(&(token.clone() + "/../a")).is_none());
        assert!(gate.stream("C:\\foo.mp4").is_none());
        let stream = gate.stream(&token).unwrap();
        let mut bytes = [0u8; 12];
        let mut n = 0;
        // SAFETY: all buffers and output lengths cover the requested byte counts.
        unsafe {
            stream.Seek(3, STREAM_SEEK_SET, None).unwrap();
            let second = stream.Clone().unwrap();
            assert_eq!(
                stream.Read(bytes.as_mut_ptr().cast(), 3, Some(&mut n)),
                S_OK
            );
            assert_eq!(&bytes[..n as usize], b"345");
            assert_eq!(
                second.Read(bytes.as_mut_ptr().cast(), 12, Some(&mut n)),
                S_FALSE
            );
            assert_eq!(&bytes[..n as usize], b"3456789");
            stream.Seek(-1, STREAM_SEEK_END, None).unwrap();
            assert_eq!(
                stream.Read(bytes.as_mut_ptr().cast(), 1, Some(&mut n)),
                S_OK
            );
            assert_eq!(bytes[0], b'9');
            assert!(stream.Seek(-1, STREAM_SEEK_SET, None).is_err());
            assert_eq!(
                stream.Write(bytes.as_ptr().cast(), 1, None),
                STG_E_ACCESSDENIED
            );
            gate.revoke(Some("other"));
            assert!(gate.stream(&token).is_some());
            gate.revoke(Some(&token));
            for s in [&stream, &second] {
                assert_eq!(s.Read(bytes.as_mut_ptr().cast(), 1, None), STG_E_REVERTED);
            }
        }
        assert!(gate.stream(&token).is_none());
    }
}
