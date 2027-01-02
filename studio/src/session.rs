//! Own every transform and the fragmenter on the media thread. Video and
//! audio are independently timestamped from a shared monotonic epoch.
use crate::{
    audio::{AudioBlock, AudioEncoders, Mixer, Strip},
    encode::Encoder,
    gpu::{self, Device, Surfaces},
    mf,
    mux::{Mux, Sink},
    pattern,
    video::{ticks, Acceleration, Video, RATE},
};
use anyhow::{bail, ensure, Context, Result};
use windows::Win32::Media::MediaFoundation::IMFSample;

pub struct Hardware {
    pub pool: Surfaces,
    pub device: Device,
}

pub struct Pipeline {
    encoder: Encoder,
    hardware: Option<Hardware>,
    config: Video,
}

impl Pipeline {
    /// Software AVC quality exports can reorder frames. Probe a complete movie
    /// with the same format first. Other codecs keep their selected encoder.
    pub(crate) fn export(config: Video) -> Result<Self> {
        let config = config.validate()?;
        if config.encoder == Acceleration::Software && (15..=60).contains(&config.fps) {
            if let Ok(encoder) = Encoder::verified_export(config) {
                return Ok(Self {
                    encoder,
                    hardware: None,
                    config,
                });
            }
        }
        Self::create(config, None)
    }

    pub fn create(config: Video, preferred: Option<u64>) -> Result<Self> {
        Self::selected(config, preferred, None)
    }
    pub fn selected(
        config: Video,
        preferred: Option<u64>,
        selected: Option<gpu::Card>,
    ) -> Result<Self> {
        let v = config.validate()?;
        if v.encoder == Acceleration::Software {
            return Ok(Self {
                encoder: Encoder::video(v, None, None)?,
                hardware: None,
                config: v,
            });
        }
        let mut errors = vec![];
        let adapters = candidates(gpu::adapters()?, preferred, selected, |a| {
            (a.card, a.luid, a.outputs)
        })?;
        for adapter in adapters {
            let name = adapter.name.clone();
            let init = || -> Result<Self> {
                let device = Device::new(adapter)?;
                let pool = device.surfaces(v)?;
                let probe = Encoder::video(v, Some(&device.manager), Some(device.adapter.luid))?;
                // Require a decodable movie on this exact adapter, including
                // AVC. A successful transform activation is insufficient.
                crate::codec::verify(v, &device, &pool, probe)?;
                let encoder = Encoder::video(v, Some(&device.manager), Some(device.adapter.luid))?;
                Ok(Self {
                    encoder,
                    hardware: Some(Hardware { pool, device }),
                    config: v,
                })
            };
            match init() {
                Ok(p) => return Ok(p),
                Err(err) => errors.push(format!("{name}: {err:#}")),
            }
        }
        bail!(
            "Hardware encoding unavailable. Select software encoding or reduce resolution. {}",
            errors.join("; ")
        )
    }
    pub fn description(&self) -> String {
        match &self.hardware {
            Some(h) => format!("{} · {}", h.device.adapter.name, self.encoder.name()),
            None => self.encoder.name(),
        }
    }
    pub fn hardware(&self) -> Option<&Hardware> {
        self.hardware.as_ref()
    }
    pub fn config(&self) -> Video {
        self.config
    }
    pub fn upload(&self, nv12: &[u8]) -> Result<IMFSample> {
        ensure!(
            nv12.len() == self.config.surface_size(),
            "Invalid source dimensions"
        );
        match &self.hardware {
            Some(h) => h.pool.upload(&h.device, nv12),
            None => mf::sample_bytes(nv12),
        }
    }
}

// All vendors follow the same capability test. Prefer a previous success,
// then a card without attached displays. Manual choice forbids fallback.
fn candidates<T>(
    mut list: Vec<T>,
    preferred: Option<u64>,
    selected: Option<gpu::Card>,
    identify: impl Fn(&T) -> (gpu::Card, u64, u32),
) -> Result<Vec<T>> {
    if let Some(key) = selected {
        list.retain(|a| identify(a).0 == key);
        ensure!(
            list.len() == 1,
            "Selected graphics card unavailable. Choose Auto or another GPU."
        );
    } else {
        list.sort_by_key(|a| {
            let (_, luid, outputs) = identify(a);
            (Some(luid) != preferred, outputs != 0)
        });
    }
    Ok(list)
}

pub struct Session<S> {
    pub pipeline: Pipeline,
    pub mixer: Mixer,
    audio: AudioEncoders,
    mux: Mux<S>,
    next_video: u64,
    key_frames: u64,
}

