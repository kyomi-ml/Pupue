//! Windows Frame Server source for the optional Silune virtual camera.
//! Nothing is registered by loading this DLL. Installation is owned by MSI.
#![deny(unsafe_op_in_unsafe_fn)]
use silune_camera_wire as wire;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use windows::core::{
    implement, ComObject, IUnknown, IUnknownImpl, Interface, Ref, Result, Weak, BOOL, GUID,
    HRESULT, PCWSTR, PWSTR,
};
use windows::Win32::{
    Foundation::*,
    Media::{KernelStreaming::*, MediaFoundation::*},
    System::Com::{IClassFactory, IClassFactory_Impl, StructuredStorage::PROPVARIANT},
};
mod activate;
mod attributes;
mod events;
mod source;
mod stream;

static OBJECTS: AtomicUsize = AtomicUsize::new(0);
static LOCKS: AtomicUsize = AtomicUsize::new(0);
const ID: GUID = GUID::from_u128(wire::CLASS);
const ROUTE: GUID = GUID::from_u128(wire::ROUTE);
struct Count;
impl Count {
    fn new() -> Self {
        OBJECTS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}
impl Drop for Count {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
}
fn locked<T>(value: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    value.lock().map_err(|_| E_UNEXPECTED.into())
}
fn attributes(size: u32) -> Result<IMFAttributes> {
    let mut store = None;
    // SAFETY: MF creates a fresh reference in the provided Option.
    unsafe {
        MFCreateAttributes(&mut store, size)?;
    }
    store.ok_or_else(|| E_UNEXPECTED.into())
}

#[implement(IClassFactory)]
struct Factory {
    _count: Count,
}
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if out.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: per COM contract out is a writable slot. QueryInterface
        // takes a reference for the caller on success.
        unsafe {
            out.write(null_mut());
        }
        if outer.as_ref().is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let object = activate::new()?;
        // SAFETY: the incoming GUID and pointer are valid for this call.
        unsafe { object.query(iid, out).ok() }
    }
    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            LOCKS.fetch_add(1, Ordering::AcqRel);
        } else {
            let mut count = LOCKS.load(Ordering::Acquire);
            loop {
                let next = count.checked_sub(1).ok_or(E_UNEXPECTED)?;
                match LOCKS.compare_exchange_weak(count, next, Ordering::AcqRel, Ordering::Acquire)
                {
                    Ok(_) => break,
                    Err(actual) => count = actual,
                }
            }
        }
        Ok(())
    }
}

/// # Safety
/// Standard COM entry point. The caller must pass readable GUIDs and a
/// writable interface slot. No COM pointer may outlive the loaded module.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() || iid.is_null() || clsid.is_null() {
        return E_POINTER;
    }
    // SAFETY: validated non-null COM arguments with call-scoped lifetimes.
    unsafe {
        out.write(null_mut());
        if *clsid != ID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory {
            _count: Count::new(),
        }
        .into();
        factory.query(iid, out)
    }
}
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if OBJECTS.load(Ordering::Acquire) == 0 && LOCKS.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_unlock_cannot_wrap_the_server_lock_count() -> Result<()> {
        let factory: IClassFactory = Factory {
            _count: Count::new(),
        }
        .into();
        // SAFETY: this test owns a live COM class factory and passes only BOOLs.
        unsafe {
            factory.LockServer(true)?;
            factory.LockServer(false)?;
            assert_eq!(factory.LockServer(false).unwrap_err().code(), E_UNEXPECTED);
        }
        assert_eq!(LOCKS.load(Ordering::Acquire), 0);
        Ok(())
    }
}
