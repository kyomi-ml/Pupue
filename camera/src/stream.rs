use super::*;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
const SIZE: u64 = ((wire::WIDTH as u64) << 32) | wire::HEIGHT as u64;
const RATE: u64 = ((wire::FPS as u64) << 32) | 1;
const PERIOD: Duration = Duration::from_nanos(1_000_000_000 / wire::FPS as u64);
struct Delivery {
    status: MF_STREAM_STATE,
    closed: bool,
    allocator: Option<IMFVideoSampleAllocator>,
    frames: Option<wire::Subscriber>,
    black: Vec<u8>,
    requests: VecDeque<Option<IUnknown>>,
    next: Instant,
    sequence: u64,
    wake: Option<u64>,
}
impl Delivery {
    fn new() -> Self {
        Self {
            status: MF_STREAM_STATE_STOPPED,
            closed: false,
            allocator: None,
            frames: None,
            black: Vec::new(),
            requests: VecDeque::new(),
            next: Instant::now(),
            sequence: 0,
            wake: None,
        }
    }
    fn check(&self) -> Result<()> {
        if self.closed {
            Err(MF_E_SHUTDOWN.into())
        } else {
            Ok(())
        }
    }
    fn cancel(&mut self) {
        self.sequence = self.sequence.wrapping_add(1);
        self.requests.clear();
        if let Some(key) = self.wake.take() {
            // SAFETY: MF assigned this work key. A callback already dispatched
            // will see a different generation and cannot return a late frame.
            unsafe {
                let _ = MFCancelWorkItem(key);
            }
        }
    }
    fn stop(&mut self) {
        self.cancel();
        if let Some(allocator) = &self.allocator {
            if self.frames.is_some() {
                // SAFETY: exclusive control of this stream's allocator lifetime.
                unsafe {
                    let _ = allocator.UninitializeSampleAllocator();
                }
            }
        }
        self.frames = None;
        self.black = Vec::new();
        self.status = MF_STREAM_STATE_STOPPED;
    }
    fn sample(&mut self, token: Option<IUnknown>) -> Result<IMFSample> {
        let frame = self
            .frames
            .as_mut()
            .and_then(wire::Subscriber::latest)
            .unwrap_or(&self.black);
        if frame.len() != wire::BYTES {
            return Err(MF_E_NOT_INITIALIZED.into());
        }
        // SAFETY: the allocator was initialized for one specific NV12 format.
        // ContiguousCopyFrom honours the destination pitch and padding.
        unsafe {
            let sample = if let Some(allocator) = &self.allocator {
                let sample = allocator.AllocateSample()?;
                let buffer = sample.GetBufferByIndex(0)?;
                let plane = buffer.cast::<IMF2DBuffer>()?;
                plane.ContiguousCopyFrom(frame)?;
                sample
            } else {
                // Plain Source Reader clients may not supply a Frame Server allocator.
                let sample = MFCreateSample()?;
                let buffer = MFCreateMemoryBuffer(wire::BYTES as u32)?;
                let mut dst = null_mut();
                let mut capacity = 0;
                buffer.Lock(&mut dst, Some(&mut capacity), None)?;
                let valid = !dst.is_null() && capacity as usize >= frame.len();
                if valid {
                    std::ptr::copy_nonoverlapping(frame.as_ptr(), dst, frame.len());
                }
                buffer.Unlock()?;
                if !valid {
                    return Err(E_UNEXPECTED.into());
                }
                buffer.SetCurrentLength(wire::BYTES as u32)?;
                sample.AddBuffer(&buffer)?;
                sample
            };
            sample.SetSampleTime(MFGetSystemTime())?;
            sample.SetSampleDuration(10_000_000 / wire::FPS as i64)?;
            if let Some(t) = token {
                sample.SetUnknown(&MFSampleExtension_Token, &t)?;
            } else {
                sample.DeleteItem(&MFSampleExtension_Token)?;
            }
            Ok(sample)
        }
    }
}

