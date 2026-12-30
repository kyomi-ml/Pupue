//! Single owner for real-time video, audio and output clocks. The host can
//! be completely idle while the media thread waits for its next deadline.
use crate::{
    audio::{Mixer, Strip},
    capture::Target,
    convert::Crop,
    input::VideoInput,
    mux::Sink,
    session::{Pipeline, Session},
    video::{ticks, Video, AAC_FRAMES, RATE, SECOND},
    wasapi::{self, timestamp, Inputs, Source},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub overlay: crate::overlay::Options,
    pub video: Video,
    pub target: Target,
    #[serde(default)]
    pub crop: Option<Crop>,
    #[serde(default)]
    pub cursor: bool,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub mix_only: bool,
    #[serde(default)]
    pub adapter: Option<u64>,
    #[serde(default)]
    pub gpu: Option<crate::gpu::Card>,
    #[serde(default)]
    pub headphones: Option<String>,
}
impl Settings {
    pub fn tracks(&self) -> Result<Vec<String>> {
        wasapi::monitor::validate(&self.sources, self.headphones.as_deref())?;
        Mixer::layout(
            &self
                .sources
                .iter()
                .map(|s| s.strip.clone())
                .collect::<Vec<_>>(),
            !self.mix_only,
        )
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Stats {
    #[serde(default)]
    pub camera: bool,
    #[serde(default)]
    pub camera_lost: bool,
    #[serde(default)]
    pub overlay_lost: bool,
    pub frames: u64,
    pub missed: u64,
    pub received: u64,
    pub elapsed_ms: u64,
    pub paused: bool,
    pub levels: Vec<f32>,
    pub disconnected: Vec<usize>,
    #[serde(default)]
    pub monitor_lost: bool,
    #[serde(default)]
    pub monitor_drops: u64,
    #[serde(default)]
    pub replay_ms: u64,
    #[serde(default)]
    pub pending_clips: usize,
    #[serde(default)]
    pub markers: usize,
}

pub struct Recorder<S> {
    video: Option<VideoInput>,
    inputs: Inputs,
    monitor: Option<wasapi::monitor::Monitor>,
    session: Session<S>,
    settings: Settings,
    epoch: i64,
    next: u64,
    stats: Stats,
    captured_before_pause: u64,
}

impl<S: Sink> Recorder<S> {
    pub fn start(settings: Settings, sink: S) -> Result<Self> {
        settings.target.check()?;
        wasapi::validate(&settings.sources)?;
        settings.tracks()?;
        let monitor = settings
            .headphones
            .as_deref()
            .map(wasapi::monitor::Monitor::open)
            .transpose()?;
        let mixer = Mixer::new(
            settings.sources.iter().map(|s| s.strip.clone()).collect(),
            !settings.mix_only,
        )?;
        let p = Pipeline::selected(settings.video, settings.adapter, settings.gpu)?;
        let mut inputs = Inputs::open(&settings.sources)?;
        let mut video = VideoInput::start(&p, settings.target, settings.crop, settings.cursor)?;
        video.decorate(settings.overlay, settings.target);
        let mut session = Session::new(p, mixer, sink)?;
        let first = video.frame(&session.pipeline).context("No first frame")?;
        let epoch = timestamp()?;
        inputs.start(epoch, 0)?;
        session.frame(0, &first)?;
        let stats = Stats {
            frames: 1,
            received: video.received(),
            ..Default::default()
        };
        Ok(Self {
            video: Some(video),
            inputs,
            monitor,
            session,
            settings,
            epoch,
            next: 1,
            stats,
            captured_before_pause: 0,
        })
    }

    pub fn description(&self) -> String {
        self.session.pipeline.description()
    }
    pub fn adapter(&self) -> Option<u64> {
        self.session
            .pipeline
            .hardware()
            .map(|hw| hw.device.adapter.luid)
    }
    pub fn tracks(&self) -> &[String] {
        self.session.mixer.tracks()
    }
    pub fn sink(&mut self) -> &mut S {
        self.session.sink_mut()
    }
    pub fn endpoint(&self) -> u64 {
        ticks(self.next, self.settings.video.fps) as u64
    }
    pub fn change_strip(&mut self, index: usize, settings: Strip) -> Result<()> {
        let cut = settings.monitor && (settings.mute || settings.volume == 0.);
        self.session.mixer.update(index, settings)?;
        if cut {
            self.flush_monitor();
        }
        Ok(())
    }
    fn flush_monitor(&mut self) {
        if self.monitor.as_mut().is_some_and(|m| m.pause().is_err()) {
            self.stats.monitor_lost = true;
            self.monitor = None;
        }
    }
    pub fn stats(&self) -> Stats {
        let mut stats = self.stats.clone();
        if let Some(video) = &self.video {
            (stats.camera, stats.camera_lost, stats.overlay_lost) = video.overlay_status();
        }
        stats.levels = self.session.mixer.levels().to_vec();
        if stats.paused {
            stats.levels.fill(0.0);
        }
        stats.disconnected = self.inputs.lost().to_vec();
        stats
    }

    fn flush_audio(&mut self, until: i64, final_block: bool) -> Result<()> {
        if self.settings.sources.is_empty() {
            return Ok(());
        }
        let slack = if final_block {
            0
        } else {
            u64::from(AAC_FRAMES)
        };
        let at = timestamp()?.saturating_sub(self.epoch).max(0);
        let sample = (i128::from(at) * i128::from(RATE) / i128::from(SECOND)) as u64;
        if self
            .session
            .mixer
            .gates(sample, crate::shortcut::Chord::down)
        {
            self.flush_monitor();
        }
        while ticks(self.session.position() + slack, RATE) < until {
            self.session.audio(&self.inputs.take())?;
            if !final_block {
                if let (Some(m), Some(block)) = (&mut self.monitor, self.session.mixer.headphones())
                {
                    match m.push(block) {
                        Ok(true) => {}
                        Ok(false) => self.stats.monitor_drops += 1,
                        Err(_) => {
                            self.stats.monitor_lost = true;
                            self.monitor = None;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn release_video(&mut self) {
        if let Some(video) = self.video.take() {
            let (_, camera, overlay) = video.overlay_status();
            self.stats.camera_lost |= camera;
            self.stats.overlay_lost |= overlay;
        }
    }

    pub fn pause(&mut self) -> Result<()> {
        ensure!(!self.stats.paused, "Already paused");
        self.release_video();
        self.inputs.poll(timestamp()?);
        self.inputs.pause()?;
        self.flush_audio(ticks(self.next, self.settings.video.fps), true)?;
        self.captured_before_pause = self.stats.received;
        self.session.mixer.reset();
        self.flush_monitor();
        self.stats.paused = true;
        Ok(())
    }

    pub fn resume(&mut self) -> Result<()> {
        ensure!(self.stats.paused, "Not paused");
        let p = &self.session.pipeline;
        let mut video = VideoInput::start(
            p,
            self.settings.target,
            self.settings.crop,
            self.settings.cursor,
        )?;
        video.decorate(self.settings.overlay, self.settings.target);
        let first = video.frame(p)?;
        let offset = ticks(self.next, self.settings.video.fps);
        self.epoch = timestamp()? - offset;
        self.inputs.start(self.epoch, self.session.position())?;
        self.session.frame(self.next, &first)?;
        self.video = Some(video);
        self.stats.paused = false;
        self.stats.frames += 1;
        self.next += 1;
        Ok(())
    }

    /// Change the video binding only on pause. Never transfer per-application
    /// sound to a different process as a side effect of selecting its window.
    pub fn select(&mut self, target: Target, crop: Option<Crop>) -> Result<()> {
        ensure!(self.stats.paused, "Pause before changing the source");
        for source in &self.settings.sources {
            use wasapi::Endpoint::*;
            if let Application { pid } | OtherApplications { exclude_pid: pid } = source.endpoint {
                if matches!(self.settings.target,Target::Window{pid:p,..} if p==pid) {
                    ensure!(matches!(target,Target::Window{pid:p,..} if p==pid),
                        "This recording uses application audio. Choose a window of the same application.");
                }
            }
        }
        let (width, height) = target.dimensions()?;
        if let Some(region) = crop {
            region.checked(width, height)?;
        }
        if self.settings.target != target {
            self.settings.overlay = Default::default();
        }
        self.settings.target = target;
        self.settings.crop = crop;
        Ok(())
    }

    /// Wait at most one audio poll period. A late encoder may drop a frame,
    /// but a duplicate frame number is never emitted and time never drifts.
    pub fn step(&mut self) -> Result<Duration> {
        if self.stats.paused {
            return Ok(Duration::from_millis(100));
        }
        let fps = self.settings.video.fps;
        let now = timestamp()?;
        let elapsed = (now - self.epoch).max(0);
        let due = ticks(self.next, fps);
        ensure!(
            elapsed - due < 5 * SECOND,
            "Recording interrupted for more than five seconds"
        );
        self.inputs.poll(now);
        // Keep 40 ms of headroom for endpoint/driver latency and packetisation.
        self.flush_audio(elapsed - SECOND / 25, false)?;
        if elapsed >= due {
            let real = (i128::from(elapsed) * i128::from(fps) / i128::from(SECOND)) as u64;
            if real > self.next + 1 {
                self.stats.missed += real - self.next;
                self.next = real;
            }
            let video = self.video.as_mut().context("No video source")?;
            let frame = video.frame(&self.session.pipeline)?;
            self.session.frame(self.next, &frame)?;
            self.stats.frames += 1;
            self.stats.received = self.captured_before_pause + video.received();
            self.next += 1;
        }
        self.stats.elapsed_ms = (ticks(self.next, fps) / 10_000) as u64;
        let wait = (self.epoch + ticks(self.next, fps) - timestamp()?).clamp(0, SECOND / 80);
        Ok(Duration::from_nanos(wait as u64 * 100))
    }

    pub fn finish(mut self) -> Result<(S, Stats)> {
        self.release_video();
        if !self.stats.paused {
            self.inputs.poll(timestamp()?);
        }
        self.flush_audio(ticks(self.next, self.settings.video.fps), true)?;
        let stats = self.stats();
        drop(self.inputs);
        Ok((self.session.finish()?, stats))
    }
}
