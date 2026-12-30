use super::stream::Stream;
use super::*;

#[derive(Default)]
struct State {
    stream: Option<ComObject<Stream>>,
    active: bool,
    announced: bool,
}
impl State {
    fn stream(&self) -> Result<&ComObject<Stream>> {
        self.stream.as_ref().ok_or_else(|| MF_E_SHUTDOWN.into())
    }
}
#[implement(IMFMediaSourceEx, IMFGetService, IKsControl, IMFSampleAllocatorControl)]
pub(super) struct Source {
    pub(super) events: IMFMediaEventQueue,
    attrs: IMFAttributes,
    state: Mutex<State>,
    _count: Count,
}
pub(super) fn new(activation: &IMFAttributes) -> Result<IMFMediaSourceEx> {
    let attrs = attributes(8)?;
    // SAFETY: called by the MF activation owner. Stores and event queue retain
    // their own references. The source outlives the stream's weak reference.
    unsafe {
        activation.CopyAllItems(&attrs)?;
        let route = activation
            .GetGUID(&ROUTE)
            .map(|id| id.to_u128())
            .unwrap_or_default();
        attrs.DeleteItem(&ROUTE)?;
        let profiles = MFCreateSensorProfileCollection()?;
        let legacy = MFCreateSensorProfile(&KSCAMERAPROFILE_Legacy, 0, PCWSTR::null())?;
        legacy.AddProfileFilter(0, windows_core::w!("((RES==;FRT<=30,1;SUT==))"))?;
        profiles.AddProfile(&legacy)?;
        attrs.SetUnknown(&MF_DEVICEMFT_SENSORPROFILE_COLLECTION, &profiles)?;
        let source = ComObject::new(Source {
            events: MFCreateEventQueue()?,
            attrs,
            state: Default::default(),
            _count: Count::new(),
        });
        let interface = source.to_interface::<IMFMediaSourceEx>();
        let stream = stream::new(interface.cast::<IMFMediaSource>()?.downgrade()?, route)?;
        locked(&source.state)?.stream = Some(stream);
        Ok(interface)
    }
}
impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        locked(&self.state)?.stream()?;
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }
    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        let desc = locked(&self.state)?.stream()?.desc.clone();
        // SAFETY: MF takes an independent reference to the single advertised stream.
        unsafe {
            let pd = MFCreatePresentationDescriptor(Some(&[Some(desc)]))?;
            pd.SelectStream(0)?;
            Ok(pd)
        }
    }
    fn Start(
        &self,
        pd: Ref<IMFPresentationDescriptor>,
        time_format: *const GUID,
        _position: *const PROPVARIANT,
    ) -> Result<()> {
        let pd = pd.as_ref().ok_or(E_POINTER)?;
        // SAFETY: pd and optional format are standard call-scoped COM arguments.
        // Query the caller's descriptor before taking our state lock.
        unsafe {
            if !time_format.is_null() && *time_format != GUID::zeroed() {
                return Err(MF_E_UNSUPPORTED_TIME_FORMAT.into());
            }
            if pd.GetStreamDescriptorCount()? != 1 {
                return Err(E_INVALIDARG.into());
            }
            let mut selected = BOOL::default();
            let mut desc = None;
            pd.GetStreamDescriptorByIndex(0, &mut selected, &mut desc)?;
            let desc = desc.ok_or(E_INVALIDARG)?;
            if !selected.as_bool() || desc.GetStreamIdentifier()? != 0 {
                return Err(E_INVALIDARG.into());
            }
            let ty = desc.GetMediaTypeHandler()?.GetCurrentMediaType()?;
            let mut state = locked(&self.state)?;
            let stream = state.stream()?;
            stream.start(&ty)?;
            let kind = if state.announced {
                MEUpdatedStream
            } else {
                MENewStream
            };
            self.events.QueueEventParamUnk(
                kind.0 as u32,
                &GUID::zeroed(),
                S_OK,
                &stream.to_interface::<IMFMediaStream2>(),
            )?;
            events::post(&stream.events, MEStreamStarted)?;
            state.active = true;
            state.announced = true;
            events::post(&self.events, MESourceStarted)
        }
    }
    fn Stop(&self) -> Result<()> {
        let mut state = locked(&self.state)?;
        let stream = state.stream()?;
        if !state.active {
            return Err(MF_E_INVALID_STATE_TRANSITION.into());
        }
        stream.stop(false)?;
        events::post(&stream.events, MEStreamStopped)?;
        state.active = false;
        events::post(&self.events, MESourceStopped)
    }
    fn Pause(&self) -> Result<()> {
        Err(MF_E_INVALID_STATE_TRANSITION.into())
    }
    fn Shutdown(&self) -> Result<()> {
        let current = locked(&self.state)?.stream.take();
        if let Some(stream) = current {
            stream.stop(true)?;
            // SAFETY: the stream has stopped scheduling samples. Shutdown also
            // releases pending events and wakes blocked event consumers.
            unsafe {
                stream.events.Shutdown()?;
                self.events.Shutdown()?;
            }
        }
        Ok(())
    }
}
fn check_id(id: u32) -> Result<()> {
    if id == 0 {
        Ok(())
    } else {
        Err(MF_E_INVALIDSTREAMNUMBER.into())
    }
}
impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        locked(&self.state)?.stream()?;
        Ok(self.attrs.clone())
    }
    fn GetStreamAttributes(&self, id: u32) -> Result<IMFAttributes> {
        check_id(id)?;
        Ok(locked(&self.state)?.stream()?.attrs.clone())
    }
    fn SetD3DManager(&self, _manager: Ref<IUnknown>) -> Result<()> {
        locked(&self.state)?.stream()?;
        Ok(())
    }
}
impl IMFGetService_Impl for Source_Impl {
    fn GetService(
        &self,
        _service: *const GUID,
        _iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if out.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the COM output slot must be cleared on unsupported requests.
        unsafe {
            out.write(null_mut());
        }
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}
fn unsupported(used: *mut u32) -> Result<()> {
    if !used.is_null() {
        // SAFETY: IKsControl permits an optional writable byte count.
        unsafe {
            used.write(0);
        }
    }
    Err(HRESULT::from_win32(ERROR_SET_NOT_FOUND.0).into())
}
impl IKsControl_Impl for Source_Impl {
    fn KsProperty(
        &self,
        _property: *const KSIDENTIFIER,
        _size: u32,
        _data: *mut c_void,
        _length: u32,
        used: *mut u32,
    ) -> Result<()> {
        unsupported(used)
    }
    fn KsMethod(
        &self,
        _method: *const KSIDENTIFIER,
        _size: u32,
        _data: *mut c_void,
        _length: u32,
        used: *mut u32,
    ) -> Result<()> {
        unsupported(used)
    }
    fn KsEvent(
        &self,
        _event: *const KSIDENTIFIER,
        _size: u32,
        _data: *mut c_void,
        _length: u32,
        used: *mut u32,
    ) -> Result<()> {
        unsupported(used)
    }
}
impl IMFSampleAllocatorControl_Impl for Source_Impl {
    fn SetDefaultAllocator(&self, id: u32, value: Ref<IUnknown>) -> Result<()> {
        check_id(id)?;
        let allocator = value
            .as_ref()
            .map(Interface::cast::<IMFVideoSampleAllocator>)
            .transpose()?;
        locked(&self.state)?.stream()?.allocator(allocator)
    }
    fn GetAllocatorUsage(
        &self,
        id: u32,
        input: *mut u32,
        usage: *mut MFSampleAllocatorUsage,
    ) -> Result<()> {
        check_id(id)?;
        locked(&self.state)?.stream()?;
        if usage.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: required output is non-null, input is optional for this mode.
        unsafe {
            if !input.is_null() {
                input.write(0);
            }
            usage.write(MFSampleAllocatorUsage_UsesProvidedAllocator);
        }
        Ok(())
    }
}
