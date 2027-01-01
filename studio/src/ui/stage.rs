//! Scene edits stay on the menu's existing media-control thread. Opening a
//! collection or restoring the program list never opens a capture source.
use super::{Menu, Target};
use crate::{
    gpu,
    scenes::{obs, Edit, Id, Input, Media, Player, Program, Store},
    wasapi::catalog::process_image,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Inspect,
    ReadObs {
        revision: u64,
        path: PathBuf,
    },
    ApplyObs {
        revision: u64,
        token: u64,
    },
    Take {
        revision: u64,
        fx: crate::scenes::Transition,
    },
    Change {
        revision: u64,
        edit: Edit,
    },
    Choose {
        revision: u64,
        id: Option<Id>,
        token: u64,
        browser: bool,
    },
    Device {
        revision: u64,
        token: u64,
    },
    Arm {
        revision: u64,
    },
    Clear,
}
struct Bound {
    input: Input,
    label: String,
    instance: Option<u64>,
}
impl Bound {
    fn new(source: Id, label: String, target: Target, browser: bool) -> Result<Self> {
        target.check()?;
        let instance = if let Target::Window { pid, .. } = target {
            let (path, stamp) = process_image(pid)?;
            if browser {
                let exe = Path::new(&path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_lowercase();
                ensure!(
                    matches!(
                        exe.as_str(),
                        "chrome.exe"
                            | "msedge.exe"
                            | "firefox.exe"
                            | "opera.exe"
                            | "brave.exe"
                            | "vivaldi.exe"
                            | "browser.exe"
                            | "librewolf.exe"
                            | "zen.exe"
                    ),
                    "Select an open browser window"
                );
            }
            Some(stamp)
        } else {
            ensure!(!browser, "Select a browser window");
            None
        };
        Ok(Self {
            input: Input { source, target },
            label,
            instance,
        })
    }
    fn verify(&self) -> Result<Input> {
        self.input.target.check()?;
        if let Target::Window { pid, .. } = self.input.target {
            ensure!(
                Some(process_image(pid)?.1) == self.instance,
                "The window has changed"
            );
        }
        Ok(self.input.clone())
    }
}
pub(super) struct Stage {
    dir: PathBuf,
    store: Option<Store>,
    bindings: Vec<Bound>,
    pending: Option<(u64, obs::Import)>,
}
impl super::model::Model {
    pub(super) fn taking(&self) -> bool {
        self.transfer
            .as_ref()
            .is_some_and(|(seq, _)| self.ack == Some(*seq))
    }
}
impl Stage {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            store: None,
            bindings: vec![],
            pending: None,
        }
    }
    pub(super) fn verify_filter(&self, revision: u64) -> Result<()> {
        self.current(revision).map(|_| ())
    }
    fn current(&self, revision: u64) -> Result<&Store> {
        self.store
            .as_ref()
            .filter(|s| s.book().revision == revision)
            .context("Reopen the scene collection")
    }
    fn save(&mut self, revision: u64, edit: Edit) -> Result<()> {
        self.current(revision)?;
        let store = self.store.as_mut().context("Reopen the scene")?;
        store.save(revision, edit)?;
        let active = store.book().active()?;
        self.bindings.retain(|b| {
            active
                .sources
                .iter()
                .any(|s| s.id == b.input.source && matches!(s.media, Media::Input | Media::Browser))
        });
        Ok(())
    }
    fn resolve(&self, revision: u64, id: Id) -> Result<Program> {
        let mut p = self.current(revision)?.book().program_for(id)?;
        for src in &p.sources {
            if matches!(src.media, Media::Input | Media::Browser) {
                let b = self
                    .bindings
                    .iter()
                    .find(|b| b.input.source == src.id)
                    .context("Reconnect the window or display for this layer")?;
                p.bindings.push(b.verify()?);
            }
        }
        ensure!(
            serde_json::to_vec(&p)?.len() <= 384 * 1024,
            "Too many active scene settings"
        );
        Ok(p)
    }
    pub(super) fn scenes(&self) -> Option<&crate::scenes::Collection> {
        self.store.as_ref()?.book().active().ok()
    }
    pub(super) fn live_revision(&self, program: &Program) -> Option<u64> {
        // Reconnecting an existing input can change its binding without a
        // book edit. A thumbnail of that new window is still just a draft.
        program
            .bindings
            .iter()
            .all(|input| self.bindings.iter().any(|b| b.input == *input))
            .then_some(program.revision)
    }
    fn view(&self) -> Result<Value> {
        let book = self.store.as_ref().context("No scene available")?.book();
        let collections = book
            .collections
            .iter()
            .map(|c| json!({"id":c.id,"name":c.name}))
            .collect::<Vec<_>>();
        let bound = self
            .bindings
            .iter()
            .map(|b| json!({"id":b.input.source,"name":b.label}))
            .collect::<Vec<_>>();
        let scene = book.active()?;
        Ok(json!({"revision":book.revision,"collections":collections,"active":scene,"bound":bound}))
    }
}

