use super::*;
// IMFMediaEventQueue owns its own synchronization. Never wait for GetEvent
// while holding the source/stream mutex (Stop and Shutdown must wake waiters).
macro_rules! generator {
    ($obj:ty) => {
        impl IMFMediaEventGenerator_Impl for $obj {
            fn GetEvent(
                &self,
                flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
            ) -> Result<IMFMediaEvent> {
                // SAFETY: self owns an event queue for its entire lifetime.
                unsafe { self.events.GetEvent(flags.0 as u32) }
            }
            fn BeginGetEvent(
                &self,
                callback: Ref<IMFAsyncCallback>,
                state: Ref<IUnknown>,
            ) -> Result<()> {
                // SAFETY: the queue adds its own references to both objects.
                unsafe { self.events.BeginGetEvent(callback.as_ref(), state.as_ref()) }
            }
            fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
                // SAFETY: MF checks the async result and returns a fresh reference.
                unsafe { self.events.EndGetEvent(result.as_ref()) }
            }
            fn QueueEvent(
                &self,
                kind: u32,
                extension: *const GUID,
                code: HRESULT,
                data: *const PROPVARIANT,
            ) -> Result<()> {
                // SAFETY: QueueEventParamVar copies the incoming COM value.
                unsafe { self.events.QueueEventParamVar(kind, extension, code, data) }
            }
        }
    };
}
generator!(crate::source::Source_Impl);
generator!(crate::stream::Stream_Impl);
pub(super) fn post(q: &IMFMediaEventQueue, kind: MF_EVENT_TYPE) -> Result<()> {
    // SAFETY: these state transitions carry no additional object.
    unsafe { q.QueueEventParamVar(kind.0 as u32, &GUID::zeroed(), S_OK, null()) }
}
