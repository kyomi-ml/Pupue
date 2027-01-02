use crate::library::recover;
use crate::video::Acceleration;
#[cfg(not(test))]
use crate::worker::Client;
use crate::{
    capture::{Source, Target},
    convert::Crop,
    recorder::{Settings, Stats},
    replay::Options,
    video::Video,
    wasapi::{Endpoint, Source as Audio},
    worker::{Action, Event},
};
use anyhow::{bail, ensure, Context, Result};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
};
#[cfg(test)]
use tests::Client;
use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Primary,
    Pause,
    Snapshot,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    #[default]
    Off,
    Output,
    App,
    Split,
}

#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub video: Video,
    pub capture: crate::capture::CaptureOptions,
    pub(crate) remembered: Option<crate::capture::display::Saved>,
    pub shortcuts: super::keys::Set,
    pub replay: Option<Options>,
    pub clip_shortcuts: super::keys::Set,
    pub bindings: Option<Vec<super::keys::Binding>>,
    pub audio: std::collections::BTreeMap<String, crate::audio::Strip>,
    pub directory: Option<PathBuf>,
    pub cursor: bool,
    pub clip_markers: bool,
    pub cs2: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cs2_key: Option<super::gsi::Fingerprint>,
    pub adapter: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<crate::gpu::Card>,
}

impl Preferences {
    pub fn bindings(&self) -> Vec<super::keys::Binding> {
        self.bindings
            .clone()
            .unwrap_or_else(|| super::keys::legacy(self.shortcuts, self.clip_shortcuts))
    }
    pub(super) fn load(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        ensure!(
            path.metadata()?.len() < 64 * 1024,
            "Invalid recording settings size"
        );
        let p: Self = serde_json::from_slice(&std::fs::read(path)?)?;
        p.video.validate()?;
        super::mixing::validate_saved(&p.audio)?;
        super::keys::validate(&p.bindings())?;
        ensure!(
            p.replay.is_none_or(|o| (15..=1200).contains(&o.seconds)),
            "Invalid replay duration"
        );
        ensure!(
            p.directory.as_ref().is_none_or(|d| d.is_absolute()),
            "Invalid recording folder"
        );
        Ok(p)
    }
    fn save(&self, path: &Path) -> Result<()> {
        let dir = path.parent().context("Missing settings folder")?;
        std::fs::create_dir_all(dir)?;
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut f, self)?;
        f.flush()?;
        f.as_file().sync_all()?;
        f.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
pub const PRESETS: [(u32, u32, u32, u32, Acceleration); 5] = [
    (1280, 720, 30, 5000, Acceleration::Hardware),
    (1920, 1080, 30, 10000, Acceleration::Hardware),
    (1920, 1080, 60, 20000, Acceleration::Hardware),
    (2560, 1440, 60, 32000, Acceleration::Hardware),
    (1280, 720, 30, 5000, Acceleration::Software),
];

#[cfg(test)]
pub fn preset(index: usize) -> Video {
    let (width, height, fps, kbps, encoder) = PRESETS[index];
    Video {
        width,
        height,
        fps,
        kbps,
        encoder,
    }
}
fn videos() -> Result<PathBuf> {
    // SAFETY: the shell returns a CoTaskMem-owned path, freed after copying.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None)?;
        let path = p.to_string();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(PathBuf::from(path?).join("Silune"))
    }
}

pub(super) fn recording_dir(dir: &Path) -> Result<PathBuf> {
    match Preferences::load(&dir.join("capture-v1.json"))?.directory {
        Some(path) => Ok(path),
        None => videos(),
    }
}
const MAX_SAVED_PENDING: usize = 64;

pub struct Model {
    #[cfg(test)]
    pub fixture_worker: Option<PathBuf>,
    pub overlay: crate::overlay::Options,
    pub scene: Option<Box<crate::scenes::Program>>,
    pub(super) transfer: Option<(u64, Box<crate::scenes::Program>)>,
    pub camera_name: String,
    pub(super) library: Option<crate::library::Sender>,
    saved_pending: std::collections::VecDeque<crate::library::Job>,
    pub ru: bool,
    pub source: Option<Source>,
    pub crop: Option<Crop>,
    pub photo: Option<Client>,
    pub sound: Sound,
    pub mic: bool,
    pub(super) mix: super::mixing::MixState,
    pub(super) pending_channel: Option<(u64, crate::audio::Strip)>,
    pub prefs: Preferences,
    pub status: String,
    pub detail: String,
    pub error: bool,
    pub stats: Stats,
    pub pending: bool,
    pub lab: bool,
    pub(super) lab_gpu: bool,
    pub uplink: bool,
    pub camera_only: bool,
    pub capture_id: u64,
    pub started: bool,
    pub client: Option<Client>,
    pub note: String,
    pub saved_clips: usize,
    // Lifetime of the host, independent of capture restarts between UI polls.
    pub(super) saved_replays_total: u64,
    pub(super) saved_recordings_total: u64,
    clip_number: u64,
    settings_file: PathBuf,
    pub(super) recovery: Option<recover::Recovery>,
    recovery_queue: std::collections::VecDeque<PathBuf>,
    pending_movie: Option<PathBuf>,
    pub(super) valid_settings: bool,
    pub(super) game: Option<String>,
    default_folder: PathBuf,
    pub(super) ack: Option<u64>,
    pub(super) selection: Option<(u64, Source, Option<Crop>)>,
}