pub(super) struct Preview {
    show: Program,
    target: Option<Target>,
    crop: Option<crate::convert::Crop>,
    cursor: bool,
}
pub(super) struct Previews {
    items: Vec<(Id, Option<Preview>)>,
    canvas: (u32, u32),
    key: u64,
}
fn preview_size((w, h): (u32, u32), grid: bool) -> (u32, u32, u32) {
    let (max_w, max_h) = if grid { (240., 136.) } else { (640., 360.) };
    let scale = (max_w / f64::from(w)).min(max_h / f64::from(h));
    let pixels = |v| (f64::from(v) * scale).round().max(1.) as u32;
    (pixels(w), pixels(h), 30)
}
pub(super) fn render(items: Previews, revision: u64, page: Option<usize>) -> Result<Value> {
    let _runtime = crate::mf::MediaRuntime::start()?;
    let gpu = gpu::Device::new(
        gpu::adapters()?
            .into_iter()
            .next()
            .context("No graphics adapter")?,
    )?;
    let mut player: Option<Player> = None;
    let mut frames = vec![];
    let grid = page.is_some();
    let Previews { items, canvas, key } = items;
    for (id, input) in items {
        let sample = || -> Result<String> {
            let v = input.context("No visible layers")?;
            if let Some(p) = player.as_mut() {
                p.take(&gpu, &v.show, v.target, v.crop, Default::default(), 0)?;
            } else {
                player = Some(Player::start(
                    &gpu,
                    &v.show,
                    v.target,
                    v.crop,
                    v.cursor,
                    preview_size(canvas, grid),
                )?);
            }
            player
                .as_mut()
                .context("Scene preview unavailable")?
                .preview(&gpu, canvas)
        };
        let res = sample();
        if !grid {
            return Ok(json!({"id":id,"revision":revision,"canvas":canvas,"key":key,"image":res?}));
        }
        let image = match res {
            Ok(frame) => Some(frame),
            Err(_) => {
                player = None;
                None
            }
        };
        frames.push(json!({"id":id,"image":image}));
    }
    Ok(json!({"revision":revision,"canvas":canvas,"key":key,"page":page,"frames":frames}))
}

