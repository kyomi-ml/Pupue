//! H.264, HEVC, AV1 and AAC Media Foundation transforms. Both asynchronous hardware
//! and synchronous software paths emit the same elementary stream packets.
mod export;
use crate::mf;
use crate::video::{Acceleration, Packet, Video, RATE};
use anyhow::{anyhow, bail, ensure, Context, Result};
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Variant::VARIANT;

struct Instance {
    transform: IMFTransform,
    activation: IMFActivate,
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner of the MFT activation.
        unsafe {
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.activation.ShutdownObject();
        }
    }
}

pub struct Encoder {
    events: Option<IMFMediaEventGenerator>,
    input_slots: u32,
    video: bool,
    pub(crate) reordered: bool,
    instance: Instance,
}

fn profile(encoder: Acceleration) -> (windows::core::GUID, u32) {
    match encoder {
        Acceleration::HevcHdr => (MFVideoFormat_HEVC, eAVEncH265VProfile_Main_420_10.0 as u32),
        Acceleration::Hevc => (MFVideoFormat_HEVC, eAVEncH265VProfile_Main_420_8.0 as u32),
        Acceleration::Av1 => (MFVideoFormat_AV1, eAVEncAV1VProfile_Main_420_8.0 as u32),
        _ => (MFVideoFormat_H264, eAVEncH264VProfile_Main.0 as u32),
    }
}
pub(crate) fn video_type(v: Video, output: bool) -> Result<IMFMediaType> {
    // SAFETY: attributes and GUIDs describe a newly allocated video type.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        let (codec, level) = profile(v.encoder);
        t.SetGUID(
            &MF_MT_SUBTYPE,
            if output {
                &codec
            } else if v.encoder.hdr() {
                &MFVideoFormat_P010
            } else {
                &MFVideoFormat_NV12
            },
        )?;
        t.SetUINT64(
            &MF_MT_FRAME_SIZE,
            ((v.width as u64) << 32) | v.height as u64,
        )?;
        t.SetUINT64(&MF_MT_FRAME_RATE, ((v.fps as u64) << 32) | 1)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        if v.encoder.hdr() {
            t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT2020.0 as u32)?;
            t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_2084.0 as u32)?;
            t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT2020_10.0 as u32)?;
            t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        }
        if output {
            t.SetUINT32(&MF_MT_AVG_BITRATE, v.kbps * 1000)?;
            t.SetUINT32(&MF_MT_MPEG2_PROFILE, level)?;
        } else {
            t.SetUINT32(&MF_MT_DEFAULT_STRIDE, v.stride())?;
            t.SetUINT32(&MF_MT_SAMPLE_SIZE, v.surface_size() as u32)?;
            t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        }
        Ok(t)
    }
}

fn audio_type(output: bool) -> Result<IMFMediaType> {
    // SAFETY: uncompressed input is 48 kHz stereo 16-bit; output is raw AAC-LC.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(
            &MF_MT_SUBTYPE,
            if output {
                &MFAudioFormat_AAC
            } else {
                &MFAudioFormat_PCM
            },
        )?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        t.SetUINT32(
            &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
            if output { 20_000 } else { RATE * 4 },
        )?;
        if output {
            t.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
        } else {
            t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        }
        Ok(t)
    }
}

enum Event {
    Input,
    Output,
    Drained,
    None,
}

impl Encoder {
    pub fn video(
        v: Video,
        device: Option<&IMFDXGIDeviceManager>,
        luid: Option<u64>,
    ) -> Result<Self> {
        Self::open(Some(v.validate()?), device, luid, false)
    }
    pub fn audio() -> Result<Self> {
        Self::open(None, None, None, false)
    }
    pub fn name(&self) -> String {
        mf::name(&self.instance.activation)
    }
    fn open(
        video: Option<Video>,
        device: Option<&IMFDXGIDeviceManager>,
        luid: Option<u64>,
        reordered: bool,
    ) -> Result<Self> {
        let hw = video.is_some_and(|v| v.encoder != Acceleration::Software);
        let mut failures = vec![];
        let codec = video.map_or(MFVideoFormat_H264, |v| profile(v.encoder).0);
        let candidates = mf::encoders_by_type(video.is_some(), hw, luid, codec)?;
        for activation in candidates {
            let name = mf::name(&activation);
            match Self::activate(video, activation, device, reordered) {
                Ok(enc) => return Ok(enc),
                Err(err) => failures.push(format!("{name}: {err:#}")),
            }
        }
        let kind = if video.is_none() {
            "AAC"
        } else if hw {
            "hardware video"
        } else {
            "software H.264"
        };
        bail!("No usable {kind} encoder. {}", failures.join(" / "))
    }

