//! IMFActivate inherits the full IMFAttributes contract. Forward directly to
//! the system store to preserve its string/blob lengths, COM ownership and
//! locking semantics. SAFETY for each method: the caller supplies the original
//! ABI pointers, which are passed unchanged to the same IMFAttributes operation.
//! The activation object keeps its store alive until the call has returned.
use super::activate::Activate_Impl;
use super::*;
impl IMFAttributes_Impl for Activate_Impl {
    fn GetItem(&self, guidkey: *const GUID, pvalue: *mut PROPVARIANT) -> Result<()> {
        unsafe { (self.store.vtable().GetItem)(self.store.as_raw(), guidkey, pvalue).ok() }
    }
    fn GetItemType(&self, guidkey: *const GUID) -> Result<MF_ATTRIBUTE_TYPE> {
        let mut result = Default::default();
        unsafe {
            (self.store.vtable().GetItemType)(self.store.as_raw(), guidkey, &mut result).ok()?;
        }
        Ok(result)
    }
    fn CompareItem(&self, guidkey: *const GUID, value: *const PROPVARIANT) -> Result<BOOL> {
        let mut result = Default::default();
        unsafe {
            (self.store.vtable().CompareItem)(self.store.as_raw(), guidkey, value, &mut result)
                .ok()?;
        }
        Ok(result)
    }
    fn Compare(
        &self,
        ptheirs: Ref<IMFAttributes>,
        matchtype: MF_ATTRIBUTES_MATCH_TYPE,
    ) -> Result<BOOL> {
        let mut result = Default::default();
        unsafe {
            (self.store.vtable().Compare)(
                self.store.as_raw(),
                ptheirs
                    .as_ref()
                    .map(Interface::as_raw)
                    .unwrap_or(null_mut()),
                matchtype,
                &mut result,
            )
            .ok()?;
        }
        Ok(result)
    }
    fn GetUINT32(&self, guidkey: *const GUID) -> Result<u32> {
        let mut result = Default::default();
        unsafe {
            (self.store.vtable().GetUINT32)(self.store.as_raw(), guidkey, &mut result).ok()?;
        }
        Ok(result)
    }
    fn GetUINT64(&self, guidkey: *const GUID) -> Result<u64> {
        let mut result = Default::default();
        unsafe {
            (self.store.vtable().GetUINT64)(self.store.as_raw(), guidkey, &mut result).ok()?;
        }
        Ok(result)
    }
    fn GetDouble(&self, guidkey: *const GUID) -> Result<f64> {
        let mut result = Default::default();
        unsafe {
            (self.store.vtable().GetDouble)(self.store.as_raw(), guidkey, &mut result).ok()?;
        }
        Ok(result)
    }
    fn GetGUID(&self, guidkey: *const GUID) -> Result<GUID> {
        let mut result = Default::default();
        unsafe {
            (self.store.vtable().GetGUID)(self.store.as_raw(), guidkey, &mut result).ok()?;
        }
        Ok(result)
    }
    fn GetStringLength(&self, guidkey: *const GUID) -> Result<u32> {
        let mut result = Default::default();
        unsafe {
            (self.store.vtable().GetStringLength)(self.store.as_raw(), guidkey, &mut result)
                .ok()?;
        }
        Ok(result)
    }
    fn GetString(
        &self,
        guidkey: *const GUID,
        pwszvalue: PWSTR,
        cchbufsize: u32,
        pcchlength: *mut u32,
    ) -> Result<()> {
        unsafe {
            (self.store.vtable().GetString)(
                self.store.as_raw(),
                guidkey,
                pwszvalue,
                cchbufsize,
                pcchlength,
            )
            .ok()
        }
    }
    fn GetAllocatedString(
        &self,
        guidkey: *const GUID,
        ppwszvalue: *mut PWSTR,
        pcchlength: *mut u32,
    ) -> Result<()> {
        unsafe {
            (self.store.vtable().GetAllocatedString)(
                self.store.as_raw(),
                guidkey,
                ppwszvalue,
                pcchlength,
            )
            .ok()
        }
    }
    fn GetBlobSize(&self, guidkey: *const GUID) -> Result<u32> {
        let mut result = Default::default();
        unsafe {
            (self.store.vtable().GetBlobSize)(self.store.as_raw(), guidkey, &mut result).ok()?;
        }
        Ok(result)
    }
    fn GetBlob(
        &self,
        guidkey: *const GUID,
        pbuf: *mut u8,
        cbbufsize: u32,
        pcbblobsize: *mut u32,
    ) -> Result<()> {
        unsafe {
            (self.store.vtable().GetBlob)(
                self.store.as_raw(),
                guidkey,
                pbuf,
                cbbufsize,
                pcbblobsize,
            )
            .ok()
        }
    }
    fn GetAllocatedBlob(
        &self,
        guidkey: *const GUID,
        ppbuf: *mut *mut u8,
        pcbsize: *mut u32,
    ) -> Result<()> {
        unsafe {
            (self.store.vtable().GetAllocatedBlob)(self.store.as_raw(), guidkey, ppbuf, pcbsize)
                .ok()
        }
    }
    fn GetUnknown(
        &self,
        guidkey: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> Result<()> {
        unsafe { (self.store.vtable().GetUnknown)(self.store.as_raw(), guidkey, riid, ppv).ok() }
    }
    fn SetItem(&self, guidkey: *const GUID, value: *const PROPVARIANT) -> Result<()> {
        unsafe { (self.store.vtable().SetItem)(self.store.as_raw(), guidkey, value).ok() }
    }
    fn DeleteItem(&self, guidkey: *const GUID) -> Result<()> {
        unsafe { (self.store.vtable().DeleteItem)(self.store.as_raw(), guidkey).ok() }
    }
    fn DeleteAllItems(&self) -> Result<()> {
        unsafe { (self.store.vtable().DeleteAllItems)(self.store.as_raw()).ok() }
    }
    fn SetUINT32(&self, guidkey: *const GUID, unvalue: u32) -> Result<()> {
        unsafe { (self.store.vtable().SetUINT32)(self.store.as_raw(), guidkey, unvalue).ok() }
    }
    fn SetUINT64(&self, guidkey: *const GUID, unvalue: u64) -> Result<()> {
        unsafe { (self.store.vtable().SetUINT64)(self.store.as_raw(), guidkey, unvalue).ok() }
    }
    fn SetDouble(&self, guidkey: *const GUID, fvalue: f64) -> Result<()> {
        unsafe { (self.store.vtable().SetDouble)(self.store.as_raw(), guidkey, fvalue).ok() }
    }
    fn SetGUID(&self, guidkey: *const GUID, guidvalue: *const GUID) -> Result<()> {
        unsafe { (self.store.vtable().SetGUID)(self.store.as_raw(), guidkey, guidvalue).ok() }
    }
    fn SetString(&self, guidkey: *const GUID, wszvalue: &PCWSTR) -> Result<()> {
        unsafe { (self.store.vtable().SetString)(self.store.as_raw(), guidkey, *wszvalue).ok() }
    }
    fn SetBlob(&self, guidkey: *const GUID, pbuf: *const u8, cbbufsize: u32) -> Result<()> {
        unsafe { (self.store.vtable().SetBlob)(self.store.as_raw(), guidkey, pbuf, cbbufsize).ok() }
    }
    fn SetUnknown(&self, guidkey: *const GUID, punknown: Ref<IUnknown>) -> Result<()> {
        unsafe {
            (self.store.vtable().SetUnknown)(
                self.store.as_raw(),
                guidkey,
                punknown
                    .as_ref()
                    .map(Interface::as_raw)
                    .unwrap_or(null_mut()),
            )
            .ok()
        }
    }
    fn LockStore(&self) -> Result<()> {
        unsafe { (self.store.vtable().LockStore)(self.store.as_raw()).ok() }
    }
    fn UnlockStore(&self) -> Result<()> {
        unsafe { (self.store.vtable().UnlockStore)(self.store.as_raw()).ok() }
    }
    fn GetCount(&self) -> Result<u32> {
        let mut result = Default::default();
        unsafe {
            (self.store.vtable().GetCount)(self.store.as_raw(), &mut result).ok()?;
        }
        Ok(result)
    }
    fn GetItemByIndex(
        &self,
        unindex: u32,
        pguidkey: *mut GUID,
        pvalue: *mut PROPVARIANT,
    ) -> Result<()> {
        unsafe {
            (self.store.vtable().GetItemByIndex)(self.store.as_raw(), unindex, pguidkey, pvalue)
                .ok()
        }
    }
    fn CopyAllItems(&self, pdest: Ref<IMFAttributes>) -> Result<()> {
        unsafe {
            (self.store.vtable().CopyAllItems)(
                self.store.as_raw(),
                pdest.as_ref().map(Interface::as_raw).unwrap_or(null_mut()),
            )
            .ok()
        }
    }
}