impl Menu {
    fn can_edit(&self) -> bool {
        let m = &self.model;
        self.learning.is_none()
            && (!m.busy()
                || (m.active() && m.game.is_none() && m.scene.is_some() && m.started && !m.pending))
    }
    pub(super) fn scene_inputs(&self, revision: u64, page: Option<usize>) -> Result<Previews> {
        ensure!(self.can_edit(), "Finish the current operation");
        let active = self.stage.current(revision)?.book().active()?;
        let items = if let Some(page) = page {
            ensure!(
                page < 4 && page * 8 < active.scenes.len(),
                "Unknown preview page"
            );
            active
                .scenes
                .iter()
                .skip(8 * page)
                .take(8)
                .map(|s| (s.id, self.scene_input(revision, s.id).ok()))
                .collect()
        } else {
            vec![(
                active.selected,
                Some(self.scene_input(revision, active.selected)?),
            )]
        };
        let video = if self.model.camera_only {
            crate::virtual_camera::format()
        } else {
            self.model.prefs.video.validate()?
        };
        Ok(Previews {
            items,
            canvas: (video.width, video.height),
            key: self.preview_key,
        })
    }
    fn scene_input(&self, revision: u64, id: Id) -> Result<Preview> {
        let show = self.stage.resolve(revision, id)?;
        let target = if show.requires_capture() {
            let t = self
                .model
                .source
                .as_ref()
                .context("Select a capture source")?
                .target;
            t.check()?;
            Some(t)
        } else {
            None
        };
        Ok(Preview {
            show,
            target,
            crop: self.model.crop,
            cursor: self.model.prefs.cursor,
        })
    }
    pub(super) fn take_named_scene(&mut self, selected: Id) -> Result<()> {
        let store = self
            .stage
            .store
            .as_ref()
            .context("Open the scene collection")?;
        let revision = store.book().revision;
        ensure!(
            store
                .book()
                .active()?
                .scenes
                .iter()
                .any(|s| s.id == selected),
            "This shortcut refers to a different or deleted scene"
        );
        self.transfer_scene(revision, selected, crate::scenes::Transition::default())
    }
    fn transfer_scene(
        &mut self,
        revision: u64,
        selected: Id,
        fx: crate::scenes::Transition,
    ) -> Result<()> {
        ensure!(
            self.can_edit() && self.model.active(),
            "Start scene output first"
        );
        let input = self.scene_input(revision, selected)?;
        let m = &mut self.model;
        ensure!(
            !m.stats.paused && m.ack.is_none() && m.scene.is_some(),
            "No active scene output"
        );
        fx.check()?;
        let show = Box::new(input.show);
        let seq = m.client.as_mut().context("Worker unavailable")?.command(
            crate::worker::Action::Take {
                show: show.clone(),
                main: input.target,
                fx,
            },
        )?;
        m.transfer = Some((seq, show));
        m.ack = Some(seq);
        m.pending = true;
        Ok(())
    }
    pub(super) fn scene_request(&mut self, command: Command) -> Result<Value> {
        let live = self.model.active();
        ensure!(self.can_edit(), "Finish the current operation");
        ensure!(
            !live || !matches!(command, Command::Clear | Command::Arm { .. }),
            "Stop recording before clearing the output"
        );
        let mut changed = false;
        let pending = self.stage.pending.take();
        match command {
            Command::ReadObs { revision, path } => {
                ensure!(
                    !self.model.busy() && self.model.game.is_none(),
                    "Stop recording before importing"
                );
                let (preview, report) = obs::prepare(
                    &path,
                    self.stage.current(revision)?.book(),
                    self.model.prefs.video,
                )?;
                let token = self.live_revision;
                self.stage.pending = Some((token, preview));
                return Ok(
                    json!({"stage":self.stage.view()?,"import":{"token":token,"report":report},"recording":self.view()}),
                );
            }
            Command::ApplyObs { revision, token } => {
                ensure!(
                    !self.model.busy() && self.model.game.is_none(),
                    "Stop recording before importing"
                );
                self.stage.current(revision)?;
                let (_, preview) = pending
                    .filter(|(k, _)| *k == token && k.wrapping_add(1) == self.live_revision)
                    .context("Review the OBS import again")?;
                match preview {
                    obs::Import::Collection(book) => {
                        self.stage
                            .store
                            .as_mut()
                            .context("Reopen the scene collection")?
                            .commit(revision, book)?;
                        self.stage.bindings.clear();
                        changed = true;
                    }
                    obs::Import::Profile(video) => {
                        let m = &mut self.model;
                        if let Some(replay) = &m.prefs.replay {
                            replay.validate(video, super::mixing::layout(&m.sources()?)?.len())?;
                        }
                        let old = std::mem::replace(&mut m.prefs.video, video);
                        if let Err(e) = m.persist() {
                            m.prefs.video = old;
                            return Err(e);
                        }
                    }
                }
            }
            Command::Inspect => {
                let next = Store::open(&self.stage.dir)?;
                if self
                    .stage
                    .store
                    .as_ref()
                    .is_some_and(|s| s.book() != next.book())
                {
                    changed = true;
                    self.stage.bindings.clear();
                }
                self.stage.store = Some(next);
            }
            Command::Change { revision, edit } => {
                ensure!(
                    !matches!(
                        edit,
                        Edit::Add {
                            media: Media::Camera { .. },
                            ..
                        } | Edit::Source {
                            media: Media::Camera { .. },
                            ..
                        } | Edit::Replace {
                            media: Media::Camera { .. } | Media::Input | Media::Browser,
                            ..
                        }
                    ),
                    "Choose the device from the list"
                );
                self.stage.save(revision, edit)?;
                changed = true;
            }
            Command::Choose {
                revision,
                id,
                token,
                browser,
            } => {
                let src = &self
                    .list
                    .iter()
                    .find(|(t, _)| *t == token)
                    .context("Refresh the source list")?
                    .1;
                let bound = Bound::new(id.unwrap_or(0), src.label.clone(), src.target, browser)?;
                let kind = if browser {
                    Media::Browser
                } else {
                    Media::Input
                };
                let id = match id {
                    Some(id) => {
                        ensure!(
                            self.stage
                                .current(revision)?
                                .book()
                                .active()?
                                .sources
                                .iter()
                                .any(|s| s.id == id && s.media == kind),
                            "Source changed"
                        );
                        id
                    }
                    None => {
                        let label = if browser { "Browser" } else { "Input" };
                        self.stage.save(
                            revision,
                            Edit::Add {
                                name: label.into(),
                                media: kind,
                            },
                        )?;
                        self.stage
                            .store
                            .as_ref()
                            .context("Scene missing")?
                            .book()
                            .active()?
                            .sources
                            .last()
                            .context("Missing new source")?
                            .id
                    }
                };
                self.stage.bindings.retain(|b| b.input.source != id);
                self.stage.bindings.push(Bound {
                    input: Input {
                        source: id,
                        ..bound.input
                    },
                    ..bound
                });
                self.list.clear();
                changed = true;
            }
            Command::Device { revision, token } => {
                let (_, device, name) = self
                    .cameras
                    .iter()
                    .find(|(t, _, _)| *t == token)
                    .context("Choose a camera")?;
                self.stage.save(
                    revision,
                    Edit::Add {
                        name: name.chars().take(80).collect(),
                        media: Media::Camera { device: *device },
                    },
                )?;
                self.cameras.clear();
                changed = true;
            }
            Command::Arm { revision } => {
                let selected = self.stage.current(revision)?.book().active()?.selected;
                let input = self.scene_input(revision, selected)?;
                if self
                    .model
                    .prefs
                    .remembered
                    .as_ref()
                    .is_some_and(|s| s.startup)
                {
                    let old = self.model.prefs.clone();
                    self.screen.startup(&mut self.model, false)?;
                    if let Err(e) = self.model.persist() {
                        self.model.prefs = old;
                        return Err(e);
                    }
                }
                self.model.clear_layers();
                self.model.scene = Some(Box::new(input.show));
            }
            Command::Take { revision, fx } => {
                let selected = self.stage.current(revision)?.book().active()?.selected;
                self.transfer_scene(revision, selected, fx)?;
            }
            Command::Clear => {
                self.model.scene = None;
            }
        }
        if changed && !live {
            self.model.scene = None;
        }
        let stage = self.stage.view()?;
        Ok(json!({"stage":stage,"recording":self.view()}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        library::scene_video::{Input, Pictures},
        scenes::{Switch, Transition},
        ui::{model::Model, Request},
        video::{Acceleration, Video},
    };
    use std::time::{Duration, Instant};
    fn run(menu: &mut Menu, command: Command) -> Result<Value> {
        Ok(menu.request(Request::Scenes { command })?["stage"].clone())
    }
    fn change(menu: &mut Menu, edit: Edit) -> Result<Value> {
        let revision = menu.stage.store.as_ref().unwrap().book().revision;
        run(menu, Command::Change { revision, edit })
    }
    fn populated(dir: &Path, count: usize) -> Result<Menu> {
        let mut menu = Menu::new(dir)?;
        run(&mut menu, Command::Inspect)?;
        for i in 0..count {
            let name = format!("Tile {i}");
            if i > 0 {
                change(&mut menu, Edit::Scene { name: name.clone() })?;
            }
            let media = Media::Color {
                rgb: if i % 2 == 0 { 0xff0000 } else { 0x0000ff },
            };
            change(&mut menu, Edit::Add { name, media })?;
        }
        Ok(menu)
    }
    #[test]
    fn preview_uses_output_aspect_and_only_the_active_program_revision() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut menu = populated(dir.path(), 1)?;
        run(&mut menu, Command::Arm { revision: 1 })?;
        let view = menu.view();
        assert_eq!(view["liveRevision"], 1);
        assert_eq!(view["liveId"], menu.stage.scenes().unwrap().selected);
        for (canvas, single, grid) in [
            ((1080, 1080), (360, 360, 30), (136, 136, 30)),
            ((1080, 1920), (203, 360, 30), (77, 136, 30)),
            ((1920, 1080), (640, 360, 30), (240, 135, 30)),
        ] {
            (menu.model.prefs.video.width, menu.model.prefs.video.height) = canvas;
            assert_eq!(
                preview_size(menu.scene_inputs(1, None)?.canvas, false),
                single
            );
            assert_eq!(
                preview_size(menu.scene_inputs(1, Some(0))?.canvas, true),
                grid
            );
        }
        menu.model.prefs.video.height = 1920;
        menu.model.camera_only = true;
        assert_eq!(menu.scene_inputs(1, None)?.canvas, (1280, 720));
        menu.model.transfer = Some((11, menu.model.scene.clone().unwrap()));
        menu.model.ack = Some(11);
        assert!(menu.model.taking());
        menu.model.ack = Some(12);
        assert!(!menu.model.taking());
        Ok(())
    }
    #[test]
    fn delayed_take_keeps_the_program_until_its_own_reply_and_accepts_stop() -> Result<()> {
        use crate::worker::{Event, Message};
        let dir = tempfile::tempdir()?;
        let mut menu = populated(dir.path(), 2)?;
        let outgoing = menu.stage.scenes().unwrap().selected;
        let incoming = menu.stage.scenes().unwrap().scenes[0].id;
        run(&mut menu, Command::Arm { revision: 3 })?;
        let events = menu.model.simulated_capture();
        change(&mut menu, Edit::Select { id: incoming })?;
        let send = |seq, body| {
            events
                .send(Message {
                    version: 1,
                    seq,
                    body,
                })
                .context("Disconnected scene fixture")
        };
        let heartbeat = || Event::State {
            stats: crate::recorder::Stats {
                elapsed_ms: 6000,
                frames: 180,
                ..Default::default()
            },
        };
        menu.take_named_scene(incoming)?;
        send(0, heartbeat())?;
        menu.model.poll()?;
        let view = menu.view();
        assert_eq!(view["liveId"], outgoing);
        assert_eq!(view["liveRevision"], 3);
        assert_eq!(view["taking"], true);
        assert_eq!(view["stats"]["frames"], 180);
        send(
            2,
            Event::Rejected {
                reason: "No first frame".into(),
            },
        )?;
        assert!(menu.model.poll().is_err());
        assert_eq!(menu.view()["liveId"], outgoing);
        assert!(!menu.model.pending);
        menu.take_named_scene(incoming)?;
        send(3, heartbeat())?;
        menu.model.poll()?;
        let view = menu.view();
        assert_eq!(view["liveId"], incoming);
        assert_eq!(view["liveRevision"], 4);
        menu.take_named_scene(outgoing)?;
        let stopped = menu.request(Request::Stop)?;
        assert_eq!(stopped["taking"], false);
        assert_eq!(menu.model.ack, Some(5));
        assert!(menu.request(Request::Stop).is_err());
        send(4, heartbeat())?;
        menu.model.poll()?;
        assert_eq!(menu.view()["liveId"], incoming);
        send(
            5,
            Event::Ended {
                stats: Default::default(),
                warning: None,
            },
        )?;
        menu.model.poll()?;
        assert!(!menu.model.busy());
        Ok(())
    }

    #[test]
    fn obs_preview_is_inert_and_apply_is_versioned_atomic_and_one_shot() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut m = populated(dir.path(), 1)?;
        let book = dir.path().join("scenes-v1.json");
        let before = std::fs::read(&book)?;
        let export = dir.path().join("export.json");
        let test = json!({"name":"New","sources":[{"name":"Title","id":"scene","settings":{"items":[{"name":"Stream"}]}},{"id":"browser_source","name":"Stream","settings":{"url":"https://loop.invalid/secret"}}]});
        std::fs::write(&export, serde_json::to_vec(&test)?)?;
        let preview = |m: &mut Menu, path: &Path, revision: u64| -> Result<u64> {
            let v = m.request(Request::Scenes {
                command: Command::ReadObs {
                    path: path.to_owned(),
                    revision,
                },
            })?;
            ensure!(!v.to_string().contains("secret"));
            v["import"]["token"].as_u64().context("missing preview")
        };
        let token = preview(&mut m, &export, 1)?;
        assert_eq!(before, std::fs::read(&book)?);
        assert!(run(
            &mut m,
            Command::ApplyObs {
                token: token + 1,
                revision: 1
            }
        )
        .is_err());
        assert_eq!(before, std::fs::read(&book)?);
        let token = preview(&mut m, &export, 1)?;
        let mut other = Store::open(dir.path())?;
        other.save(
            1,
            Edit::Scene {
                name: "Edited".into(),
            },
        )?;
        assert!(run(&mut m, Command::ApplyObs { token, revision: 1 }).is_err());
        run(&mut m, Command::Inspect)?;
        let token = preview(&mut m, &export, 2)?;
        std::fs::write(&export, b"changed after review")?;
        let data = run(&mut m, Command::ApplyObs { token, revision: 2 })?;
        assert_eq!(data["active"]["name"], "New");
        assert_eq!(data["revision"], 3);
        assert_eq!(data["collections"].as_array().unwrap().len(), 2);
        assert!(!m.model.busy() && m.model.scene.is_none());
        assert!(run(&mut m, Command::ApplyObs { token, revision: 3 }).is_err());
        assert!(run(&mut m, Command::Arm { revision: 3 }).is_err());
        assert!(!String::from_utf8(std::fs::read(&book)?)?.contains("secret"));
        let ini = dir.path().join("basic.ini");
        std::fs::write(
            &ini,
            b"[Video]\nOutputCX=1280\nOutputCY=720\nFPSCommon=29.97\n[Stream]\nKey=secret",
        )?;
        let token = preview(&mut m, &ini, 3)?;
        let old = m.model.prefs.video;
        assert_eq!(old.width, 1920);
        run(&mut m, Command::ApplyObs { token, revision: 3 })?;
        drop(m);
        let reopened = Model::new(dir.path(), false)?;
        let v = reopened.prefs.video;
        assert_eq!(
            (v.width, v.height, v.fps, v.encoder),
            (1280, 720, 30, old.encoder)
        );
        assert!(
            !String::from_utf8(std::fs::read(dir.path().join("capture-v1.json"))?)?
                .contains("secret")
        );
        Ok(())
    }
    #[test]
    fn inspect_reloads_a_concurrent_save_without_arming_or_reusing_input() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut m = populated(dir.path(), 1)?;
        run(&mut m, Command::Arm { revision: 1 })?;
        assert!(m.model.scene.is_some() && !m.model.busy());
        let mut store = Store::open(&m.stage.dir)?;
        store.save(
            1,
            Edit::Scene {
                name: "Edited elsewhere".into(),
            },
        )?;
        assert!(run(
            &mut m,
            Command::Change {
                revision: 1,
                edit: Edit::Scene {
                    name: "Stale".into()
                }
            }
        )
        .is_err());
        let fresh = run(&mut m, Command::Inspect)?;
        assert_eq!(fresh["revision"], 2);
        assert!(m.model.scene.is_none() && !m.model.busy());
        assert!(m.scene_inputs(1, None).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "D3D11 and native Windows JPEG encoder"]
    fn multiview_renders_eight_previews_without_mutating_the_output() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut m = populated(dir.path(), 9)?;
        let stage = run(&mut m, Command::Arm { revision: 17 })?;
        let active = m.model.scene.clone();
        let data = render(m.scene_inputs(17, Some(0))?, 17, Some(0))?;
        let images = data["frames"].as_array().unwrap();
        assert_eq!(images.len(), 8);
        assert_ne!(images[0]["image"], images[1]["image"]);
        assert_eq!(images[0]["image"], images[2]["image"]);
        for v in images {
            assert!(v["image"]
                .as_str()
                .unwrap()
                .starts_with("data:image/jpeg;base64,"));
        }
        assert_eq!(m.scene_inputs(17, Some(1))?.items.len(), 1);
        assert!(m.scene_inputs(17, Some(2)).is_err());
        assert_eq!(active, m.model.scene);
        assert_eq!(run(&mut m, Command::Inspect)?, stage);
        Ok(())
    }
    fn wait(menu: &mut Menu, done: impl Fn(&Model) -> bool) -> Result<()> {
        let until = Instant::now() + Duration::from_secs(30);
        while !done(&menu.model) {
            ensure!(Instant::now() < until, "Timed out waiting for scene output");
            ensure!(!menu.model.error, "Scene failed: {}", menu.model.detail);
            if !menu.model.poll()? {
                std::thread::sleep(Duration::from_millis(6));
            }
        }
        Ok(())
    }
    #[test]
    #[ignore = "Packaged Windows worker plus synthetic scene shortcuts"]
    fn only_a_running_manual_program_accepts_scene_keys() -> Result<()> {
        use crate::ui::keys::{Binding, Command as K, Event, Gesture};
        let exe = PathBuf::from(
            std::env::var_os("SILUNE_STAGE_FIXTURE").context("Select the media worker")?,
        );
        ensure!(exe.is_file() && exe.is_absolute());
        let dir = tempfile::tempdir()?;
        let mut menu = populated(dir.path(), 2)?;
        menu.model.fixture_worker = Some(exe);
        menu.model.prefs.directory = Some(dir.path().join("recordings"));
        menu.model.prefs.video = Video {
            width: 640,
            height: 360,
            kbps: 3000,
            fps: 30,
            encoder: Acceleration::Software,
        };
        let store = menu.stage.store.as_ref().unwrap();
        let revision = store.book().revision;
        let dest = store.book().active()?.scenes[0].id;
        let draft = store.book().active()?.selected;
        ensure!(draft != dest);
        let b = Binding {
            command: K::Scene,
            scene: Some(dest),
            key: 118,
            modifiers: 2,
            gesture: Gesture::Hold,
            hold_ms: 400,
            seconds: None,
        };
        let event = Event::Fire(b);
        assert!(crate::ui::keys::validate(&[b]).is_ok());
        assert!(crate::ui::keys::validate(&[Binding { scene: None, ..b }]).is_err());
        run(&mut menu, Command::Arm { revision })?;
        assert!(!menu.shortcuts(vec![event])?);
        assert!(!menu.model.active());
        menu.model.start(false)?;
        wait(&mut menu, |m| {
            m.started && !m.pending && m.stats.elapsed_ms > 500
        })?;
        assert!(menu.shortcuts(vec![event])?);
        wait(&mut menu, |m| !m.pending && m.stats.elapsed_ms > 1150)?;
        assert_eq!(menu.model.scene.as_ref().unwrap().root, dest);
        assert_eq!(
            menu.stage.current(revision)?.book().active()?.selected,
            draft
        );
        assert!(menu
            .shortcuts(vec![Event::Fire(Binding {
                scene: Some(u32::MAX),
                ..b
            })])
            .is_err());
        assert_eq!(menu.model.scene.as_ref().unwrap().root, dest);
        menu.request(Request::Stop)?;
        wait(&mut menu, |m| !m.busy())?;
        Ok(())
    }

    fn loopback(menu: &Menu, port: u16, only: bool) -> Request {
        Request::Broadcast {
            key_mode: Default::default(),
            guard: Some(menu.live_guard()),
            only,
            target: Some(crate::live::Destination {
                address: format!("rtmp://127.0.0.1:{port}/live"),
                key: "fixture-private-value".into(),
                passphrase: String::new(),
                latency_ms: 180,
                kbps: Some(1200),
                adaptive: true,
                reconnect: true,
                sound: false,
            }),
        }
    }

    #[test]
    fn only_a_current_manual_selection_can_start_transmission() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut menu = populated(dir.path(), 1)?;
        let stale = loopback(&menu, 1, true);
        run(&mut menu, Command::Arm { revision: 1 })?;
        assert!(menu.request(stale).is_err());
        let again = loopback(&menu, 1, true);
        menu.model.game = Some("Game".into());
        assert!(menu.request(again).is_err());
        menu.model.game = None;
        menu.model.lab = true;
        assert!(menu.request(loopback(&menu, 1, false)).is_err());
        assert!(!menu.model.busy());
        assert!(!menu.view().to_string().contains("fixture-private-value"));
        Ok(())
    }

    #[test]
    #[ignore = "Packaged Windows worker plus a private stalled RTMP receiver"]
    fn stopping_and_pausing_never_restart_sharing_or_store_a_key() -> Result<()> {
        let exe = PathBuf::from(
            std::env::var_os("SILUNE_STAGE_FIXTURE").context("Select the media worker")?,
        );
        ensure!(exe.is_file() && exe.is_absolute());
        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("recordings");
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let mut menu = populated(dir.path(), 1)?;
        menu.model.fixture_worker = Some(exe);
        menu.model.prefs.directory = Some(folder.clone());
        menu.model.prefs.video = Video {
            width: 640,
            height: 360,
            kbps: 3000,
            fps: 30,
            encoder: Acceleration::Software,
        };
        menu.model.sound = crate::ui::model::Sound::Off;
        menu.model.mic = false;
        for only in [true, false] {
            run(&mut menu, Command::Arm { revision: 1 })?;
            menu.request(loopback(&menu, port, only))?;
            wait(&mut menu, |m| {
                m.started && !m.pending && m.stats.elapsed_ms > 650 && m.stats.broadcast.is_some()
            })?;
            assert_eq!(menu.model.uplink, only);
            let mut socket = listener.accept()?.0;
            socket.set_nonblocking(false)?;
            socket.set_read_timeout(Some(Duration::from_secs(3)))?;
            assert!(!menu.view().to_string().contains("fixture-private-value"));
            if only {
                assert!(!folder.exists());
                assert!(menu.request(Request::Pause).is_err());
                menu.request(Request::Broadcast {
                    key_mode: Default::default(),
                    guard: None,
                    target: None,
                    only: false,
                })?;
                wait(&mut menu, |m| !m.busy())?;
                assert!(!folder.exists());
            } else {
                menu.request(Request::Pause)?;
                wait(&mut menu, |m| m.stats.paused && !m.pending)?;
                assert!(menu.model.stats.broadcast.is_none());
                menu.request(Request::Pause)?;
                wait(&mut menu, |m| {
                    !m.stats.paused && !m.pending && m.stats.elapsed_ms > 1600
                })?;
                assert!(menu.model.stats.broadcast.is_none());
                assert!(listener.accept().is_err());
                menu.request(Request::Stop)?;
                wait(&mut menu, |m| !m.busy())?;
                assert!(std::fs::read_dir(&folder)?
                    .flatten()
                    .any(|e| e.path().extension().is_some_and(|ext| ext == "mp4")));
            }
            let mut challenge = Vec::new();
            std::io::Read::read_to_end(&mut socket, &mut challenge)?;
            assert_eq!(challenge.len(), 1537);
            assert!(!String::from_utf8_lossy(&challenge).contains("fixture-private-value"));
            assert!(menu.model.stats.broadcast.is_none() && !menu.model.uplink);
            assert!(!std::fs::read_to_string(dir.path().join("capture-v1.json"))
                .unwrap_or_default()
                .contains("fixture-private-value"));
        }
        Ok(())
    }

    #[test]
    #[ignore = "Packaged Windows media worker. Synthetic colour cards only."]
    fn a_draft_never_enters_the_file_until_take_and_pause_retains_the_program() -> Result<()> {
        let exe = PathBuf::from(
            std::env::var_os("SILUNE_STAGE_FIXTURE").context("Select the media worker")?,
        );
        ensure!(exe.is_file() && exe.is_absolute());
        let dir = tempfile::tempdir()?;
        let mut m = populated(dir.path(), 1)?;
        m.model.fixture_worker = Some(exe);
        m.model.prefs.directory = Some(dir.path().join("recordings"));
        m.model.prefs.video = Video {
            width: 640,
            height: 360,
            kbps: 3000,
            fps: 30,
            encoder: Acceleration::Software,
        };
        m.model.sound = crate::ui::model::Sound::Off;
        m.model.mic = false;
        run(&mut m, Command::Arm { revision: 1 })?;
        let live = m.model.scene.clone();
        m.model.start(false)?;
        wait(&mut m, |m| {
            m.started && !m.pending && m.stats.elapsed_ms >= 500
        })?;
        crate::filter::check_crash(m.model.fixture_worker.as_deref().unwrap())?;
        let running = m.model.stats.frames;
        wait(&mut m, |m| m.stats.frames > running + 3)?;
        let doc = run(&mut m, Command::Inspect)?;
        let source = doc["active"]["sources"][0]["id"].as_u64().unwrap() as Id;
        change(
            &mut m,
            Edit::Replace {
                id: source,
                name: "Blue".into(),
                media: Media::Color { rgb: 0x0000ff },
            },
        )?;
        assert_eq!(m.model.scene, live);
        assert!(run(&mut m, Command::Clear).is_err());
        let preview = render(m.scene_inputs(2, None)?, 2, None)?;
        assert!(preview["image"].is_string());
        assert_eq!(m.model.scene, live);
        wait(&mut m, |m| m.stats.elapsed_ms >= 1550)?;
        let before = m.model.stats.elapsed_ms;
        run(
            &mut m,
            Command::Take {
                revision: 2,
                fx: Transition {
                    kind: Switch::Fade,
                    ms: 350,
                    ..Default::default()
                },
            },
        )?;
        assert_eq!(m.model.scene, live);
        wait(&mut m, |m| !m.pending && m.stats.elapsed_ms >= before + 950)?;
        assert_ne!(m.model.scene, live);
        m.model.pause()?;
        wait(&mut m, |m| !m.pending && m.stats.paused)?;
        let paused = m.model.stats.elapsed_ms;
        m.model.pause()?;
        wait(&mut m, |m| {
            !m.pending && !m.stats.paused && m.stats.elapsed_ms >= paused + 900
        })?;
        m.model.stop()?;
        wait(&mut m, |m| !m.busy())?;
        let path = m.model.folder().join(&m.model.detail);
        assert!(path.is_file());
        let _runtime = crate::mf::MediaRuntime::start()?;
        let input = Input::file(std::fs::File::open(&path)?)?;
        let mut movie = Pictures::open(&input, 0, 320)?;
        for (ms, red) in [(300, true), (before - 150, true), (paused + 500, false)] {
            let picture = movie.at(ms * 10000)?;
            let p = &picture.bgra[0..4];
            assert!(
                if red {
                    p[2] > 210 && p[0] < 35
                } else {
                    p[2] < 35 && p[0] > 210
                },
                "{ms} ms: {p:?}"
            );
        }
        eprintln!(
            "Verified {} frames, {} missed, take after {before} ms, pause at {paused} ms",
            m.model.stats.frames, m.model.stats.missed
        );
        if std::env::var_os("SILUNE_KEEP_FIXTURE_OUTPUT").is_some() {
            eprintln!("Stage QA {}", dir.keep().display());
        }
        Ok(())
    }
}