    fn activate(
        video: Option<Video>,
        activation: IMFActivate,
        device: Option<&IMFDXGIDeviceManager>,
        reordered: bool,
    ) -> Result<Self> {
        // SAFETY: all COM objects are created and used on this media thread.
        // Set types before streaming. Keep the device manager alive for the lifetime of the MFT.
        unsafe {
            let transform: IMFTransform = activation.ActivateObject().context("activate")?;
            let instance = Instance {
                transform,
                activation,
            };
            let t = &instance.transform;
            let attrs = t.GetAttributes().ok();
            let asynchronous = attrs
                .as_ref()
                .and_then(|a| a.GetUINT32(&MF_TRANSFORM_ASYNC).ok())
                == Some(1);
            let events = if asynchronous {
                attrs
                    .as_ref()
                    .context("Missing async MFT attributes")?
                    .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
                Some(t.cast()?)
            } else {
                None
            };
            if let Some(v) = video {
                if let Some(attrs) = attrs {
                    let _ = attrs.SetUINT32(&MF_LOW_LATENCY, u32::from(!reordered));
                    if let Some(device) = device {
                        ensure!(
                            attrs.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or_default() == 1,
                            "D3D11 input not available"
                        );
                        t.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, device.as_raw() as usize)
                            .context("D3D manager")?;
                    }
                }
                if reordered {
                    let codec = t.cast::<ICodecAPI>()?;
                    let _ = codec.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(false));
                    codec.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &VARIANT::from(2u32))?;
                    let _ =
                        codec.SetValue(&CODECAPI_AVEncCommonQualityVsSpeed, &VARIANT::from(75u32));
                    let _ = codec.SetValue(&CODECAPI_AVEncMPVGOPSize, &VARIANT::from(v.fps * 2));
                } else if let Ok(codec) = t.cast::<ICodecAPI>() {
                    // Optional driver hints. Packet validation still enforces a monotonic timeline.
                    let _ = codec.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
                    let _ = codec
                        .SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &VARIANT::from(0u32));
                    let _ = codec.SetValue(&CODECAPI_AVEncMPVGOPSize, &VARIANT::from(v.fps * 2));
                }
                t.SetOutputType(0, &video_type(v, true)?, 0)
                    .context("compressed video output")?;
                t.SetInputType(0, &video_type(v, false)?, 0)
                    .context("Encoder input type")?;
            } else {
                t.SetInputType(0, &audio_type(false)?, 0)
                    .context("PCM input")?;
                t.SetOutputType(0, &audio_type(true)?, 0)
                    .context("AAC output")?;
            }
            t.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .context("begin streaming")?;
            t.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .context("start stream")?;
            Ok(Self {
                instance,
                events,
                input_slots: 0,
                video: video.is_some(),
                reordered,
            })
        }
    }

    pub fn header(&self) -> Result<Vec<u8>> {
        // SAFETY: stream zero is the negotiated encoder output.
        unsafe {
            let mt = self.instance.transform.GetOutputCurrentType(0)?;
            mf::blob(
                &mt,
                if self.video {
                    &MF_MT_MPEG_SEQUENCE_HEADER
                } else {
                    &MF_MT_USER_DATA
                },
            )
        }
    }

    pub(crate) fn bitrate(&self, kbps: u32) -> Result<()> {
        ensure!((128..=200000).contains(&kbps), "Invalid streaming bitrate");
        // SAFETY: this live-only encoder remains on the thread which created it.
        // SetValue borrows a VT_UI4 value in bits/s for the duration of this call.
        unsafe {
            self.instance.transform.cast::<ICodecAPI>()?.SetValue(
                &CODECAPI_AVEncCommonMeanBitRate,
                &VARIANT::from(kbps * 1000),
            )?;
        }
        Ok(())
    }

    pub fn key_frame(&self) -> Result<()> {
        // SAFETY: request one key frame through the standard ICodecAPI property.
        unsafe {
            self.instance
                .transform
                .cast::<ICodecAPI>()?
                .SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32))?;
        }
        Ok(())
    }

    fn event(&self) -> Result<Event> {
        let Some(queue) = self.events.as_ref() else {
            return Ok(Event::None);
        };
        // SAFETY: GetEvent is nonblocking and the event owns all returned data.
        unsafe {
            let e = match queue.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                Ok(e) => e,
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(Event::None),
                Err(e) => return Err(e.into()),
            };
            e.GetStatus()?.ok()?;
            let id = e.GetType()? as i32;
            if cfg!(debug_assertions) && std::env::var_os("SILUNE_TRACE_MFT").is_some() {
                eprintln!("mft event {id}");
            }
            Ok(if id == METransformNeedInput.0 {
                Event::Input
            } else if id == METransformHaveOutput.0 {
                Event::Output
            } else if id == METransformDrainComplete.0 {
                Event::Drained
            } else {
                Event::None
            })
        }
    }

    fn output(&self) -> Result<Option<Packet>> {
        let t = &self.instance.transform;
        // SAFETY: pSample and pEvents transfer one reference back to the caller
        // even on errors. Take them immediately, before any early return.
        unsafe {
            let info = t.GetOutputStreamInfo(0)?;
            let provided = info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0)
                    as u32
                != 0;
            let sample = if provided {
                None
            } else {
                Some(mf::memory_sample(info.cbSize, info.cbAlignment)?)
            };
            let mut slot = MFT_OUTPUT_DATA_BUFFER {
                pSample: ManuallyDrop::new(sample),
                ..Default::default()
            };
            let mut status = 0;
            let result = t.ProcessOutput(0, std::slice::from_mut(&mut slot), &mut status);
            let sample = ManuallyDrop::take(&mut slot.pSample);
            drop(ManuallyDrop::take(&mut slot.pEvents));
            match result {
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(e) => return Err(e).context("reading encoded media"),
                Ok(()) => (),
            }
            let Some(sample) = sample else {
                return Ok(None);
            };
            if sample.GetTotalLength()? == 0 {
                return Ok(None);
            }
            Ok(Some(Packet {
                time: sample.GetSampleTime()?,
                duration: sample.GetSampleDuration().unwrap_or_default(),
                clean: !self.video
                    || sample
                        .GetUINT32(&MFSampleExtension_CleanPoint)
                        .unwrap_or_default()
                        != 0,
                data: mf::read_bytes(&sample)?,
            }))
        }
    }

    fn pump(&mut self, need_input: bool, drain: bool, out: &mut Vec<Packet>) -> Result<()> {
        if self.events.is_none() {
            while let Some(p) = self.output()? {
                out.push(p);
            }
            return Ok(());
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if Instant::now() >= deadline {
                return Err(anyhow!("{} encoder timed out", self.name()));
            }
            match self.event()? {
                Event::Input => self.input_slots = self.input_slots.saturating_add(1),
                Event::Output => {
                    if let Some(packet) = self.output()? {
                        out.push(packet)
                    }
                }
                Event::Drained => return Ok(()),
                Event::None if drain || (need_input && self.input_slots == 0) => {
                    std::thread::sleep(Duration::from_millis(1))
                }
                Event::None => return Ok(()),
            }
        }
    }

    pub fn push(&mut self, sample: &IMFSample, time: i64, duration: i64) -> Result<Vec<Packet>> {
        let mut out = vec![];
        if self.events.is_some() {
            self.pump(true, false, &mut out)?;
            ensure!(self.input_slots > 0, "Encoder stopped accepting input");
            self.input_slots -= 1;
        }
        // SAFETY: the input sample is complete, in the negotiated format, and
        // remains alive until the call returns. MFTs may retain a reference.
        unsafe {
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(duration)?;
            self.instance
                .transform
                .ProcessInput(0, sample, 0)
                .context("submitting media sample")?;
        }
        self.pump(false, false, &mut out)?;
        Ok(out)
    }

    pub fn finish(mut self) -> Result<Vec<Packet>> {
        let t = &self.instance.transform;
        // SAFETY: no more input is submitted after EOS; finish consumes this encoder.
        unsafe {
            t.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
            t.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        }
        let mut out = vec![];
        self.pump(false, true, &mut out)?;
        Ok(out)
    }
}
