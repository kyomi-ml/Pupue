use crate::video::Acceleration;
use crate::{
    capture::{Source, Target},
    convert::Crop,
    recorder::{Settings, Stats},
    replay::Options,
    video::Video,
    wasapi::{Endpoint, Source as Audio},
    worker::{Action, Client, Event},
};
use anyhow::{bail, ensure, Context, Result};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
};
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
    fn load(path: &Path) -> Result<Self> {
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
pub struct Model {
    #[cfg(test)]
    pub fixture_worker: Option<PathBuf>,
    pub overlay: crate::overlay::Options,
    pub camera_name: String,
    pub(super) library: Option<crate::library::Sender>,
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
    pub started: bool,
    pub client: Option<Client>,
    pub note: String,
    pub saved_clips: usize,
    clip_number: u64,
    settings_file: PathBuf,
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
            camera_name: String::new(),
            library: None,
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
            started: false,
            client: None,
            note: String::new(),
            saved_clips: 0,
            clip_number: 0,
            settings_file,
            valid_settings,
            game: None,
            default_folder: videos()?,
            ack: None,
            selection: None,
        };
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
        std::fs::create_dir_all(self.folder()).context("Recording folder is unavailable")?;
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
                    && self.source.is_some()
                    && !self.pending
                    && !self.stats.paused
                    && !self.lab
            }
            Primary => !self.pending && !self.lab && (!self.active() || self.started),
            Pause => self.active() && self.started && !self.pending,
        }
    }
    pub fn app_pid(&self) -> Option<u32> {
        match self.source.as_ref()?.target {
            Target::Window { pid, .. } => Some(pid),
            _ => None,
        }
    }
    pub fn bind(&mut self, source: Source, crop: Option<Crop>) -> Result<()> {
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
        self.start_capture(lab, false)
    }
    pub(super) fn gpu_test(&mut self) -> Result<()> {
        self.start_capture(true, true)
    }
    fn start_capture(&mut self, lab: bool, gpu: bool) -> Result<()> {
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
                        encoder: Acceleration::Hardware,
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
            let target = self
                .source
                .as_ref()
                .context("Select a capture source")?
                .target;
            target.check()?;
            let sources = self.sources()?;
            super::mixing::check_chords(&sources, &self.prefs.bindings())?;
            let settings = Settings {
                overlay: if self.game.is_some() {
                    Default::default()
                } else {
                    self.overlay
                },
                video: self.prefs.video,
                target,
                crop: self.crop,
                cursor: self.prefs.cursor,
                headphones: self.monitor_device(&sources),
                sources,
                mix_only: false,
                adapter: self.prefs.adapter,
                gpu: self.prefs.gpu,
            };
            if let Some(options) = self.prefs.replay {
                options.validate(settings.video, settings.tracks()?.len())?;
                Action::Buffered {
                    settings,
                    path,
                    options,
                }
            } else {
                Action::Start { settings, path }
            }
        };
        self.ensure_dir()?;
        let executable = std::env::current_exe()?;
        #[cfg(test)]
        let executable = self.fixture_worker.clone().unwrap_or(executable);
        let client = Client::spawn(&executable, action)?;
        self.client = Some(client);
        self.lab = lab;
        self.pending = true;
        self.stats = Stats::default();
        self.saved_clips = 0;
        self.detail = if self.prefs.replay.is_some() && !lab {
            String::new()
        } else {
            filename
        };
        self.error = false;
        self.note.clear();
        self.status = if lab {
            self.tr("Lab · проверка без звука", "Lab · silent test")
        } else {
            self.tr("Подготовка записи", "Preparing")
        }
        .into();
        Ok(())
    }
    pub fn clip(&mut self, length: Option<u32>) -> Result<()> {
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
        self.client
            .as_mut()
            .context("Start replay first")?
            .command(Action::Clip { seconds, path })?;
        self.detail = self.tr("Сохранение клипа…", "Saving clip…").into();
        Ok(())
    }
    pub fn mark(&mut self) -> Result<()> {
        ensure!(
            self.active() && self.started && !self.pending,
            "Start recording first"
        );
        self.client
            .as_mut()
            .context("Start recording first")?
            .command(Action::Mark)?;
        Ok(())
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
    pub fn snapshot(&mut self) -> Result<()> {
        ensure!(self.available(Control::Snapshot), "Select an active source");
        let target = self
            .source
            .as_ref()
            .context("Select a capture source")?
            .target;
        target.check()?;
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
                self.reset();
                return Err(e);
            }
        };
        if self.ack == Some(msg.seq) {
            self.pending = false;
            self.ack = None;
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
                self.index(
                    &clip.path,
                    crate::library::Kind::Replay,
                    clip.end_ms.saturating_sub(clip.start_ms),
                );
                self.saved_clips += 1;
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
                if !self.pending {
                    self.status.clear();
                }
            }
            Event::Ended { stats, warning } => {
                self.stats = stats;
                self.reset();
                self.error = warning.is_some();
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
                self.index(
                    &path,
                    if lab {
                        crate::library::Kind::Lab
                    } else {
                        crate::library::Kind::Recording
                    },
                    stats.elapsed_ms,
                );
                self.stats = stats;
                self.reset();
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
            }
            Event::Failed { reason } => {
                self.reset();
                bail!("{reason}");
            }
            Event::Rejected { reason } => bail!("{reason}"),
        }
        Ok(true)
    }
    fn index(&self, path: &Path, kind: crate::library::Kind, duration: u64) {
        if let Some(tx) = &self.library {
            let _ = tx.try_send(crate::library::Job::Saved {
                path: path.to_owned(),
                kind,
                game: self.game.clone(),
                duration,
            });
        }
    }
    pub fn clear_layers(&mut self) {
        self.overlay = Default::default();
        self.camera_name.clear();
    }
    fn reset(&mut self) {
        if !self.lab && self.game.is_none() {
            self.clear_layers();
        }
        self.selection = None;
        self.pending_channel = None;
        self.stats.paused = false;
        self.client.take();
        self.started = false;
        self.pending = false;
        self.ack = None;
        self.lab = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