impl Model {
    pub fn new(dir: &Path, ru: bool) -> Result<Self> {
        let settings_file = dir.join("capture-v1.json");
        let options = Preferences::load(&settings_file);
        let valid_settings = options.is_ok();
        let mut model = Self {
            #[cfg(test)]
            fixture_worker: None,
            overlay: Default::default(),
            scene: None,
            transfer: None,
            camera_name: String::new(),
            library: None,
            saved_pending: Default::default(),
            ru,
            source: None,
            crop: None,
            photo: None,
            sound: Sound::Off,
            mic: false,
            mix: Default::default(),
            pending_channel: None,
            prefs: options.unwrap_or_default(),
            status: String::new(),
            detail: String::new(),
            error: false,
            stats: Stats::default(),
            pending: false,
            lab: false,
            lab_gpu: false,
            uplink: false,
            camera_only: false,
            capture_id: 0,
            started: false,
            client: None,
            note: String::new(),
            saved_clips: 0,
            saved_replays_total: 0,
            saved_recordings_total: 0,
            clip_number: 0,
            settings_file,
            recovery: None,
            recovery_queue: Default::default(),
            pending_movie: None,
            valid_settings,
            game: None,
            default_folder: videos()?,
            ack: None,
            selection: None,
        };
        if valid_settings {
            model.recovery_queue = recover::interrupted(dir, model.folder());
            model.start_recovery();
        }
        if !valid_settings {
            model.fail(model.tr("Проверьте настройки записи", "Check recording preferences"));
        }
        Ok(model)
    }
    pub fn tr(&self, ru: &'static str, en: &'static str) -> &'static str {
        if self.ru {
            ru
        } else {
            en
        }
    }
    pub fn folder(&self) -> &Path {
        self.prefs
            .directory
            .as_deref()
            .unwrap_or(&self.default_folder)
    }
    pub fn ensure_dir(&self) -> Result<()> {
        crate::library::local_parent(self.folder())?;
        std::fs::create_dir_all(self.folder()).context("Recording folder is unavailable")?;
        crate::library::local_directory(self.folder())?;
        Ok(())
    }
    pub fn persist(&self) -> Result<()> {
        // Runtime presets must never replace the manual profile.
        if self.game.is_some() {
            return Ok(());
        }
        ensure!(
            self.valid_settings,
            "Original capture settings could not be read and were left intact"
        );
        self.prefs.save(&self.settings_file)
    }
    pub fn active(&self) -> bool {
        self.client.is_some() && !self.lab
    }
    pub fn busy(&self) -> bool {
        self.client.is_some() || self.photo.is_some()
    }
    pub fn available(&self, c: Control) -> bool {
        use Control::*;
        match c {
            Snapshot => {
                self.photo.is_none()
                    && (self.scene.is_none() || self.game.is_some())
                    && self.source.is_some()
                    && !self.pending
                    && !self.stats.paused
                    && !self.lab
            }
            Primary => !self.pending && !self.lab && (!self.active() || self.started),
            Pause => {
                self.active() && self.started && !self.pending && !self.uplink && !self.camera_only
            }
        }
    }
    pub fn app_pid(&self) -> Option<u32> {
        match self.source.as_ref()?.target {
            Target::Window { pid, .. } => Some(pid),
            _ => None,
        }
    }
    pub fn bind(&mut self, source: Source, crop: Option<Crop>) -> Result<()> {
        ensure!(
            self.scene.is_none() || self.game.is_some(),
            "Clear the scene before changing its capture input"
        );
        if let Some(worker) = &mut self.client {
            ensure!(
                self.stats.paused && !self.pending,
                "Pause before changing source"
            );
            let seq = worker.command(Action::Select {
                target: source.target,
                crop,
            })?;
            self.selection = Some((seq, source, crop));
            self.ack = Some(seq);
            self.pending = true;
        } else {
            self.select_source(source);
            self.crop = crop;
        }
        Ok(())
    }
    pub fn select_source(&mut self, source: Source) {
        if self
            .source
            .as_ref()
            .is_none_or(|old| old.target != source.target)
        {
            self.crop = None;
            self.clear_layers();
        }
        // Changing the selected window never transfers audio permission.
        if self
            .source
            .as_ref()
            .is_none_or(|old| old.target != source.target)
            && matches!(self.sound, Sound::App | Sound::Split)
        {
            self.sound = Sound::Off;
        }
        self.source = Some(source);
        self.status.clear();
        self.detail.clear();
        self.error = false;
    }
    pub fn sources(&self) -> Result<Vec<Audio>> {
        let mut inputs = Vec::new();
        match self.sound {
            Sound::Off => {}
            Sound::Output => inputs.push(Audio::new("System", Endpoint::Output { id: None })),
            Sound::App | Sound::Split => {
                let pid = self.app_pid().context("Select a window first")?;
                inputs.push(Audio::new("Application", Endpoint::Application { pid }));
                if self.sound == Sound::Split {
                    inputs.push(Audio::new(
                        "Other",
                        Endpoint::OtherApplications { exclude_pid: pid },
                    ));
                }
            }
        }
        if self.mic {
            inputs.push(Audio::new("Microphone", Endpoint::Input { id: None }));
        }
        self.resolved_sources(inputs)
    }
    pub fn start(&mut self, lab: bool) -> Result<()> {
        self.start_capture(lab, false, None, false)
    }
    pub(super) fn gpu_test(&mut self) -> Result<()> {
        self.start_capture(true, true, None, false)
    }
    pub(super) fn broadcast(
        &mut self,
        target: Option<crate::live::Destination>,
        only: bool,
    ) -> Result<()> {
        ensure!(
            self.game.is_none()
                && !self.pending
                && !self.lab
                && self.photo.is_none()
                && !self.camera_only,
            "Use a manually selected source for streaming"
        );
        if let Some(destination) = &target {
            destination.validate()?;
            ensure!(
                only || !self.prefs.video.encoder.hdr(),
                "Select SDR to broadcast while recording"
            );
            ensure!(
                only || self.prefs.video.encoder.h264() || destination.kbps.is_some(),
                "Choose a separate stream bitrate with HEVC or AV1"
            );
            ensure!(
                self.stats.broadcast.is_none() && !self.stats.paused,
                "Resume or end the current stream"
            );
            if !self.active() {
                if only {
                    return self.start_capture(false, false, target, false);
                }
                self.start(false)?;
            } else {
                ensure!(!only && self.started, "Finish the current recording first");
            }
        } else {
            ensure!(self.active() && self.started, "No active stream");
            if self.uplink {
                return self.stop();
            }
        }
        let worker = self.client.as_mut().context("No active stream")?;
        self.ack = Some(worker.command(Action::Broadcast { target })?);
        self.pending = true;
        Ok(())
    }
    pub(super) fn camera_output(&mut self, enabled: bool) -> Result<()> {
        ensure!(
            self.game.is_none()
                && !self.pending
                && !self.lab
                && self.photo.is_none()
                && !self.stats.paused,
            "Choose an active manual source"
        );
        if !self.active() {
            ensure!(enabled, "No camera session");
            return self.start_capture(false, false, None, true);
        }
        ensure!(self.started, "Wait for the camera");
        if !enabled && self.camera_only {
            return self.stop();
        }
        ensure!(
            enabled == self.stats.virtual_camera.is_none(),
            "Review camera state"
        );
        let worker = self.client.as_mut().context("No active output")?;
        self.ack = Some(worker.command(Action::CameraOutput { enabled })?);
        self.pending = true;
        Ok(())
    }
    fn start_capture(
        &mut self,
        lab: bool,
        gpu: bool,
        live: Option<crate::live::Destination>,
        camera_only: bool,
    ) -> Result<()> {
        let uplink = live.is_some();
        ensure!(self.client.is_none(), "Already recording");
        let prefix = if lab { "Lab" } else { "Silune" };
        let filename = format!(
            "{prefix} {}.mp4",
            Local::now().format("%Y-%m-%d %H-%M-%S-%3f")
        );
        let path = self.folder().join(&filename);
        let action = if lab {
            Action::Reference {
                gpu: gpu.then_some(self.prefs.gpu).flatten(),
                video: if gpu {
                    Video {
                        encoder: if self.prefs.video.encoder.h264() {
                            Acceleration::Hardware
                        } else {
                            self.prefs.video.encoder
                        },
                        ..self.prefs.video
                    }
                } else {
                    Video {
                        width: 640,
                        height: 360,
                        kbps: 3000,
                        fps: 30,
                        encoder: Acceleration::Software,
                    }
                },
                path,
                seconds: if gpu { 2 } else { 6 },
            }
        } else {
            let scene = if self.game.is_none() {
                self.scene.clone()
            } else {
                None
            };
            let target = if scene.as_ref().is_none_or(|s| s.requires_capture()) {
                let t = self
                    .source
                    .as_ref()
                    .context("Select a capture source")?
                    .target;
                t.check()?;
                Some(t)
            } else {
                None
            };
            let sources = if camera_only { vec![] } else { self.sources()? };
            super::mixing::check_chords(&sources, &self.prefs.bindings())?;
            let settings = Settings {
                capture: self.prefs.capture,
                crop_size: if self.crop.is_some() && scene.is_none() {
                    target.map(Target::dimensions).transpose()?
                } else {
                    None
                },
                display_key: if scene.is_none() {
                    target.map(|t| self.check_display(t)).transpose()?.flatten()
                } else {
                    None
                },
                overlay: if self.game.is_some() || scene.is_some() {
                    Default::default()
                } else {
                    self.overlay
                },
                video: if uplink {
                    Video {
                        encoder: self.prefs.video.encoder.stream(),
                        ..self.prefs.video
                    }
                } else {
                    self.prefs.video
                },
                target,
                scene,
                crop: self.crop,
                cursor: self.prefs.cursor,
                headphones: if camera_only {
                    None
                } else {
                    self.monitor_device(&sources)
                },
                sources,
                mix_only: false,
                adapter: self.prefs.adapter,
                gpu: self.prefs.gpu,
            };
            if camera_only {
                Action::CameraOnly { settings }
            } else if let Some(target) = live {
                Action::Uplink { settings, target }
            } else if let Some(options) = self.prefs.replay {
                options.validate_duration()?;
                Action::Buffered {
                    settings,
                    path,
                    options,
                }
            } else {
                Action::Start { settings, path }
            }
        };
        if !uplink && !camera_only && (lab || self.prefs.replay.is_none_or(|o| o.also_record)) {
            self.ensure_dir()?;
        }
        let executable = std::env::current_exe()?;
        #[cfg(test)]
        let executable = self.fixture_worker.clone().unwrap_or(executable);
        let client = Client::spawn(&executable, action)?;
        if !lab && !camera_only && !uplink && self.prefs.replay.is_none_or(|o| o.also_record) {
            let path = self.folder().join(&filename);
            if let Some(dir) = self.settings_file.parent() {
                let _ = recover::remember(dir, &path);
            }
            self.pending_movie = Some(path);
        }
        self.client = Some(client);
        self.capture_id = self.capture_id.wrapping_add(1);
        self.uplink = uplink;
        self.camera_only = camera_only;
        self.lab = lab;
        self.lab_gpu = lab && gpu;
        self.pending = true;
        self.stats = Stats::default();
        self.saved_clips = 0;
        self.detail = if camera_only || uplink || self.prefs.replay.is_some() && !lab {
            String::new()
        } else {
            filename
        };
        self.error = false;
        self.note.clear();
        self.status = if camera_only {
            self.tr("Запуск виртуальной камеры", "Starting virtual camera")
        } else if uplink {
            self.tr("Подготовка эфира", "Preparing stream")
        } else if lab {
            self.tr("Lab · проверка без звука", "Lab · silent test")
        } else {
            self.tr("Подготовка записи", "Preparing")
        }
        .into();
        Ok(())
    }
    pub fn clip(&mut self, length: Option<u32>) -> Result<u64> {
        ensure!(
            !self.uplink && !self.camera_only,
            "Start a replay buffer before saving clips"
        );
        ensure!(
            self.active() && self.started && !self.pending,
            "Start replay first"
        );
        let options = self.prefs.replay.context("Instant replay is off")?;
        let seconds = length.unwrap_or(options.seconds);
        ensure!(
            (15..=options.seconds).contains(&seconds),
            "Choose a clip length within the replay buffer"
        );
        self.clip_number += 1;
        let path = self.folder().join(format!(
            "Clip {} {:04}.mp4",
            Local::now().format("%Y-%m-%d %H-%M-%S-%3f"),
            self.clip_number
        ));
        let seq = self
            .client
            .as_mut()
            .context("Start replay first")?
            .command(Action::Clip { seconds, path })?;
        self.detail = self.tr("Сохранение клипа…", "Saving clip…").into();
        Ok(seq)
    }
    pub fn mark(&mut self) -> Result<u64> {
        ensure!(
            !self.uplink && !self.camera_only,
            "Markers need a recording or replay"
        );
        ensure!(
            self.active() && self.started && !self.pending,
            "Start recording first"
        );
        self.client
            .as_mut()
            .context("Start recording first")?
            .command(Action::Mark)
    }
    pub fn stop(&mut self) -> Result<()> {
        if self.lab {
            return Ok(());
        }
        if let Some(client) = &mut self.client {
            self.ack = Some(client.command(Action::Stop)?);
            self.pending = true;
            self.status = self.tr("Сохранение", "Saving").into();
        }
        Ok(())
    }
    pub fn pause(&mut self) -> Result<()> {
        ensure!(
            !self.uplink && !self.camera_only,
            "End the stream before pausing"
        );
        if let Some(client) = &mut self.client {
            self.ack = Some(client.command(if self.stats.paused {
                Action::Resume
            } else {
                Action::Pause
            })?);
            self.pending = true;
        }
        Ok(())
    }
    pub fn fail(&mut self, detail: impl Into<String>) {
        self.error = true;
        self.status = self.tr("Проверьте параметры", "Check settings").into();
        self.detail = detail.into();
    }
    pub(super) fn check_display(&self, target: Target) -> Result<Option<[u8; 32]>> {
        let Some((handle, _)) = target.display() else {
            return Ok(None);
        };
        let id = crate::capture::display::identity(handle);
        if self.game.is_none() && self.scene.is_none() {
            if let Some(saved) = &self.prefs.remembered {
                ensure!(
                    id == Some(saved.id) && saved.resolve()?.0.target == target,
                    "Saved display changed. Select the display again."
                );
            }
        }
        Ok(id)
    }
    pub(super) fn snapshot_guard(
        &self,
        target: Target,
        crop: Option<Crop>,
    ) -> Result<crate::snapshot::Guard> {
        target.check()?;
        let crop_size = crop.map(|_| target.dimensions()).transpose()?;
        Ok(crate::snapshot::Guard {
            display_key: self.check_display(target)?,
            crop_size,
        })
    }
    pub fn snapshot(&mut self) -> Result<()> {
        ensure!(self.available(Control::Snapshot), "Select an active source");
        let target = self
            .source
            .as_ref()
            .context("Select a capture source")?
            .target;
        let guard = self.snapshot_guard(target, self.crop)?;
        self.ensure_dir()?;
        let path = self.folder().join(format!(
            "Silune {}.png",
            Local::now().format("%Y-%m-%d %H-%M-%S-%3f")
        ));
        self.photo = Some(Client::spawn(
            &std::env::current_exe()?,
            Action::Snapshot {
                path,
                target,
                guard,
                crop: self.crop,
                cursor: self.prefs.cursor,
            },
        )?);
        Ok(())
    }
    fn poll_photo(&mut self) -> Result<bool> {
        let Some(client) = &mut self.photo else {
            return Ok(false);
        };
        let response = client.poll();
        if matches!(response, Ok(None)) {
            return Ok(false);
        }
        self.photo = None;
        match response?.context("Screenshot unavailable")?.body {
            Event::Image {
                path,
                width,
                height,
            } => {
                if !self.active() {
                    self.error = false;
                    self.status = format!(
                        "{} · {width} × {height}",
                        self.tr("Кадр сохранён", "Screenshot saved")
                    );
                }
                self.detail = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                Ok(true)
            }
            Event::Failed { reason } => bail!("{reason}"),
            _ => bail!("Unexpected screenshot response"),
        }
    }
    pub fn poll(&mut self) -> Result<bool> {
        self.poll_with(|_, _, _| {})
    }
    pub(super) fn poll_with(&mut self, observe: impl FnOnce(u64, u64, &Event)) -> Result<bool> {
        if self.poll_photo()? {
            return Ok(true);
        }
        let Some(client) = &mut self.client else {
            return Ok(false);
        };
        let msg = match client.poll() {
            Ok(Some(m)) => m,
            Ok(None) => return Ok(false),
            Err(e) => {
                self.interrupted();
                return Err(e);
            }
        };
        // A tick can drain several replies, including a rejected command.
        // Report each one while the originating capture ID is still current.
        observe(self.capture_id, msg.seq, &msg.body);
        if self.ack == Some(msg.seq) {
            self.pending = false;
            self.ack = None;
            if let Some((seq, next)) = self.transfer.take() {
                if seq == msg.seq && matches!(msg.body, Event::State { .. }) {
                    self.scene = Some(next);
                }
            }
            if let Some((seq, settings)) = self.pending_channel.take() {
                if seq == msg.seq && matches!(msg.body, Event::State { .. }) {
                    self.accept_channel(settings)?;
                }
            }
            if let Some((seq, source, crop)) = self.selection.take() {
                if seq == msg.seq && matches!(msg.body, Event::State { .. }) {
                    if self
                        .source
                        .as_ref()
                        .is_none_or(|old| old.target != source.target)
                    {
                        self.clear_layers();
                    }
                    self.source = Some(source);
                    self.crop = crop;
                }
            }
            if matches!(msg.body, Event::State { .. }) {
                self.error = false;
                self.status.clear();
            }
        }
        match msg.body {
            Event::Image { .. } => bail!("Unexpected image event"),
            Event::Started {
                encoder,
                adapter,
                tracks,
            } => {
                self.started = true;
                if self.lab {
                    self.note = encoder;
                } else {
                    self.pending = self.ack.is_some();
                    self.status.clear();
                    self.note = if tracks.is_empty() {
                        encoder
                    } else {
                        format!("{} · {}", tracks.len(), encoder)
                    };
                    if let Some(adapter) = adapter {
                        self.prefs.adapter = Some(adapter);
                        let _ = self.persist();
                    }
                }
            }
            Event::State { stats } => {
                if stats.markers > self.stats.markers {
                    self.detail = format!(
                        "{} {} · {:.2} s",
                        self.tr("Метка", "Marker"),
                        stats.markers,
                        stats.elapsed_ms as f64 / 1000.
                    );
                }
                self.stats = stats;
            }
            Event::ClipSaved { clip } => {
                let submitted = self.index(
                    &clip.path,
                    crate::library::Kind::Replay,
                    clip.end_ms.saturating_sub(clip.start_ms),
                );
                self.saved_clips = self.saved_clips.saturating_add(1);
                if !self.lab
                    && submitted
                    && clip.warning.is_none()
                    && clip.frames > 0
                    && clip.end_ms > clip.start_ms
                {
                    self.saved_replays_total = self.saved_replays_total.saturating_add(1);
                }
                self.error = clip.warning.is_some();
                self.detail = clip.warning.unwrap_or_else(|| {
                    format!(
                        "{} {} · {:.2} – {:.2} s",
                        self.tr("Клип", "Clip"),
                        self.saved_clips,
                        clip.start_ms as f64 / 1000.,
                        clip.end_ms as f64 / 1000.
                    )
                });
                if !submitted {
                    self.index_failed(&clip.path);
                }
                if !self.pending {
                    self.status.clear();
                }
            }
            Event::Ended { stats, warning } => {
                let uplink = self.uplink;
                let camera_only = self.camera_only;
                self.stats = stats;
                self.reset();
                self.error = warning.is_some();
                if camera_only {
                    self.status = self.tr("Камера выключена", "Camera off").into();
                    self.detail = warning.unwrap_or_default();
                    return Ok(true);
                }
                if uplink {
                    self.status = self.tr("Эфир завершён", "Stream ended").into();
                    self.detail = warning.unwrap_or_default();
                    return Ok(true);
                }
                self.status = self.tr("Повторы остановлены", "Replay stopped").into();
                self.detail = warning.unwrap_or_else(|| {
                    format!(
                        "{} · {}",
                        self.tr("Сохранено клипов", "Clips saved"),
                        self.saved_clips
                    )
                });
            }
            Event::Saved {
                path,
                stats,
                warning,
            } => {
                let lab = self.lab;
                let submitted = self.index(
                    &path,
                    if lab {
                        crate::library::Kind::Lab
                    } else {
                        crate::library::Kind::Recording
                    },
                    stats.elapsed_ms,
                );
                if !lab && submitted && warning.is_none() && stats.frames > 0 {
                    self.saved_recordings_total = self.saved_recordings_total.saturating_add(1);
                }
                self.stats = stats;
                self.reset();
                self.error = warning.is_some();
                self.status = if warning.is_some() {
                    self.tr(
                        "Запись прервана и сохранена",
                        "Recording interrupted and saved",
                    )
                } else {
                    self.tr("Запись сохранена", "Recording saved")
                }
                .into();
                self.detail = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                if warning.is_some() || !lab {
                    self.note = warning.unwrap_or_default();
                }
                if !submitted {
                    self.index_failed(&path);
                }
            }
            Event::Failed { reason } => {
                self.interrupted();
                bail!("{reason}");
            }
            Event::Rejected { reason } => bail!("{reason}"),
        }
        Ok(true)
    }
    fn index(&mut self, path: &Path, kind: crate::library::Kind, duration: u64) -> bool {
        if self.library.is_none() {
            return true;
        }
        if self.saved_pending.len() >= MAX_SAVED_PENDING {
            return false;
        }
        self.saved_pending.push_back(crate::library::Job::Saved {
            path: path.to_owned(),
            kind,
            game: self.game.clone(),
            duration,
        });
        !self.flush_index(false)
    }
    pub(super) fn index_pending(&self) -> bool {
        !self.saved_pending.is_empty()
    }
    /// Keep STOP responsive even if a scan fills the library channel. Only
    /// shutdown waits for delivery, before the library worker is joined.
    pub(super) fn flush_index(&mut self, shutdown: bool) -> bool {
        use std::sync::mpsc::TrySendError;
        let Some(tx) = &self.library else {
            return false;
        };
        while let Some(job) = self.saved_pending.pop_front() {
            let result = if shutdown {
                tx.send(job).map_err(|e| TrySendError::Disconnected(e.0))
            } else {
                tx.try_send(job)
            };
            match result {
                Ok(()) => {}
                Err(TrySendError::Full(job)) => {
                    self.saved_pending.push_front(job);
                    break;
                }
                Err(TrySendError::Disconnected(job)) => {
                    self.saved_pending.clear();
                    if let crate::library::Job::Saved { path, .. } = job {
                        self.index_failed(&path);
                    }
                    return true;
                }
            }
        }
        false
    }
    fn index_failed(&mut self, path: &Path) {
        self.error = true;
        self.detail = format!(
            "{} · {}",
            self.tr(
                "Видео сохранено, но добавить его в «Клипы» не удалось.",
                "Video saved, but it could not be added to Clips."
            ),
            path.display()
        );
    }
    pub fn clear_layers(&mut self) {
        self.scene = None;
        self.overlay = Default::default();
        self.camera_name.clear();
    }
    fn interrupted(&mut self) {
        let path = self.pending_movie.take();
        self.reset();
        if let Some(path) = path {
            if self.recovery_queue.len() < 64 {
                self.recovery_queue.push_back(path);
            }
            self.start_recovery();
        }
    }
    fn start_recovery(&mut self) {
        while self.recovery.is_none() {
            let Some(path) = self.recovery_queue.pop_front() else {
                break;
            };
            if path.parent() != Some(self.folder()) {
                continue;
            }
            // An unmounted removable volume is not evidence that a partial
            // was deleted. Retain the receipt for the next launch.
            if crate::library::local_directory(self.folder()).is_err() {
                continue;
            }
            if matches!(path.with_extension("mp4.partial").try_exists(), Ok(false)) {
                if let Some(dir) = self.settings_file.parent() {
                    recover::forget(dir, &path);
                }
                continue;
            }
            self.recovery = recover::Recovery::start(path);
        }
    }
    pub(super) fn poll_recovery(&mut self) -> bool {
        let Some(job) = self.recovery.as_mut() else {
            return false;
        };
        let Some(result) = job.poll() else {
            return false;
        };
        if result.is_ok() {
            if let Some(dir) = self.settings_file.parent() {
                recover::forget(dir, &job.path);
            }
        }
        self.recovery = None;
        self.start_recovery();
        match result {
            Ok((path, duration)) => {
                if !self.index(&path, crate::library::Kind::Recording, duration) {
                    self.index_failed(&path);
                }
                self.note = format!(
                    "{} · {}",
                    self.tr("Запись восстановлена", "Recording recovered"),
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
            }
            Err(_) => {
                self.note = self
                    .tr(
                        "Проверьте папку записи. Файл .partial оставлен без изменений.",
                        "Check the recording folder. The .partial file was left untouched.",
                    )
                    .into();
            }
        }
        true
    }
    fn reset(&mut self) {
        if let Some(path) = self.pending_movie.take() {
            if let Some(dir) = self.settings_file.parent() {
                recover::forget(dir, &path);
            }
        }
        if !self.lab && self.game.is_none() {
            self.clear_layers();
        }
        self.selection = None;
        self.transfer = None;
        self.pending_channel = None;
        self.stats.paused = false;
        self.stats.broadcast = None;
        self.uplink = false;
        self.camera_only = false;
        self.stats.virtual_camera = None;
        self.client.take();
        self.started = false;
        self.pending = false;
        self.ack = None;
        self.lab = false;
        self.lab_gpu = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::{self, Message};
    use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

    // Exercise the real control loop, including a disconnected replay worker,
    // without starting another process or opening capture devices.
    pub enum Client {
        Live(worker::Client),
        Simulated {
            seq: u64,
            events: Receiver<Message<Event>>,
        },
    }
    impl Client {
        pub fn spawn(exe: &Path, action: Action) -> Result<Self> {
            worker::Client::spawn(exe, action).map(Self::Live)
        }
        pub fn command(&mut self, action: Action) -> Result<u64> {
            match self {
                Self::Live(client) => client.command(action),
                Self::Simulated { seq, .. } => {
                    *seq += 1;
                    Ok(*seq)
                }
            }
        }
        pub fn poll(&mut self) -> Result<Option<Message<Event>>> {
            match self {
                Self::Live(client) => client.poll(),
                Self::Simulated { events, .. } => match events.try_recv() {
                    Ok(msg) => Ok(Some(msg)),
                    Err(TryRecvError::Empty) => Ok(None),
                    Err(TryRecvError::Disconnected) => bail!("Worker disconnected"),
                },
            }
        }
    }
    impl Model {
        pub(in crate::ui) fn simulated_capture(&mut self) -> SyncSender<Message<Event>> {
            let (tx, events) = mpsc::sync_channel(8);
            self.client = Some(Client::Simulated { seq: 1, events });
            self.capture_id += 1;
            self.started = true;
            tx
        }
    }

    #[test]
    fn missing_folder_keeps_the_receipt_until_storage_returns() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let folder = root.join("unmounted");
        let movie = folder.join("Silune 3.mp4");
        let mut model = Model::new(root, false)?;
        model.prefs.directory = Some(folder.clone());
        model.persist()?;
        recover::remember(root, &movie)?;
        drop(model);
        drop(Model::new(root, false)?);
        assert_eq!(recover::interrupted(root, &folder).front(), Some(&movie));
        std::fs::create_dir(&folder)?;
        drop(Model::new(root, false)?);
        assert!(recover::interrupted(root, &folder).is_empty());
        Ok(())
    }

    #[test]
    fn saved_video_retries_without_blocking_and_drains_in_order() {
        use crate::library::{Job, Kind};
        let temp = tempfile::tempdir().unwrap();
        let mut model = Model::new(temp.path(), false).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        tx.send(Job::Request(1, serde_json::Value::Null)).unwrap();
        model.library = Some(tx);
        let path = temp.path().join("clip.mp4");
        assert!(model.index(&path, Kind::Replay, 123));
        assert!(model.index(&path, Kind::Recording, 456));
        assert!(model.index_pending());
        assert!(matches!(rx.try_recv().unwrap(), Job::Request(1, _)));
        assert!(!model.flush_index(false));
        assert!(matches!(
            rx.try_recv().unwrap(),
            Job::Saved {
                kind: Kind::Replay,
                duration: 123,
                ..
            }
        ));
        assert!(!model.flush_index(true));
        assert!(matches!(
            rx.try_recv().unwrap(),
            Job::Saved {
                kind: Kind::Recording,
                duration: 456,
                ..
            }
        ));
        assert!(!model.index_pending());
        for _ in 0..=MAX_SAVED_PENDING {
            assert!(model.index(&path, Kind::Replay, 123));
        }
        assert!(!model.index(&path, Kind::Recording, 789));
        drop(rx);
        assert!(model.flush_index(false));
        assert!(!model.index_pending());
        assert!(model.error && model.detail.contains("clip.mp4"));
    }

    #[test]
    fn only_durable_non_capture_choices_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Model::new(dir.path(), true).unwrap();
        m.select_source(Source {
            label: "Transient".into(),
            target: Target::Window { handle: 1, pid: 10 },
        });
        m.mic = true;
        m.sound = Sound::Split;
        m.crop = Some(Crop {
            x: 4,
            y: 2,
            width: 500,
            height: 300,
        });
        m.prefs.shortcuts = super::super::keys::Set::ControlShift;
        m.prefs.replay = Some(Options::default());
        m.prefs.video = preset(4);
        assert_eq!(m.sources().unwrap().len(), 3);
        m.persist().unwrap();
        m.select_source(Source {
            label: "Other".into(),
            target: Target::Window { handle: 2, pid: 20 },
        });
        assert_eq!(m.sound, Sound::Off);
        assert!(m.crop.is_none());
        let m = Model::new(dir.path(), false).unwrap();
        assert!(m.crop.is_none());
        assert_eq!(m.prefs.shortcuts, super::super::keys::Set::ControlShift);
        assert_eq!(m.prefs.replay, Some(Options::default()));
        assert!(!m.active());
        assert_eq!(m.prefs.video.encoder, Acceleration::Software);
        assert!(m.source.is_none() && !m.mic && m.sources().unwrap().is_empty());
    }
}
