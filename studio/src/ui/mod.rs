//! Recording controls for the main Silune menu. Own the worker and optional
//! thread hotkeys here so switching pages never restarts capture.
mod keys;
mod mixing;
mod model;
use crate::{
    capture::{self, Source, Target},
    convert::Crop,
    replay::Options,
    video::Video,
};
use anyhow::{ensure, Context, Result};
use keys::{Binding, Command, Event as KeyEvent, Gesture, Keys};
use model::{Control, Model, Sound};
use serde::Deserialize;
use serde_json::{json, Value};
pub(crate) fn recording_dir(dir: &Path) -> Result<PathBuf> {
    model::recording_dir(dir)
}
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Inspect {
        ru: bool,
    },
    Sources,
    Select {
        token: u64,
    },
    Crop {
        region: Option<Crop>,
    },
    Video {
        video: Video,
        gpu: Option<crate::gpu::Card>,
    },
    Gpus,
    GpuTest,
    Cursor {
        enabled: bool,
    },
    Folder {
        path: Option<PathBuf>,
    },
    Bindings {
        bindings: Vec<Binding>,
    },
    Learn {
        enabled: bool,
    },
    Replay {
        options: Option<Options>,
    },
    Clip {
        short: bool,
    },
    Mark,
    Sound {
        sound: Sound,
    },
    Microphone {
        enabled: bool,
    },
    AudioList,
    AddAudio {
        token: u64,
        voice: bool,
    },
    RemoveAudio {
        index: usize,
    },
    Channel {
        index: usize,
        settings: crate::audio::Strip,
    },
    Headphones {
        token: Option<u64>,
    },
    Start,
    Pause,
    Stop,
    Snapshot,
    Lab,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum FrameRequest {
    Preview { key: u64 },
}

