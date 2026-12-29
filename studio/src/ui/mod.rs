//! Recording controls for the main Silune menu. Own the worker and optional
//! thread hotkeys here so switching pages never restarts capture.
mod keys;
mod model;
use crate::{
    capture::{self, Source, Target},
    convert::Crop,
    video::Video,
};
use anyhow::{ensure, Context, Result};
use keys::{Keys, Set};
use model::{Control, Model, Sound};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};
use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Inspect { ru: bool },
    Sources,
    Select { token: u64 },
    Crop { region: Option<Crop> },
    Video { video: Video },
    Cursor { enabled: bool },
    Folder { path: Option<PathBuf> },
    Shortcuts { set: Set },
    Sound { sound: Sound },
    Microphone { enabled: bool },
    Start,
    Pause,
    Stop,
    Snapshot,
    Lab,
}

struct Menu {
    model: Model,
    keys: Keys,
    list: Vec<(u64, Source)>,
    counter: u64,
    revision: u64,
    size: Option<(u32, u32)>,
}
impl Menu {
    fn new(dir: &Path) -> Result<Self> {
        let mut model = Model::new(dir, true)?;
        let mut keys = Keys::new();
        if let Err(e) = keys.set(model.prefs.shortcuts) {
            model.prefs.shortcuts = Set::Off;
            model.fail(e.to_string());
        }
        Ok(Self {
            model,
            keys,
            list: vec![],
            counter: 0,
            revision: 0,
            size: None,
        })
    }
    fn view(&mut self) -> Value {
        self.revision += 1;
        let m = &self.model;
        let source = m.source.as_ref().map(|s| {
            json!({
                "label":s.label,"window":matches!(s.target,Target::Window{..}),
                "duplicate":matches!(s.target,Target::Duplicate{..}),
                "size":self.size,"crop":m.crop
            })
        });
        json!({"revision":self.revision,"source":source,
            "folder":m.folder(),"defaultFolder":m.prefs.directory.is_none(),
            "sound":m.sound,"mic":m.mic,"video":m.prefs.video,"cursor":m.prefs.cursor,
            "shortcuts":m.prefs.shortcuts,"tracks":m.sources().unwrap_or_default().into_iter().map(|s|s.strip.name).collect::<Vec<_>>(),
            "status":m.status,"detail":m.detail,"note":m.note,"stats":m.stats,"error":m.error,
            "active":m.active(),"lab":m.lab,"started":m.started,"pending":m.pending,
            "photo":m.photo.is_some(),"canSnapshot":m.available(Control::Snapshot)})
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
                        | Request::Shortcuts { .. }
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
            Request::Video { video } => {
                m.prefs.video = video.validate()?;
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
            Request::Shortcuts { set } => {
                self.keys.set(set)?;
                m.prefs.shortcuts = set;
                save = true;
            }
            Request::Sound { sound } => {
                ensure!(
                    m.app_pid().is_some() || !matches!(sound, Sound::App | Sound::Split),
                    "Select a window first"
                );
                m.sound = sound;
            }
            Request::Microphone { enabled } => m.mic = enabled,
            Request::Start => m.start(false)?,
            Request::Stop => {
                ensure!(m.active() && !m.pending, "No active recording");
                m.stop()?;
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
                self.keys.set(m.prefs.shortcuts)?;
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
    fn tick(&mut self) -> Result<bool> {
        let m = &mut self.model;
        let mut changed = false;
        let switching = m.selection.is_some();
        while m.busy() && m.poll()? {
            changed = true;
        }
        if switching && m.selection.is_none() {
            self.size = m.source.as_ref().and_then(|s| s.target.dimensions().ok());
        }
        if m.prefs.shortcuts != Set::Off {
            let mut msg = MSG::default();
            // SAFETY: this dedicated thread owns these key registrations. No
            // hooks or global input history. The queue contains key IDs only.
            while unsafe { PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool() }
            {
                let Some(c) = self.keys.action(msg.wParam.0) else {
                    continue;
                };
                if !m.available(c) || m.source.is_none() {
                    continue;
                }
                match c {
                    Control::Primary if m.active() => m.stop()?,
                    Control::Primary => m.start(false)?,
                    Control::Pause => m.pause()?,
                    Control::Snapshot => m.snapshot()?,
                }
                changed = true;
            }
        }
        Ok(changed)
    }
    fn delay(&self) -> Option<Duration> {
        if self.model.prefs.shortcuts != Set::Off {
            Some(Duration::from_millis(25))
        } else if self.model.busy() {
            Some(Duration::from_millis(60))
        } else {
            None
        }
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
    mut answer: impl FnMut(u64, Result<Value, String>),
) {
    let mut menu = Menu::new(dir).map_err(|e| format!("{e:#}"));
    loop {
        let command = match menu.as_ref().ok().and_then(Menu::delay) {
            Some(delay) => rx.recv_timeout(delay),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match command {
            Err(RecvTimeoutError::Disconnected) => break,
            Ok((seq, request)) => {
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
    fn preferences_roundtrip_without_transient_source_or_audio_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Menu::new(dir.path()).unwrap();
        m.request(Request::Video {
            video: model::preset(4),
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
