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
    pub capture: crate::capture::CaptureOptions,
    /// Recheck the selection in the media worker after GPU initialization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_key: Option<[u8; 32]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_size: Option<(u32, u32)>,
    #[serde(default)]
    pub overlay: crate::overlay::Options,
    pub video: Video,
    pub target: Option<Target>,
    #[serde(default)]
    pub scene: Option<Box<crate::scenes::Program>>,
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
    pub dxgi: bool,
    #[serde(default)]
    pub slow_encode: u64,
    #[serde(default)]
    pub encode_us: u64,
    #[serde(default)]
    pub max_encode_us: u64,
    #[serde(default)]
    pub encode_busy: bool,
    #[serde(default)]
    pub border_declined: bool,
    #[serde(default)]
    pub repeated: u64,
    #[serde(default)]
    pub recovered: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub virtual_camera: Option<crate::virtual_camera::Status>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broadcast: Option<crate::live::Status>,
    #[serde(default)]
    pub camera: bool,
    #[serde(default)]
    pub camera_lost: bool,
    #[serde(default)]
    pub overlay_lost: bool,
    #[serde(default)]
    pub written_bytes: u64,
    pub frames: u64,
    pub missed: u64,
    pub received: u64,
    pub elapsed_ms: u64,
    pub paused: bool,
    pub levels: Vec<f32>,
    pub disconnected: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_inputs: Vec<wasapi::InputStats>,
    #[serde(default)]
    pub monitor_lost: bool,
    #[serde(default)]
    pub monitor_drops: u64,
    #[serde(default)]
    pub replay_ms: u64,
    /// Retained compressed packets and sample tables, including pinned exports.
    #[serde(default)]
    pub replay_bytes: u64,
    #[serde(default)]
    pub pending_clips: usize,
    #[serde(default)]
    pub markers: usize,
}

pub struct Recorder<S> {
    video: Option<VideoInput>,
    pending_scene: Option<(Box<crate::scenes::Program>, Option<Target>)>,
    scene_result: Option<Result<()>>,
    inputs: Inputs,
    monitor: Option<wasapi::monitor::Monitor>,
    session: Session<S>,
    settings: Settings,
    epoch: i64,
    next: u64,
    stats: Stats,
    captured_before_pause: u64,
    pressure: u32,
}

