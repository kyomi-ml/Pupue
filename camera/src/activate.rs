use super::*;
#[implement(IMFActivate)]
pub(super) struct Activate {
    pub(super) store: IMFAttributes,
    active: Mutex<Option<IMFMediaSourceEx>>,
    _count: Count,
}
pub(super) fn new() -> Result<IMFActivate> {
    Ok(Activate {
        store: attributes(8)?,
        active: Mutex::new(None),
        _count: Count::new(),
    }
    .into())
}
impl IMFActivate_Impl for Activate_Impl {
    fn ActivateObject(&self, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: COM guarantees a writable interface output slot.
        unsafe { out.write(null_mut()) };
        let instance = {
            let mut active = locked(&self.active)?;
            if let Some(value) = active.as_ref() {
                value.clone()
            } else {
                let value = source::new(&self.store)?;
                *active = Some(value.clone());
                value
            }
        };
        // SAFETY: QueryInterface acquires a reference of the requested type.
        unsafe { instance.query(iid, out).ok() }
    }
    fn ShutdownObject(&self) -> Result<()> {
        let instance = locked(&self.active)?.take();
        if let Some(source) = instance {
            // SAFETY: local reference remains valid while shutting down.
            unsafe {
                source.Shutdown()?;
            }
        }
        Ok(())
    }
    fn DetachObject(&self) -> Result<()> {
        locked(&self.active)?.take();
        Ok(())
    }
}
