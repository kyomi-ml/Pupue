//! One revocable, seekable, read-only media stream. The host resolves only
//! the opaque current URL, never a path from the browser or a remote URL.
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

pub const ORIGIN: &str = "https://silune.invalid/clip/";
#[derive(Default, Clone)]
pub struct MediaGate(Arc<Mutex<Option<Grant>>>);
struct Grant {
    token: String,
    size: u64,
    reader: Arc<Reader>,
}
struct Reader {
    live: AtomicBool,
    file: Mutex<File>,
}
pub struct MediaResponse {
    pub stream: Option<IStream>,
    pub status: i32,
    pub headers: String,
}
impl MediaGate {
    pub fn enable(&self, file: File) -> Result<String> {
        let size = file.metadata()?.len();
        ensure!(size > 0, "Empty video");
        let token = format!("{ORIGIN}{:032x}", rand::random::<u128>());
        let reader = Arc::new(Reader {
            file: Mutex::new(file),
            live: AtomicBool::new(true),
        });
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = slot.replace(Grant {
            token: token.clone(),
            size,
            reader,
        }) {
            old.reader.live.store(false, Ordering::Release);
        }
        Ok(token)
    }
    pub fn revoke(&self, token: Option<&str>) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot
            .as_ref()
            .is_some_and(|g| token.is_none_or(|t| t == g.token))
        {
            if let Some(old) = slot.take() {
                old.reader.live.store(false, Ordering::Release);
            }
        }
    }
    pub fn respond(&self, url: &str, method: &str, range: Option<&str>) -> Option<MediaResponse> {
        let slot = self.0.lock().ok()?;
        let grant = slot
            .as_ref()
            .filter(|g| g.token == url && matches!(method, "GET" | "HEAD"))?;
        let total = grant.size;
        let mut headers=String::from("Content-Type: video/mp4\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nAccept-Ranges: bytes\r\n");
        let (start, end) = if let Some(spec) = range {
            let Some((start, end)) = byte_range(spec, total) else {
                headers.push_str(&format!(
                    "Content-Range: bytes */{total}\r\nContent-Length: 0"
                ));
                return Some(MediaResponse {
                    headers,
                    status: 416,
                    stream: None,
                });
            };
            headers.push_str(&format!("Content-Range: bytes {start}-{end}/{total}\r\n"));
            (start, end)
        } else {
            (0, total - 1)
        };
        let length = end - start + 1;
        headers.push_str(&format!("Content-Length: {length}"));
        let stream = (method == "GET").then(|| {
            ClipStream {
                reader: grant.reader.clone(),
                start,
                length,
                cursor: Mutex::new(0),
            }
            .into()
        });
        Some(MediaResponse {
            stream,
            headers,
            status: if range.is_some() { 206 } else { 200 },
        })
    }
}
fn byte_range(text: &str, size: u64) -> Option<(u64, u64)> {
    if size == 0 || text.len() > 80 {
        return None;
    }
    let (a, b) = text.trim().strip_prefix("bytes=")?.split_once('-')?;
    let number = |x: &str| {
        x.bytes()
            .all(|n| n.is_ascii_digit())
            .then(|| x.parse::<u64>().ok())
            .flatten()
    };
    if a.is_empty() {
        let n = number(b)?;
        return (n > 0).then_some((size.saturating_sub(n), size - 1));
    }
    let from = number(a)?;
    let to = if b.is_empty() {
        size - 1
    } else {
        number(b)?.min(size - 1)
    };
    (from <= to).then_some((from, to))
}

#[implement(IStream)]
struct ClipStream {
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
        let url = gate.enable(file).unwrap();
        assert!(gate
            .respond(&(url.clone() + "/../a"), "GET", None)
            .is_none());
        assert!(gate.respond(&url, "POST", None).is_none());
        assert!(gate.respond(&url, "HEAD", None).unwrap().stream.is_none());
        for invalid in [
            "bytes=10-",
            "bytes=0-8,20-30",
            "bytes=-0",
            "bytes=2-1",
            "bytes=18446744073709551616-",
            "bytes=+1-",
            "bytes=",
        ] {
            assert_eq!(
                gate.respond(&url, "GET", Some(invalid)).unwrap().status,
                416
            );
        }
        assert_eq!(byte_range("bytes=-2", 10), Some((8, 9)));
        assert_eq!(byte_range("bytes=7-", 10), Some((7, 9)));
        assert_eq!(byte_range("bytes=0-1000", 10), Some((0, 9)));
        let reply = gate.respond(&url, "GET", Some("bytes=3-5")).unwrap();
        assert_eq!(reply.status, 206);
        assert!(reply.headers.contains("Content-Range: bytes 3-5/10"));
        let s = reply.stream.unwrap();
        let mut buf = [0u8; 10];
        let mut n = 0;
        // SAFETY: the array has space for all requested bytes.
        unsafe {
            assert_eq!(s.Read(buf.as_mut_ptr().cast(), 10, Some(&mut n)), S_FALSE);
            assert_eq!(&buf[..n as usize], b"345");
            s.Seek(-1, STREAM_SEEK_END, None).unwrap();
            assert_eq!(s.Read(buf.as_mut_ptr().cast(), 1, Some(&mut n)), S_OK);
            assert_eq!(buf[0], b'5');
            assert!(s.Seek(-1, STREAM_SEEK_SET, None).is_err());
            gate.revoke(Some(&url));
            assert_eq!(s.Read(buf.as_mut_ptr().cast(), 1, None), STG_E_REVERTED);
        }
        assert!(gate.respond(&url, "GET", None).is_none());
    }
}