#[implement(IMFMediaStream2)]
pub(super) struct Stream {
    pub(super) events: IMFMediaEventQueue,
    pub(super) desc: IMFStreamDescriptor,
    pub(super) attrs: IMFAttributes,
    parent: Weak<IMFMediaSource>,
    id: u128,
    state: Mutex<Delivery>,
    _count: Count,
}
pub(super) fn new(parent: Weak<IMFMediaSource>, id: u128) -> Result<ComObject<Stream>> {
    // SAFETY: all media types, attributes, and descriptors are created by MF
    // and retained for the stream lifetime. NV12 is progressive, fixed-size SDR.
    unsafe {
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        ty.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        ty.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        ty.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        ty.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
        ty.SetUINT32(&MF_MT_SAMPLE_SIZE, wire::BYTES as u32)?;
        ty.SetUINT32(&MF_MT_DEFAULT_STRIDE, wire::WIDTH)?;
        ty.SetUINT64(&MF_MT_FRAME_SIZE, SIZE)?;
        ty.SetUINT64(&MF_MT_FRAME_RATE, RATE)?;
        ty.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
        ty.SetUINT32(&MF_MT_AVG_BITRATE, wire::BYTES as u32 * 8 * wire::FPS)?;
        let desc = MFCreateStreamDescriptor(0, &[Some(ty.clone())])?;
        desc.GetMediaTypeHandler()?.SetCurrentMediaType(&ty)?;
        let attrs = attributes(5)?;
        attrs.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
        attrs.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, 0)?;
        attrs.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
        attrs.SetUINT32(
            &MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES,
            MFFrameSourceTypes_Color.0 as u32,
        )?;
        attrs.CopyAllItems(&desc)?;
        Ok(ComObject::new(Stream {
            events: MFCreateEventQueue()?,
            desc,
            attrs,
            parent,
            id,
            state: Mutex::new(Delivery::new()),
            _count: Count::new(),
        }))
    }
}
impl Stream {
    pub(super) fn allocator(&self, allocator: Option<IMFVideoSampleAllocator>) -> Result<()> {
        let mut state = locked(&self.state)?;
        state.check()?;
        if state.status != MF_STREAM_STATE_STOPPED {
            return Err(MF_E_INVALIDREQUEST.into());
        }
        state.allocator = allocator;
        Ok(())
    }
    pub(super) fn start(&self, format: &IMFMediaType) -> Result<()> {
        // SAFETY: reject incompatible types before allocating or copying.
        unsafe {
            if format.GetGUID(&MF_MT_MAJOR_TYPE)? != MFMediaType_Video
                || format.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12
                || format.GetUINT64(&MF_MT_FRAME_SIZE)? != SIZE
                || format.GetUINT64(&MF_MT_FRAME_RATE)? != RATE
            {
                return Err(MF_E_INVALIDMEDIATYPE.into());
            }
        }
        let mut state = locked(&self.state)?;
        state.check()?;
        if state.frames.is_none() {
            if let Some(a) = &state.allocator {
                // SAFETY: the caller provided and owns the MF allocator. No
                // previous allocation is active and the type was validated.
                unsafe {
                    a.InitializeSampleAllocator(5, format)?;
                }
            }
            state.frames = Some(wire::Subscriber::new(self.id));
            state.black = vec![128; wire::BYTES];
            state.black[..(wire::WIDTH * wire::HEIGHT) as usize].fill(16);
        }
        state.next = Instant::now();
        state.status = MF_STREAM_STATE_RUNNING;
        Ok(())
    }
    pub(super) fn stop(&self, closed: bool) -> Result<()> {
        let mut state = locked(&self.state)?;
        state.stop();
        if closed {
            state.closed = true;
            state.allocator = None;
        }
        Ok(())
    }
    fn schedule(stream: ComObject<Self>, s: &mut Delivery) -> Result<()> {
        if s.wake.is_some() || s.requests.is_empty() {
            return Ok(());
        }
        let mut key = 0;
        let when = s
            .next
            .saturating_duration_since(Instant::now())
            .as_millis()
            .clamp(1, 34) as i64;
        let wake: IMFAsyncCallback = Wake {
            stream,
            generation: s.sequence,
            _count: Count::new(),
        }
        .into();
        // SAFETY: MF retains this one-shot callback and its stream reference.
        unsafe {
            MFScheduleWorkItem(&wake, None, -when, Some(&mut key))?;
        }
        s.wake = Some(key);
        Ok(())
    }
}
impl IMFMediaStream_Impl for Stream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        locked(&self.state)?.check()?;
        self.parent.upgrade().ok_or_else(|| MF_E_SHUTDOWN.into())
    }
    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        locked(&self.state)?.check()?;
        Ok(self.desc.clone())
    }
    fn RequestSample(&self, token: Ref<IUnknown>) -> Result<()> {
        let mut state = locked(&self.state)?;
        state.check()?;
        if state.status != MF_STREAM_STATE_RUNNING || state.requests.len() >= 8 {
            return Err(MF_E_INVALIDREQUEST.into());
        }
        state.requests.push_back(token.as_ref().cloned());
        if let Err(e) = Stream::schedule(self.to_object(), &mut state) {
            state.requests.pop_back();
            return Err(e);
        }
        Ok(())
    }
}
impl IMFMediaStream2_Impl for Stream_Impl {
    fn SetStreamState(&self, value: MF_STREAM_STATE) -> Result<()> {
        {
            let mut s = locked(&self.state)?;
            s.check()?;
            if value == s.status {
                return Ok(());
            }
            if value == MF_STREAM_STATE_PAUSED && s.status == MF_STREAM_STATE_RUNNING {
                s.cancel();
                s.status = value;
                return Ok(());
            }
        }
        if value == MF_STREAM_STATE_STOPPED {
            return self.stop(false);
        }
        if value != MF_STREAM_STATE_RUNNING {
            return Err(MF_E_INVALID_STATE_TRANSITION.into());
        }
        // SAFETY: our descriptor holds a media type throughout the stream.
        self.start(&unsafe { self.desc.GetMediaTypeHandler()?.GetCurrentMediaType()? })
    }
    fn GetStreamState(&self) -> Result<MF_STREAM_STATE> {
        let s = locked(&self.state)?;
        s.check()?;
        Ok(s.status)
    }
}
#[implement(IMFAsyncCallback)]
struct Wake {
    stream: ComObject<Stream>,
    generation: u64,
    _count: Count,
}
impl IMFAsyncCallback_Impl for Wake_Impl {
    fn GetParameters(&self, _flags: *mut u32, _queue: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(&self, _result: Ref<IMFAsyncResult>) -> Result<()> {
        let mut state = locked(&self.stream.state)?;
        if state.closed
            || state.status != MF_STREAM_STATE_RUNNING
            || self.generation != state.sequence
        {
            return Ok(());
        }
        state.wake = None;
        let Some(token) = state.requests.pop_front() else {
            return Ok(());
        };
        let now = Instant::now();
        state.next = state
            .next
            .checked_add(PERIOD)
            .filter(|v| *v > now)
            .unwrap_or(now + PERIOD);
        // SAFETY: the event queue copies scalar parameters and retains a
        // COM reference to a completed sample before leaving this callback.
        unsafe {
            match state.sample(token) {
                Ok(sample) => self.stream.events.QueueEventParamUnk(
                    MEMediaSample.0 as u32,
                    &GUID::zeroed(),
                    S_OK,
                    &sample,
                )?,
                Err(e) => self.stream.events.QueueEventParamVar(
                    MEError.0 as u32,
                    &GUID::zeroed(),
                    e.code(),
                    null(),
                )?,
            }
        }
        Stream::schedule(self.stream.clone(), &mut state)
    }
}
