//! Fixed-format local transport from Silune to a Frame Server media source.
//! A new random channel is generated on each explicit start. The sender
//! cannot block on a slow client and frames are never written to disk.
#![deny(unsafe_op_in_unsafe_fn)]
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, SECURITY_ATTRIBUTES},
    Storage::FileSystem::*,
    System::{Pipes::*, SystemInformation::GetTickCount64},
};
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
pub const FPS: u32 = 30;
pub const BYTES: usize = (WIDTH * HEIGHT * 3 / 2) as usize;
pub const CLASS: u128 = 0x5f69da1d_132a_4ed9_8a70_981951d9ccc5;
pub const CLASS_NAME: &str = "{5F69DA1D-132A-4ED9-8A70-981951D9CCC5}";
pub const ROUTE: u128 = 0x0814fb14_fc06_42dd_b8af_decd41f8ae6d;
const HEADER: usize = 8;
const SIZE: usize = BYTES + HEADER;
const STALE_MS: u64 = 250;

fn name(id: u128) -> Vec<u16> {
    format!(r"\\.\pipe\Silune.Frame.v1.{id:032x}")
        .encode_utf16()
        .chain([0])
        .collect()
}
fn handle(raw: HANDLE) -> io::Result<OwnedHandle> {
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the two Create* APIs return an owned handle on success.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}
fn now() -> u64 {
    // SAFETY: accepts no pointers, clocks are shared across local sessions.
    unsafe { GetTickCount64() }
}
pub struct Publisher {
    pipe: OwnedHandle,
    packet: Vec<u8>,
    connected: bool,
}
impl Publisher {
    pub fn bind(id: u128) -> io::Result<Self> {
        if id == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut acl = null_mut();
        let name = name(id);
        // Only the owner may operate the pipe. Frame Server (Local Service)
        // and System may read it locally. No Everyone, network or inherited ACEs.
        let sddl = windows_sys::core::w!("D:P(A;;GA;;;OW)(A;;GR;;;LS)(A;;GR;;;SY)");
        // SAFETY: the descriptor lives through CreateNamedPipeW. LocalFree
        // matches the security-descriptor allocator even on pipe failures.
        let pipe = unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl,
                SDDL_REVISION_1,
                &mut acl,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: acl,
                bInheritHandle: 0,
            };
            let result = handle(CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_MESSAGE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                SIZE as u32,
                0,
                50,
                &sa,
            ));
            LocalFree(acl);
            result?
        };
        Ok(Self {
            pipe,
            packet: vec![],
            connected: false,
        })
    }
    pub fn connected(&mut self) -> bool {
        if !self.connected {
            // SAFETY: this is a synchronous PIPE_NOWAIT endpoint. A newly
            // disconnected instance must be reset before accepting a new reader.
            unsafe {
                let p = self.pipe.as_raw_handle();
                self.connected =
                    ConnectNamedPipe(p, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED;
                if !self.connected && GetLastError() == ERROR_NO_DATA {
                    DisconnectNamedPipe(p);
                }
            }
        }
        self.connected
    }
    pub fn send(&mut self, frame: &[u8]) -> io::Result<bool> {
        if frame.len() != BYTES {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if !self.connected() {
            return Ok(false);
        }
        self.packet.resize(SIZE, 0);
        self.packet[..HEADER].copy_from_slice(&now().to_le_bytes());
        self.packet[HEADER..].copy_from_slice(frame);
        let mut sent = 0;
        // SAFETY: WriteFile borrows the packet synchronously and never retains
        // its pointer. A full nonblocking message pipe accepts zero bytes.
        unsafe {
            let p = self.pipe.as_raw_handle();
            if WriteFile(p, self.packet.as_ptr(), SIZE as u32, &mut sent, null_mut()) == 0 {
                let e = io::Error::last_os_error();
                self.connected = false;
                DisconnectNamedPipe(p);
                if matches!(
                    e.raw_os_error().map(|n| n as u32),
                    Some(ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED)
                ) {
                    return Ok(false);
                }
                return Err(e);
            }
        }
        Ok(sent as usize == SIZE)
    }
}
impl Drop for Publisher {
    fn drop(&mut self) {
        if self.connected {
            // SAFETY: only this publisher owns the server handle. Discard unread frames.
            unsafe {
                DisconnectNamedPipe(self.pipe.as_raw_handle());
            }
        }
    }
}

pub struct Subscriber {
    id: u128,
    pipe: Option<OwnedHandle>,
    packet: Vec<u8>,
    valid: bool,
}
impl Subscriber {
    pub fn new(id: u128) -> Self {
        Self {
            id,
            pipe: None,
            packet: vec![],
            valid: false,
        }
    }
    pub fn connect(&mut self) -> io::Result<()> {
        if self.id == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if self.pipe.is_none() {
            // SAFETY: only a local, fixed-prefix, hex-only pipe name is accepted.
            // Supplying SQOS prevents the peer from impersonating Frame Server.
            self.pipe = Some(handle(unsafe {
                CreateFileW(
                    name(self.id).as_ptr(),
                    GENERIC_READ,
                    0,
                    null(),
                    OPEN_EXISTING,
                    SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
                    null_mut(),
                )
            })?);
        }
        Ok(())
    }
    fn receive(&mut self) -> io::Result<()> {
        self.connect()?;
        let p = self
            .pipe
            .as_ref()
            .ok_or(io::ErrorKind::NotConnected)?
            .as_raw_handle();
        let mut available = 0;
        let mut message = 0;
        // SAFETY: the only reader peeks at the next complete message. The
        // client requests exactly SIZE bytes, without blocking on an empty pipe.
        unsafe {
            if PeekNamedPipe(p, null_mut(), 0, null_mut(), &mut available, &mut message) == 0 {
                return Err(io::Error::last_os_error());
            }
            if available == 0 {
                return Ok(());
            }
            if available < SIZE as u32 || message != SIZE as u32 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.packet.resize(SIZE, 0);
            let mut used = 0;
            if ReadFile(
                p,
                self.packet.as_mut_ptr(),
                SIZE as u32,
                &mut used,
                null_mut(),
            ) == 0
                || used != SIZE as u32
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.valid = true;
        }
        Ok(())
    }
    pub fn latest(&mut self) -> Option<&[u8]> {
        if self.receive().is_err() {
            self.valid = false;
            self.pipe = None;
        }
        if !self.valid {
            return None;
        }
        let tick = u64::from_le_bytes(self.packet[..HEADER].try_into().ok()?);
        if now().checked_sub(tick).is_none_or(|age| age > STALE_MS) {
            self.valid = false;
            return None;
        }
        Some(&self.packet[HEADER..])
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_current_connected_local_reader_receives_a_whole_frame() -> io::Result<()> {
        let id = (u128::from(std::process::id()) << 64) | u128::from(now());
        assert!(Publisher::bind(0).is_err());
        let mut s = Publisher::bind(id)?;
        assert!(Publisher::bind(id).is_err());
        assert!(s.send(&[0; 2]).is_err());
        let frame = vec![42; BYTES];
        let mut r = Subscriber::new(id);
        assert!(r.latest().is_none());
        assert!(Subscriber::new(id).connect().is_err());
        assert!(s.send(&frame)?);
        assert!(!s.send(&frame)?);
        assert_eq!(r.latest().map(|v| v == frame), Some(true));
        std::thread::sleep(std::time::Duration::from_millis(STALE_MS + 15));
        assert!(r.latest().is_none());
        assert!(s.send(&frame)?);
        drop(s);
        assert!(r.latest().is_none());
        Ok(())
    }
}