struct Menu {
    model: Model,
    keys: Keys,
    holding: Option<Binding>,
    conflict: bool,
    learning: Option<Instant>,
    list: Vec<(u64, Source)>,
    audio_list: Vec<(u64, crate::wasapi::catalog::Choice)>,
    counter: u64,
    revision: u64,
    preview_key: u64,
    preview_target: Option<(Target, Option<Crop>, bool)>,
    size: Option<(u32, u32)>,
}
impl Menu {
    fn new(dir: &Path) -> Result<Self> {
        let mut model = Model::new(dir, true)?;
        let mut keys = Keys::default();
        let conflict = keys
            .install(&model.prefs.bindings(), || Ok(()))
            .map_err(|e| model.fail(e.to_string()))
            .is_err();
        Ok(Self {
            model,
            keys,
            conflict,
            learning: None,
            holding: None,
            list: vec![],
            audio_list: Vec::new(),
            counter: 0,
            revision: 0,
            preview_key: 0,
            preview_target: None,
            size: None,
        })
    }
    fn view(&mut self) -> Value {
        self.revision += 1;
        let m = &self.model;
        let selected = m
            .source
            .as_ref()
            .map(|s| (s.target, m.crop, m.prefs.cursor));
        if self.preview_target != selected {
            self.preview_target = selected;
            self.preview_key += 1;
        }
        let source = m.source.as_ref().map(|s| {
            json!({
                "label":s.label,"window":matches!(s.target,Target::Window{..}),
                "duplicate":matches!(s.target,Target::Duplicate{..}),
                "size":self.size,"crop":m.crop,"key":self.preview_key
            })
        });
        let audio = m.sources().unwrap_or_default();
        json!({"mixer":m.mixer_view(&audio),"revision":self.revision,"source":source,
            "folder":m.folder(),"defaultFolder":m.prefs.directory.is_none(),
            "sound":m.sound,"mic":m.mic,"video":m.prefs.video,"gpu":m.prefs.gpu,"cursor":m.prefs.cursor,
            "replay":m.prefs.replay, "bindingConflict":self.conflict, "learning":self.learning.is_some(), "savedClips":m.saved_clips,
            "bindings":m.prefs.bindings(),"tracks":audio.into_iter().map(|s|s.strip.name).collect::<Vec<_>>(),
            "status":m.status,"detail":m.detail,"note":m.note,"stats":m.stats,"error":m.error,
            "active":m.active(),"lab":m.lab,"started":m.started,"pending":m.pending,
            "photo":m.photo.is_some(),"canSnapshot":m.available(Control::Snapshot)})
    }
    fn preview(&self, key: u64) -> Result<(Target, Option<Crop>, bool)> {
        ensure!(
            self.learning.is_none()
                && self.model.available(Control::Snapshot)
                && self.preview_key == key,
            "Preview unavailable"
        );
        let target = self.preview_target.context("Select a capture source")?;
        target.0.check()?;
        Ok(target)
    }
    fn sources(&mut self) -> Result<Value> {
        let mut sources = capture::monitors()?;
        let count = sources.len();
        if (2..=8).contains(&count) {
            sources.push(Source {
                target: Target::displays(&sources)?,
                label: format!("{count}"),
            });
        }
        for i in 0..count {
            if let Target::Monitor { handle } = sources[i].target {
                sources.push(Source {
                    target: Target::Duplicate { handle },
                    label: sources[i].label.clone(),
                });
            }
        }
        sources.extend(capture::windows()?);
        self.list.clear();
        let m = &self.model;
        let mut items = vec![];
        for src in sources.into_iter().take(256) {
            if m.active()
                && matches!(m.sound, Sound::App | Sound::Split)
                && !matches!(src.target,Target::Window{pid,..} if Some(pid)==m.app_pid())
            {
                continue;
            }
            self.counter = self
                .counter
                .checked_add(1)
                .context("Source list limit reached")?;
            let ty = match src.target {
                Target::Monitor { .. } => "monitor",
                Target::Duplicate { .. } => "duplicate",
                Target::Displays { .. } => "displays",
                Target::Window { .. } => "window",
            };
            items.push(json!({"token":self.counter,"kind":ty,"label":src.label.chars().take(120).collect::<String>(),
                "current":m.source.as_ref().is_some_and(|s|s.target==src.target)}));
            self.list.push((self.counter, src));
        }
        Ok(json!({"items":items}))
    }
    fn request(&mut self, r: Request) -> Result<Value> {
        let m = &mut self.model;
        ensure!(
            !m.busy()
                || matches!(
                    r,
                    Request::Inspect { .. }
                        | Request::Stop
                        | Request::Pause
                        | Request::Snapshot
                        | Request::Channel { .. }
                        | Request::Mark
                        | Request::Clip { .. }
                )
                || (m.active()
                    && m.stats.paused
                    && !m.pending
                    && matches!(
                        r,
                        Request::Sources | Request::Select { .. } | Request::Crop { .. }
                    )),
            "Finish the current operation first"
        );
        ensure!(
            self.learning.is_none()
                || matches!(
                    r,
                    Request::Learn { .. } | Request::Inspect { .. } | Request::Bindings { .. }
                ),
            "Finish assigning the shortcut first"
        );
        let old = m.prefs.clone();
        let mut save = false;
        match r {
            Request::Inspect { ru } => m.ru = ru,
            Request::Sources => return self.sources(),
            Request::Select { token } => {
                let (_, source) = self
                    .list
                    .iter()
                    .find(|(t, _)| *t == token)
                    .context("Refresh the source list")?;
                source.target.check()?;
                let size = source.target.dimensions()?;
                let crop = if m.source.as_ref().is_some_and(|s| s.target == source.target) {
                    m.crop.filter(|c| c.checked(size.0, size.1).is_ok())
                } else {
                    None
                };
                m.bind(source.clone(), crop)?;
                if m.selection.is_none() {
                    self.size = Some(size);
                }
                self.list.clear();
            }
            Request::Crop { region } => {
                let source = m.source.clone().context("Select a capture source")?;
                let size = source.target.dimensions()?;
                if let Some(region) = region {
                    region.checked(size.0, size.1)?;
                }
                m.bind(source, region)?;
                self.size = Some(size);
            }
            Request::Gpus => {
                let items=crate::gpu::adapters()?.into_iter().map(|a|
                    json!({"key":a.card,"name":a.name,"brand":a.card.brand(),"displays":a.outputs})
                ).collect::<Vec<_>>();
                return Ok(json!({"items":items}));
            }
            Request::GpuTest => m.gpu_test()?,
            Request::Video { video, gpu } => {
                if let Some(selected) = gpu {
                    if video.encoder == crate::video::Acceleration::Hardware {
                        ensure!(
                            crate::gpu::adapters()?.iter().any(|a| a.card == selected),
                            "Selected graphics card unavailable. Choose Auto or another GPU."
                        );
                    }
                }
                m.prefs.video = video.validate()?;
                m.prefs.gpu = gpu;
                save = true;
            }
            Request::Cursor { enabled } => {
                m.prefs.cursor = enabled;
                save = true;
            }
            Request::Folder { path } => {
                if let Some(dir) = path.as_deref() {
                    crate::worker::check_path(dir)?;
                    ensure!(dir.is_dir(), "Choose an existing folder on a local drive");
                }
                m.prefs.directory = path;
                save = true;
            }
            Request::Learn { enabled: true } => {
                self.keys.install(&[], || Ok(()))?;
                self.learning = Some(Instant::now() + Duration::from_secs(12));
            }
            Request::Learn { enabled: false } => {
                self.end_learning();
                return Ok(self.view());
            }
            Request::Bindings { bindings } => {
                mixing::check_chords(&m.sources()?, &bindings)?;
                keys::check_buffer(&bindings, m.prefs.replay.map(|o| o.seconds))?;
                if let Err(e) = self.keys.install(&bindings, || {
                    m.prefs.bindings = Some(bindings.clone());
                    m.prefs.shortcuts = keys::Set::Off;
                    m.prefs.clip_shortcuts = keys::Set::Off;
                    m.persist()
                }) {
                    m.prefs = old;
                    return Err(e);
                }
                self.conflict = false;
                self.learning = None;
                m.status.clear();
                m.detail.clear();
                m.error = false;
                return Ok(self.view());
            }
            Request::Replay { options } => {
                if let Some(o) = options {
                    keys::check_buffer(&m.prefs.bindings(), Some(o.seconds))?;
                    o.validate(m.prefs.video, mixing::layout(&m.sources()?)?.len())?;
                }
                m.prefs.replay = options;
                save = true;
            }
            Request::Clip { short } => m.clip(short.then_some(15))?,
            Request::Mark => m.mark()?,
            Request::Sound { sound } => {
                ensure!(
                    m.app_pid().is_some() || !matches!(sound, Sound::App | Sound::Split),
                    "Select a window first"
                );
                m.rebuild_audio(|m| {
                    m.sound = sound;
                    Ok(())
                })?;
            }
            Request::Microphone { enabled } => m.rebuild_audio(|m| {
                m.mic = enabled;
                Ok(())
            })?,
            Request::AudioList => {
                let entries = crate::wasapi::catalog::choices()?;
                self.audio_list.clear();
                let mut items = Vec::new();
                for entry in entries {
                    use crate::wasapi::Endpoint::*;
                    let kind = match entry.endpoint {
                        Input { .. } => "input",
                        Output { .. } => "output",
                        Application { .. } => "application",
                        OtherApplications { .. } => continue,
                    };
                    self.counter = self
                        .counter
                        .checked_add(1)
                        .context("Source list limit reached")?;
                    items.push(json!({"token":self.counter,"kind":kind,"label":entry.label.chars().take(100).collect::<String>()}));
                    self.audio_list.push((self.counter, entry));
                }
                return Ok(json!({"items":items}));
            }
            Request::AddAudio { token, voice } => {
                let entry = self
                    .audio_list
                    .iter()
                    .find(|(t, _)| *t == token)
                    .context("Refresh audio sources")?
                    .1
                    .clone();
                m.rebuild_audio(|m| m.add_audio(entry, voice))?;
            }
            Request::RemoveAudio { index } => m.rebuild_audio(|m| m.remove_audio(index))?,
            Request::Headphones { token } => {
                let entry = token
                    .map(|id| {
                        self.audio_list
                            .iter()
                            .find(|(t, _)| *t == id)
                            .map(|(_, e)| e.clone())
                            .context("Refresh audio sources")
                    })
                    .transpose()?;
                m.rebuild_audio(|m| m.change_output(entry))?;
            }
            Request::Channel { index, settings } => m.change_audio(index, settings)?,
            Request::Start => m.start(false)?,
            Request::Stop => {
                ensure!(m.active() && !m.pending, "No active recording");
                m.stop()?;
                self.holding = None;
            }
            Request::Pause => {
                ensure!(m.available(Control::Pause), "No active recording");
                m.pause()?;
            }
            Request::Snapshot => m.snapshot()?,
            Request::Lab => m.start(true)?,
        }
        if save {
            if let Err(e) = m.persist() {
                m.prefs = old;
                return Err(e);
            }
            if !m.busy() {
                m.status.clear();
                m.detail.clear();
                m.error = false;
            }
        }
        Ok(self.view())
    }
    fn end_learning(&mut self) {
        if self.learning.take().is_some() {
            self.conflict = self
                .keys
                .install(&self.model.prefs.bindings(), || Ok(()))
                .map_err(|e| self.model.fail(e.to_string()))
                .is_err();
        }
    }
    fn tick(&mut self) -> Result<bool> {
        if self
            .learning
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.end_learning();
            return Ok(true);
        }
        let m = &mut self.model;
        let mut changed = false;
        let switching = m.selection.is_some();
        while m.busy() && m.poll()? {
            changed = true;
        }
        if switching && m.selection.is_none() {
            self.size = m.source.as_ref().and_then(|s| s.target.dimensions().ok());
        }
        if !m.active() {
            self.holding = None;
        }
        let events = self.keys.poll();
        // Releasing a momentary recording always wins over a simultaneous
        // invalid command, including while its encoder is still starting.
        for event in &events {
            if let KeyEvent::ReleaseRecord(b) = event {
                if self.holding == Some(*b) {
                    self.holding = None;
                    if m.active() {
                        m.stop()?;
                        changed = true;
                    }
                }
            }
        }
        for event in events {
            let KeyEvent::Fire(b) = event else {
                continue;
            };
            if m.lab || m.pending || m.source.is_none() {
                continue;
            }
            match b.command {
                Command::Record if b.gesture == Gesture::WhileHeld => {
                    if !m.active() && !m.busy() {
                        m.start(false)?;
                        self.holding = Some(b);
                    } else {
                        continue;
                    }
                }
                Command::Record if m.active() && m.available(Control::Primary) => {
                    m.stop()?;
                    self.holding = None;
                }
                Command::Record if !m.busy() => m.start(false)?,
                Command::Pause if m.available(Control::Pause) => m.pause()?,
                Command::Snapshot if m.available(Control::Snapshot) => m.snapshot()?,
                Command::Mark if m.active() && m.started => m.mark()?,
                Command::Clip if m.active() && m.started && m.prefs.replay.is_some() => {
                    m.clip(b.seconds)?
                }
                _ => continue,
            }
            changed = true;
        }
        Ok(changed)
    }
    fn delay(&self) -> Option<Duration> {
        if let Some(deadline) = self.learning {
            return Some(deadline.saturating_duration_since(Instant::now()));
        }
        self.keys
            .delay()
            .map(Duration::from_millis)
            .or_else(|| self.model.busy().then_some(Duration::from_millis(60)))
    }
    fn shutdown(&mut self) {
        if self.model.active() {
            let _ = self.model.stop();
        }
        let start = Instant::now();
        while self.model.busy() && start.elapsed() < Duration::from_secs(60) {
            if self.model.poll().is_err() && !self.model.busy() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

/// Called once on the main application's private control thread. Unsolicited
/// state changes use sequence zero. The webview never receives capture handles.
pub fn serve(
    dir: &Path,
    rx: Receiver<(u64, Value)>,
    library: crate::library::Sender,
    mut answer: impl FnMut(u64, Result<Value, String>) + Send + Clone + 'static,
) {
    let mut preview: Option<std::thread::JoinHandle<()>> = None;
    let mut menu = Menu::new(dir).map_err(|e| format!("{e:#}"));
    if let Ok(menu) = &mut menu {
        menu.model.library = Some(library);
    }
    loop {
        let command = match menu.as_ref().ok().and_then(Menu::delay) {
            Some(delay) => rx.recv_timeout(delay),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match command {
            Err(RecvTimeoutError::Disconnected) => break,
            Ok((seq, request)) => {
                if let (Ok(m), Ok(FrameRequest::Preview { key })) =
                    (&menu, FrameRequest::deserialize(&request))
                {
                    let mut done = answer.clone();
                    let work = m.preview(key).and_then(|(target, crop, cursor)| {
                        ensure!(
                            preview.as_ref().is_none_or(|job| job.is_finished()),
                            "Preview busy"
                        );
                        preview = Some(
                            std::thread::Builder::new()
                                .name("silune-frame".into())
                                .spawn(move || {
                                    let image = crate::snapshot::preview(target, crop, cursor)
                                        .map(|image| json!({"key":key,"image":image}))
                                        .map_err(|e| e.to_string());
                                    done(seq, image);
                                })?,
                        );
                        Ok(())
                    });
                    if let Err(e) = work {
                        answer(seq, Err(e.to_string()));
                    }
                    continue;
                }
                let result = match &mut menu {
                    Ok(menu) => serde_json::from_value(request)
                        .context("Invalid recording request")
                        .and_then(|r| menu.request(r))
                        .map_err(|e| format!("{e:#}")),
                    Err(err) => Err(err.clone()),
                };
                answer(seq, result);
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if let Ok(menu) = &mut menu {
            let changed = menu.tick().unwrap_or_else(|e| {
                menu.model.fail(format!("{e:#}"));
                true
            });
            if changed {
                answer(0, Ok(json!({"recording":menu.view()})));
            }
        }
    }
    if let Ok(m) = &mut menu {
        m.shutdown();
    }
    if let Some(job) = preview {
        let _ = job.join();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_raw_handles_unbound_sources_and_duplicate_starts() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Menu::new(dir.path()).unwrap();
        assert!(
            serde_json::from_value::<Request>(json!({"op":"select","token":1,"handle":123}))
                .is_err()
        );
        assert!(m.request(Request::Select { token: 1 }).is_err());
        assert!(m.request(Request::Sound { sound: Sound::App }).is_err());
        assert!(m.request(Request::Start).is_err());
        assert!(m.request(Request::Snapshot).is_err());
        assert!(m.preview(0).is_err());
        assert!(m.request(Request::Stop).is_err());
        assert!(m.request(Request::Pause).is_err());
        assert!(m
            .request(Request::Folder {
                path: Some(PathBuf::from(".."))
            })
            .is_err());
        assert!(!m.model.busy());
    }
    #[test]
    fn replay_uses_single_menu_and_never_arms_on_restore() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Menu::new(dir.path()).unwrap();
        assert!(m.request(Request::Mark).is_err());
        assert!(m.request(Request::Clip { short: false }).is_err());
        assert!(m
            .request(Request::Replay {
                options: Some(Options {
                    seconds: 14,
                    ..Default::default()
                })
            })
            .is_err());
        let mut o = Options {
            seconds: 1200,
            storage: crate::replay::Storage::Ram,
            also_record: true,
        };
        assert!(m.request(Request::Replay { options: Some(o) }).is_err());
        o.storage = crate::replay::Storage::Ssd;
        m.request(Request::Replay { options: Some(o) }).unwrap();
        let mut restored = Menu::new(dir.path()).unwrap();
        let state = restored.request(Request::Inspect { ru: true }).unwrap();
        assert_eq!(state["replay"]["seconds"], 1200);
        assert_eq!(state["replay"]["also_record"], true);
        assert_eq!(state["active"], false);
        assert_eq!(state["bindings"], json!([]));
        assert_eq!(restored.delay(), None);
        restored.request(Request::Replay { options: None }).unwrap();
        assert!(Menu::new(dir.path()).unwrap().model.prefs.replay.is_none());
    }
    #[test]
    fn assignments_are_durable_and_a_lost_editor_does_not_suspend_shortcuts() {
        let dir = tempfile::tempdir().unwrap();
        let mut menu = Menu::new(dir.path()).unwrap();
        let b = Binding {
            command: Command::Clip,
            key: 5,
            modifiers: 2,
            gesture: Gesture::Hold,
            hold_ms: 650,
            seconds: Some(45),
        };
        let bind = |v| Request::Bindings { bindings: v };
        menu.request(bind(vec![b])).unwrap();
        assert!(menu.request(bind(vec![b, b])).is_err());
        assert_eq!(menu.model.prefs.bindings(), vec![b]);
        let mut restored = Menu::new(dir.path()).unwrap();
        assert_eq!(restored.model.prefs.bindings(), vec![b]);
        restored.request(Request::Learn { enabled: true }).unwrap();
        assert!(restored.keys.delay().is_none());
        assert!(restored.request(Request::Lab).is_err());
        restored.learning = Some(Instant::now());
        assert!(restored.tick().unwrap());
        assert!(restored.keys.delay().is_some());
        restored.request(bind(vec![])).unwrap();
        assert_eq!(restored.delay(), None);
        assert!(Menu::new(dir.path())
            .unwrap()
            .model
            .prefs
            .bindings()
            .is_empty());
    }
    #[test]
    fn preferences_roundtrip_without_transient_source_or_audio_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Menu::new(dir.path()).unwrap();
        m.request(Request::Video {
            video: model::preset(4),
            gpu: None,
        })
        .unwrap();
        m.request(Request::Microphone { enabled: true }).unwrap();
        m.request(Request::Folder {
            path: Some(dir.path().to_owned()),
        })
        .unwrap();
        let mut restored = Menu::new(dir.path()).unwrap();
        let state = restored.request(Request::Inspect { ru: false }).unwrap();
        assert_eq!(state["video"]["height"], 720);
        assert_eq!(state["mic"], false);
        assert_eq!(state["source"], Value::Null);
        assert_eq!(state["active"], false);
        assert_eq!(restored.delay(), None);
        assert!(!dir.path().join("config.json").exists());
    }
}