impl<S: Sink> Session<S> {
    pub fn new(pipeline: Pipeline, mixer: Mixer, sink: S) -> Result<Self> {
        let header = pipeline.encoder.header().ok();
        let key_frames = u64::from(pipeline.config.fps) * u64::from(sink.key_seconds().clamp(1, 5));
        let audio = AudioEncoders::new(mixer.tracks().len())?;
        let mut mux = Mux::new(
            sink,
            pipeline.config,
            mixer.tracks().to_vec(),
            header.as_deref(),
        )?;
        if pipeline.encoder.reordered {
            mux.enable_composition();
        }
        Ok(Self {
            pipeline,
            mixer,
            audio,
            mux,
            next_video: 0,
            key_frames,
        })
    }
    pub fn position(&self) -> u64 {
        self.audio.position
    }
    pub(crate) fn request_key_frame(&self) {
        let _ = self.pipeline.encoder.key_frame();
    }
    pub fn audio(&mut self, signals: &[Option<&AudioBlock>]) -> Result<()> {
        self.audio.push(self.mixer.mix(signals)?, &mut self.mux)
    }
    pub fn frame(&mut self, index: u64, sample: &IMFSample) -> Result<()> {
        ensure!(index >= self.next_video, "Frame already processed");
        let v = self.pipeline.config;
        if index > 0 && index / self.key_frames > (self.next_video.max(1) - 1) / self.key_frames {
            self.request_key_frame();
        }
        let time = ticks(index, v.fps);
        if let Some(live) = self.mux.live.as_mut() {
            live.before_frame(
                &self.pipeline.encoder,
                sample,
                time,
                ticks(index + 1, v.fps) - time,
            );
        }
        for packet in self
            .pipeline
            .encoder
            .push(sample, time, ticks(index + 1, v.fps) - time)?
        {
            self.mux.video(packet)?;
        }
        self.next_video = index + 1;
        Ok(())
    }
    pub fn broadcast(&mut self, d: Option<crate::live::Destination>) -> Result<()> {
        self.broadcast_with(d, false)
    }
    pub(crate) fn broadcast_with(
        &mut self,
        d: Option<crate::live::Destination>,
        only: bool,
    ) -> Result<()> {
        if let Some(destination) = d {
            ensure!(
                !self.pipeline.encoder.reordered,
                "Offline video cannot be broadcast"
            );
            ensure!(self.mux.live.is_none(), "Already broadcasting");
            let mut live = crate::live::Live::start(
                destination,
                self.pipeline.config,
                !self.mixer.tracks().is_empty(),
                self.pipeline.hardware.as_ref(),
                self.mux.header.as_ref().and_then(crate::codec::Config::avc),
                only,
            )?;
            live.first_tick = ticks(self.next_video, self.pipeline.config.fps) as u64;
            self.mux.live = Some(Box::new(live));
        } else {
            self.mux.live.take();
        }
        Ok(())
    }
    pub fn broadcast_status(&self) -> Option<crate::live::Status> {
        self.mux.live.as_ref().map(|l| l.status())
    }
    pub fn sink_mut(&mut self) -> &mut S {
        self.mux.sink_mut()
    }
    pub fn finish(mut self) -> Result<S> {
        self.audio.finish(&mut self.mux)?;
        for p in self.pipeline.encoder.finish()? {
            self.mux.video(p)?;
        }
        self.mux.finish()
    }
}

/// Synthetic end-to-end recording. The same encoders, audio buses, muxer,
/// and storage used by a real recording run without screen or device access.
pub fn reference<S: Sink>(pipeline: Pipeline, seconds: u32, count: usize, sink: S) -> Result<S> {
    reference_with(pipeline, seconds, count, sink, |_, _| Ok(()))
}

pub fn reference_with<S: Sink>(
    pipeline: Pipeline,
    seconds: u32,
    count: usize,
    sink: S,
    mut after: impl FnMut(&mut S, u64) -> Result<()>,
) -> Result<S> {
    ensure!(
        (1..=3600).contains(&seconds) && count <= 5,
        "Invalid reference duration or audio count"
    );
    let v = pipeline.config;
    let mixer = Mixer::new(
        (0..count)
            .map(|i| Strip::new(format!("Reference {}", i + 1)))
            .collect(),
        true,
    )?;
    let mut session = Session::new(pipeline, mixer, sink)?;
    let mut frame = vec![0; v.surface_size()];
    let mut signals = vec![[0.0; crate::audio::BLOCK]; count];
    for i in 0..u64::from(v.fps) * u64::from(seconds) {
        while count != 0 && ticks(session.position(), RATE) < ticks(i + 1, v.fps) {
            for (n, signal) in signals.iter_mut().enumerate() {
                pattern::pulse(session.position(), n as u32, signal);
            }
            session.audio(&signals.iter().map(Some).collect::<Vec<_>>())?;
        }
        pattern::reference_frame(v, i, &mut frame);
        let sample = session.pipeline.upload(&frame)?;
        session
            .frame(i, &sample)
            .with_context(|| format!("Frame {i}"))?;
        after(session.sink_mut(), i + 1)?;
    }
    session.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vendor_neutral_priority_and_explicit_choice_after_reboot() {
        let nvidia = gpu::Card {
            vendor: 0x10de,
            device: 1,
            subsystem: 22,
            revision: 0,
            instance: 0,
        };
        let amd = gpu::Card {
            vendor: 0x1002,
            ..nvidia
        };
        let intel = gpu::Card {
            vendor: 0x8086,
            ..nvidia
        };
        assert_eq!(
            [nvidia.brand(), amd.brand(), intel.brand()],
            ["NVIDIA", "AMD", "Intel"]
        );
        let list = vec![(nvidia, 111, 1), (amd, 112, 0), (intel, 113, 0)];
        for &card in &[amd, nvidia, intel] {
            let selected = candidates(list.clone(), Some(111), Some(card), |a| *a).unwrap();
            assert_eq!(selected.len(), 1);
            assert_eq!(selected[0].0, card);
            assert!(candidates(
                list.clone(),
                None,
                Some(gpu::Card {
                    instance: 1,
                    ..card
                }),
                |a| *a
            )
            .is_err());
        }
        let auto = candidates(list.clone(), None, None, |a| *a).unwrap();
        assert_eq!([auto[0].0, auto[1].0, auto[2].0], [amd, intel, nvidia]);
        let auto = candidates(list, Some(111), None, |a| *a).unwrap();
        assert_eq!(auto[0].0, nvidia);
        assert_eq!(
            auto.into_iter().skip(1).find(|a| a.0 == amd).unwrap().0,
            amd
        );
    }
}