impl<S: Sink> Recorder<S> {
    pub fn start(settings: Settings, sink: S) -> Result<Self> {
        if settings.scene.as_ref().is_none_or(|s| s.requires_capture()) {
            settings
                .target
                .context("Select a capture source")?
                .check()?;
        }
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
        let preferred = settings.adapter.or_else(|| {
            if settings.gpu.is_some()
                || settings.scene.is_some()
                || settings.video.encoder == crate::video::Acceleration::Software
            {
                return None;
            }
            let (handle, _) = settings.target?.display()?;
            crate::gpu::owner(handle)
        });
        let p = Pipeline::selected(settings.video, preferred, settings.gpu)?;
        let mut inputs = Inputs::for_recording(&settings.sources, settings.target)?;
        let mut video = VideoInput::configured(&p, &settings)?;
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
            pending_scene: None,
            scene_result: None,
            inputs,
            monitor,
            session,
            settings,
            epoch,
            next: 1,
            stats,
            captured_before_pause: 0,
            pressure: 0,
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
    /// Ask the encoder to close the open fragment at the next frame. The
    /// regular one-second keyframes remain the fallback on unsupported MFTs.
    pub(crate) fn expedite_replay(&self) {
        if !self.stats.paused {
            self.session.request_key_frame();
        }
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
    pub(crate) fn uplink(&mut self, target: crate::live::Destination) -> Result<()> {
        self.session.broadcast_with(Some(target), true)
    }
    pub fn share_camera(&mut self, on: bool) -> Result<()> {
        ensure!(
            !on || !self.settings.video.encoder.hdr(),
            "Select SDR to share the camera while recording"
        );
        ensure!(!self.stats.paused, "Resume to share the camera");
        self.video.as_mut().context("No camera output")?.share(on)
    }
    pub fn broadcast(&mut self, target: Option<crate::live::Destination>) -> Result<()> {
        ensure!(
            target.is_none() || !self.stats.paused,
            "Resume to broadcast"
        );
        self.session.broadcast(target)
    }
    pub fn stats(&self) -> Stats {
        let mut stats = self.stats.clone();
        stats.broadcast = self.session.broadcast_status();
        if let Some(video) = &self.video {
            (stats.camera, stats.camera_lost, stats.overlay_lost) = video.overlay_status();
            stats.virtual_camera = video.output_status();
            let (dxgi, declined, recovered) = video.capture_status();
            stats.dxgi = dxgi;
            stats.border_declined |= declined;
            stats.recovered = stats.recovered.saturating_add(recovered);
        }
        stats.levels = self.session.mixer.levels().to_vec();
        if stats.paused {
            stats.levels.fill(0.0);
        }
        stats.disconnected = self.inputs.lost().to_vec();
        stats.audio_inputs = self.inputs.stats(&self.session.mixer);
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
            let (dxgi, declined, recoveries) = video.capture_status();
            self.stats.dxgi = dxgi;
            self.stats.border_declined |= declined;
            self.stats.recovered = self.stats.recovered.saturating_add(recoveries);
            self.stats.camera_lost |= camera;
            self.stats.overlay_lost |= overlay;
        }
    }

    pub fn pause(&mut self) -> Result<()> {
        ensure!(!self.stats.paused, "Already paused");
        ensure!(self.pending_scene.is_none(), "Scene switch in progress");
        // Break the outbound connection first. Resume never restarts sharing.
        self.session.broadcast(None)?;
        self.release_video();
        self.inputs.poll(timestamp()?);
        self.inputs.suspend();
        self.stats.disconnected = self.inputs.lost().to_vec();
        self.flush_audio(ticks(self.next, self.settings.video.fps), true)?;
        self.captured_before_pause = self.stats.received;
        self.session.mixer.reset();
        self.flush_monitor();
        self.stats.paused = true;
        self.stats.encode_busy = false;
        self.pressure = 0;
        Ok(())
    }

    pub fn resume(&mut self) -> Result<()> {
        ensure!(self.stats.paused, "Not paused");
        let p = &self.session.pipeline;
        let mut video = VideoInput::configured(p, &self.settings)?;
        let offset = ticks(self.next, self.settings.video.fps);
        let first = video.frame_at(p, offset as u64 / 10_000)?;
        self.epoch = timestamp()? - offset;
        let audio = self.inputs.resume(self.epoch, self.session.position());
        self.stats.disconnected = self.inputs.lost().to_vec();
        audio?;
        if let Err(error) = self.session.frame(self.next, &first) {
            self.inputs.suspend();
            self.stats.disconnected = self.inputs.lost().to_vec();
            return Err(error);
        }
        self.stats.received = self.captured_before_pause + video.received();
        self.video = Some(video);
        self.stats.paused = false;
        self.stats.frames += 1;
        self.next += 1;
        Ok(())
    }

    /// Queue a switch. Continue calling step and read take_result after each
    /// step. Only a successfully rendered frame commits the resume settings.
    pub fn take_scene(
        &mut self,
        show: Box<crate::scenes::Program>,
        main: Option<Target>,
        fx: crate::scenes::Transition,
    ) -> Result<()> {
        ensure!(
            !self.stats.paused && self.settings.scene.is_some(),
            "Start recording a scene before switching"
        );
        ensure!(
            self.pending_scene.is_none() && self.scene_result.is_none(),
            "Scene switch in progress"
        );
        self.video.as_mut().context("No scene output")?.take_scene(
            self.session.pipeline.hardware(),
            &show,
            main,
            self.settings.crop,
            fx,
        )?;
        self.pending_scene = Some((show, main));
        Ok(())
    }
    pub fn take_result(&mut self) -> Option<Result<()>> {
        self.scene_result.take()
    }

    /// Change the video binding only on pause. Never transfer per-application
    /// sound to a different process as a side effect of selecting its window.
    pub fn select(&mut self, target: Target, crop: Option<Crop>) -> Result<()> {
        ensure!(
            self.settings.scene.is_none(),
            "Stop the scene before changing its capture input"
        );
        ensure!(self.stats.paused, "Pause before changing the source");
        for source in &self.settings.sources {
            use wasapi::Endpoint::*;
            if let Application { pid } | OtherApplications { exclude_pid: pid } = source.endpoint {
                if matches!(self.settings.target,Some(Target::Window{pid:p,..}) if p==pid) {
                    ensure!(matches!(target,Target::Window{pid:p,..} if p==pid),
                        "This recording uses application audio. Choose a window of the same application.");
                }
            }
        }
        let (width, height) = target.dimensions()?;
        if let Some(region) = crop {
            region.checked(width, height)?;
        }
        if self.settings.target != Some(target) {
            self.inputs.bind_window(Some(target));
            self.settings.overlay = Default::default();
            self.settings.display_key = target
                .display()
                .and_then(|(h, _)| crate::capture::display::identity(h));
        }
        self.settings.target = Some(target);
        self.settings.crop_size = crop.map(|_| (width, height));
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
            let frame = video.frame_at(
                &self.session.pipeline,
                ticks(self.next, fps) as u64 / 10_000,
            )?;
            let start = std::time::Instant::now();
            self.session.frame(self.next, &frame)?;
            // Includes synchronous mux and sink time; this is a wall-clock
            // measurement, not an estimate of GPU kernel duration.
            let us = start.elapsed().as_micros().min(u128::from(u32::MAX)) as u64;
            let stats = &mut self.stats;
            stats.max_encode_us = stats.max_encode_us.max(us);
            stats.encode_us = if stats.frames <= 1 {
                us
            } else {
                (stats.encode_us * 7 + us) / 8
            };
            if us * u64::from(fps) > 1_000_000 {
                stats.slow_encode += 1;
                self.pressure = (self.pressure + 4).min(fps.max(5));
            } else {
                self.pressure = self.pressure.saturating_sub(1);
            }
            stats.encode_busy = self.pressure >= fps.max(10) / 2;
            if let Some(result) = video.take_result() {
                if let Some((show, main)) = self.pending_scene.take().filter(|_| result.is_ok()) {
                    self.settings.scene = Some(show);
                    if self.settings.target != main {
                        self.inputs.bind_window(main);
                    }
                    self.settings.target = main;
                }
                self.scene_result = Some(result);
            }
            self.stats.frames += 1;
            let received = self.captured_before_pause + video.received();
            if received == self.stats.received && self.settings.scene.is_none() {
                self.stats.repeated += 1;
            }
            self.stats.received = received;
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
