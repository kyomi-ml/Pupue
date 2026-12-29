use super::canvas::Area;
use crate::{
    capture::{Source, Target},
    convert::Crop,
    recorder::{Settings, Stats},
    video::{Acceleration, Video},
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
#[repr(usize)]
pub enum Control {
    Close = 101,
    Minimize,
    Expand,
    Source,
    Quality,
    Sound,
    Mic,
    Folder,
    Lab,
    Primary,
    Pause,
    Destination,
    Snapshot,
    More,
}
pub const CONTROLS: [Control; 14] = [
    Control::Close,
    Control::Minimize,
    Control::Expand,
    Control::Snapshot,
    Control::More,
    Control::Source,
    Control::Quality,
    Control::Sound,
    Control::Mic,
    Control::Destination,
    Control::Folder,
    Control::Lab,
    Control::Pause,
    Control::Primary,
];
impl Control {
    pub fn from_id(id: usize) -> Option<Self> {
        CONTROLS.into_iter().find(|c| *c as usize == id)
    }
    pub fn area(self, active: bool) -> Area {
        use Control::*;
        match self {
            Close => Area(11., 8., 20., 28.),
            Minimize => Area(31., 8., 20., 28.),
            Expand => Area(51., 8., 20., 28.),
            Snapshot => Area(351., 4., 36., 36.),
            More => Area(389., 4., 36., 36.),
            Source => Area(18., 188., 404., 46.),
            Quality => Area(18., 234., 404., 46.),
            Sound => Area(18., 292., 404., 46.),
            Mic => Area(18., 338., 404., 46.),
            Destination => Area(18., 393., 404., 35.),
            Folder => Area(18., 442., 46., 44.),
            Lab => Area(72., 442., 76., 44.),
            Pause => Area(156., 442., 48., 44.),
            Primary => {
                if active {
                    Area(212., 442., 210., 44.)
                } else {
                    Area(156., 442., 266., 44.)
                }
            }
        }
    }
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
    pub directory: Option<PathBuf>,
    pub cursor: bool,
    pub adapter: Option<u64>,
}

impl Preferences {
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

pub const PRESETS: [(u32, u32, u32, u32, Acceleration); 5] = [
    (1280, 720, 30, 5000, Acceleration::Hardware),
    (1920, 1080, 30, 10000, Acceleration::Hardware),
    (1920, 1080, 60, 20000, Acceleration::Hardware),
    (2560, 1440, 60, 32000, Acceleration::Hardware),
    (1280, 720, 30, 5000, Acceleration::Software),
];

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
pub fn quality(v: Video) -> String {
    let encoder = match v.encoder {
        Acceleration::Hardware => "GPU",
        Acceleration::Software => "CPU",
    };
    format!(
        "{}p  ·  {} FPS  ·  {} Mbps  ·  {}",
        v.height,
        v.fps,
        v.kbps as f32 / 1000.,
        encoder
    )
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

pub struct Model {
    pub ru: bool,
    pub source: Option<Source>,
    pub crop: Option<Crop>,
    pub photo: Option<Client>,
    pub sound: Sound,
    pub mic: bool,
    pub prefs: Preferences,
    pub status: String,
    pub detail: String,
    pub error: bool,
    pub stats: Stats,
    pub pending: bool,
    pub lab: bool,
    pub started: bool,
    pub expanded: bool,
    pub client: Option<Client>,
    pub closing: bool,
    pub note: String,
    settings_file: PathBuf,
    valid_settings: bool,
    default_folder: PathBuf,
    ack: Option<u64>,
    selection: Option<(u64, Source, Option<Crop>)>,
}

impl Model {
    pub fn new(dir: &Path, ru: bool) -> Result<Self> {
        let settings_file = dir.join("capture-v1.json");
        let options = Preferences::load(&settings_file);
        let valid_settings = options.is_ok();
        let mut model = Self {
            ru,
            source: None,
            crop: None,
            photo: None,
            sound: Sound::Off,
            mic: false,
            prefs: options.unwrap_or_default(),
            status: String::new(),
            detail: String::new(),
            error: false,
            stats: Stats::default(),
            pending: false,
            lab: false,
            started: false,
            expanded: false,
            client: None,
            closing: false,
            note: String::new(),
            settings_file,
            valid_settings,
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
            Close | Minimize | Expand | Folder => true,
            Snapshot => {
                self.photo.is_none()
                    && self.source.is_some()
                    && !self.pending
                    && !self.closing
                    && !self.stats.paused
                    && !self.lab
            }
            More => true,
            Source => !self.busy() || self.active() && self.stats.paused && !self.pending,
            Primary => !self.pending && !self.lab && (!self.active() || self.started),
            Pause => self.active() && self.started && !self.pending,
            _ => self.client.is_none(),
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
    pub fn sound_label(&self, s: Sound) -> &'static str {
        match s {
            Sound::Off => self.tr("Выключен", "Off"),
            Sound::Output => self.tr("Системный звук", "System audio"),
            Sound::App => self.tr("Только приложение", "Application only"),
            Sound::Split => self.tr("Приложение + остальное", "Application + other audio"),
        }
    }
    pub fn source_label(&self) -> &str {
        self.source
            .as_ref()
            .map(|s| s.label.as_str())
            .unwrap_or(self.tr("Выбрать источник", "Choose a source"))
    }
    pub fn label(&self, c: Control) -> String {
        use Control::*;
        match c {
            Close => self.tr("Закрыть", "Close"),
            Minimize => self.tr("Свернуть", "Minimize"),
            More => self.tr(
                "Параметры записи и сочетания клавиш",
                "Recording options and shortcuts",
            ),
            Snapshot => self.tr("Сохранить кадр PNG", "Save PNG screenshot"),
            Expand => {
                if self.expanded {
                    self.tr("Уменьшить", "Restore")
                } else {
                    self.tr("Увеличить", "Expand")
                }
            }
            Source => return format!("{} · {}", self.tr("Захват", "Capture"), self.source_label()),
            Quality => {
                return format!(
                    "{} · {}",
                    self.tr("Качество", "Quality"),
                    quality(self.prefs.video)
                )
            }
            Sound => {
                return format!(
                    "{} · {}",
                    self.tr("Звук", "Audio"),
                    self.sound_label(self.sound)
                )
            }
            Mic => {
                return format!(
                    "{} · {}",
                    self.tr("Микрофон", "Microphone"),
                    self.mic_label()
                )
            }
            Destination => {
                return format!(
                    "{} · {}",
                    self.tr("Куда сохранять", "Save to"),
                    self.folder().display()
                )
            }
            Folder => self.tr("Открыть папку", "Open folder"),
            Lab => self.tr("Проверить запись в Lab", "Run a silent Lab test"),
            Primary => {
                if self.pending {
                    self.tr("Подождите…", "Working…")
                } else if self.active() {
                    self.tr("Остановить", "Stop recording")
                } else {
                    self.tr("Начать запись", "Start recording")
                }
            }
            Pause => {
                if self.stats.paused {
                    self.tr("Продолжить", "Resume")
                } else {
                    self.tr("Пауза", "Pause")
                }
            }
        }
        .into()
    }
    pub fn mic_label(&self) -> &'static str {
        if self.mic {
            self.tr("По умолчанию", "Default input")
        } else {
            self.tr("Выключен", "Off")
        }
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
        Ok(inputs)
    }
    pub fn start(&mut self, lab: bool) -> Result<()> {
        ensure!(self.client.is_none(), "Already recording");
        let prefix = if lab { "Lab" } else { "Silune" };
        let filename = format!(
            "{prefix} {}.mp4",
            Local::now().format("%Y-%m-%d %H-%M-%S-%3f")
        );
        let path = self.folder().join(&filename);
        let action = if lab {
            Action::Reference {
                video: Video {
                    width: 640,
                    height: 360,
                    kbps: 3000,
                    fps: 30,
                    encoder: Acceleration::Software,
                },
                path,
                seconds: 6,
            }
        } else {
            let target = self
                .source
                .as_ref()
                .context("Select a capture source")?
                .target;
            target.check()?;
            Action::Start {
                path,
                settings: Settings {
                    video: self.prefs.video,
                    target,
                    crop: self.crop,
                    cursor: self.prefs.cursor,
                    sources: self.sources()?,
                    mix_only: false,
                    adapter: self.prefs.adapter,
                },
            }
        };
        self.ensure_dir()?;
        let client = Client::spawn(&std::env::current_exe()?, action)?;
        self.client = Some(client);
        self.lab = lab;
        self.pending = true;
        self.stats = Stats::default();
        self.detail = filename;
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
            if let Some((seq, source, crop)) = self.selection.take() {
                if seq == msg.seq && matches!(msg.body, Event::State { .. }) {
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
                if !self.lab {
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
                self.stats = stats;
            }
            Event::Saved {
                path,
                stats,
                warning,
            } => {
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
                self.note = warning.unwrap_or_default();
            }
            Event::Failed { reason } => {
                self.reset();
                bail!("{reason}");
            }
            Event::Rejected { reason } => bail!("{reason}"),
        }
        Ok(true)
    }
    fn reset(&mut self) {
        self.selection = None;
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
        assert_eq!(m.prefs.video.encoder, Acceleration::Software);
        assert!(m.source.is_none() && !m.mic && m.sources().unwrap().is_empty());
    }
}
