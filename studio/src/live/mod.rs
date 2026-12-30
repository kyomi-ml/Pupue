//! Optional live branch. The default fan-out shares the recording encoder;
//! only the composite audio track is eligible for transmission.
mod destination;
mod metrics;
mod net;
mod rtmp;
mod transport;
use crate::{
    avc::{self, Parameters},
    encode::Encoder,
    session::Hardware,
    video::{self, Packet, Video},
};
use anyhow::{ensure, Result};
pub use destination::Destination;
use destination::Endpoint;
pub use metrics::Status;
use std::sync::{
    atomic::Ordering::{Relaxed, Release},
    Arc,
};
use windows::Win32::Media::MediaFoundation::IMFSample;

#[derive(Clone, Copy)]
struct Description {
    video: Video,
    audio: bool,
}
struct Unit {
    tick: u64,
    audio: bool,
    key: Option<Arc<Parameters>>,
    data: Vec<u8>,
}
impl Unit {
    fn idr(&self) -> bool {
        self.key.is_some()
    }
}

pub(crate) struct Live {
    link: net::Link,
    video: Video,
    pub(crate) first_tick: u64,
    since: std::time::Instant,
    sound: bool,
    encrypted: bool,
    params: Option<Arc<Parameters>>,
    extra: Option<Encoder>,
    separate: bool,
    control: metrics::Controller,
    forced: Option<u64>,
    disabled: bool,
}
impl Live {
    pub fn start(
        d: Destination,
        mut video: Video,
        has_audio: bool,
        hw: Option<&Hardware>,
        header: Option<&Parameters>,
        only: bool,
    ) -> Result<Self> {
        ensure!(
            !video.encoder.hdr(),
            "Select SDR to broadcast while recording"
        );
        let target = d.endpoint()?;
        anyhow::ensure!(
            video.encoder.h264() || (!only && d.kbps.is_some()),
            "Select a separate H.264 stream bitrate for HEVC or AV1 recordings"
        );
        video.encoder = video.encoder.stream();
        let encrypted = target.tls || !target.passphrase.is_empty();
        let audio = has_audio && d.sound;
        let separate = d.kbps.is_some() && !only;
        let extra = if let Some(kbps) = d.kbps.filter(|_| separate) {
            video.kbps = kbps;
            // Keep the new transform on the device that owns the input pool.
            Some(Encoder::video(
                video,
                hw.map(|h| &h.device.manager),
                hw.map(|h| h.device.adapter.luid),
            )?)
        } else {
            None
        };
        let params = match extra.as_ref() {
            Some(enc) => enc
                .header()
                .ok()
                .and_then(|b| Parameters::from_annex_b(&b).ok()),
            None => header.cloned(),
        }
        .map(Arc::new);
        let link = net::Link::spawn(target, Description { video, audio }, d.reconnect)?;
        Ok(Self {
            link,
            video,
            first_tick: 0,
            since: std::time::Instant::now(),
            sound: audio,
            encrypted,
            params,
            extra,
            separate,
            control: metrics::Controller::new(video.kbps, d.adaptive),
            forced: None,
            disabled: false,
        })
    }
    pub fn status(&self) -> Status {
        Status {
            elapsed_ms: self.since.elapsed().as_millis() as u64,
            adaptive: self.control.adaptive,
            target_kbps: self.control.current.into(),
            separate: self.separate,
            audio: self.sound,
            encrypted: self.encrypted,
            ..self.link.stats.status()
        }
    }
    pub fn audio(&mut self, position: u64, bytes: &[u8]) {
        if self.sound && self.link.ready() && !self.link.want_key() {
            self.link.submit(Unit {
                tick: video::ticks(position, video::RATE) as u64,
                audio: true,
                key: None,
                data: bytes.to_vec(),
            });
        }
    }
    fn submit(&mut self, tick: u64, key: bool, data: Vec<u8>) {
        let Some(params) = self.params.as_ref() else {
            return;
        };
        self.link.submit(Unit {
            tick,
            audio: false,
            key: key.then(|| params.clone()),
            data,
        });
    }
    pub fn shared(&mut self, p: &Packet, avcc: &[u8], key: bool, header: Option<&Parameters>) {
        // A shared transform may still release samples from before consent.
        if self.separate || self.disabled || p.time < self.first_tick as i64 {
            return;
        }
        if self.params.is_none() {
            self.params = header.cloned().map(Arc::new);
        }
        if self.link.ready() {
            if key {
                if let Ok(current) = Parameters::from_annex_b(&p.data) {
                    self.params = Some(Arc::new(current));
                }
            }
            self.submit(p.time as u64, key, avcc.to_vec());
        }
    }
    pub fn before_frame(&mut self, primary: &Encoder, sample: &IMFSample, t: i64, d: i64) {
        if self.disabled || !self.link.ready() {
            return;
        }
        let ms = t as u64 / 10_000;
        let force = self.link.want_key()
            && self
                .forced
                .is_none_or(|last| ms.saturating_sub(last) >= 450);
        if force {
            self.forced = Some(ms);
        }
        let rate_control = self.extra.as_ref().unwrap_or(primary);
        if let Some(target) = self
            .control
            .adjust(ms, self.link.stats.stress.load(Relaxed))
        {
            if rate_control.bitrate(target).is_err() {
                // Retain the operating rate if the driver cannot change it live.
                self.control.adaptive = false;
                self.control.current = self.video.kbps;
            } else {
                self.video.kbps = target;
            }
        }
        if force {
            let _ = rate_control.key_frame();
        }
        let Some(enc) = self.extra.as_mut() else {
            return;
        };
        let result = enc
            .push(sample, t, d)
            .and_then(|packets| self.extra_packets(packets));
        if result.is_err() {
            self.disabled = true;
            self.link.finish(false);
            self.link.stats.reason.store(5, Relaxed);
            self.link.stats.state.store(metrics::FAILED, Release);
            self.extra = None;
        }
    }
    fn extra_packets(&mut self, packets: Vec<Packet>) -> Result<()> {
        for p in packets {
            let (key, sample) = avc::sample(&p.data)?;
            if key {
                if let Ok(params) = Parameters::from_annex_b(&p.data) {
                    self.params = Some(Arc::new(params));
                }
            }
            ensure!(
                p.time >= 0 && (!key || self.params.is_some()),
                "Stream encoder unavailable"
            );
            self.submit(p.time as u64, key, sample);
        }
        Ok(())
    }
    pub fn finish(mut self) {
        if let Some(enc) = self.extra.take() {
            if let Ok(packets) = enc.finish() {
                let _ = self.extra_packets(packets);
            }
        }
        self.link.finish(true);
    }
}
