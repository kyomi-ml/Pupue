use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
pub(crate) mod obs;
pub type Id = u32;
pub const UNIT: i32 = 10000;
pub const DEPTH: usize = 8;
const MAX_DRAWS: usize = 96;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Book {
    version: u32,
    pub revision: u64,
    next: Id,
    pub selected: Id,
    pub collections: Vec<Collection>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    pub id: Id,
    pub name: String,
    pub selected: Id,
    pub scenes: Vec<Scene>,
    pub sources: Vec<Source>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub id: Id,
    pub name: String,
    pub layers: Vec<Layer>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub id: Id,
    pub item: Item,
    pub pose: Pose,
    pub group: Option<Id>,
    pub locked: bool,
    pub hidden: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Item {
    Source { id: Id },
    Scene { id: Id },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    Contain,
    Cover,
    Stretch,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Pose {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub angle: i32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub opacity: u8,
    pub fit: Fit,
    #[serde(skip_serializing_if = "super::Effects::empty")]
    pub effects: super::Effects,
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: UNIT,
            height: UNIT,
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
            angle: 0,
            flip_x: false,
            flip_y: false,
            opacity: 100,
            fit: Fit::Contain,
            effects: Default::default(),
        }
    }
}
impl Pose {
    fn check(&self) -> Result<()> {
        ensure!(
            (-40000..=40000).contains(&self.x)
                && (-40000..=40000).contains(&self.y)
                && (10..=40000).contains(&self.width)
                && (10..=40000).contains(&self.height),
            "Invalid layer bounds"
        );
        ensure!(
            [self.left, self.right, self.top, self.bottom]
                .iter()
                .all(|v| (0..UNIT).contains(v))
                && self.left + self.right < UNIT
                && self.bottom + self.top < UNIT,
            "Empty crop"
        );
        ensure!(
            self.opacity <= 100 && (-360..=360).contains(&self.angle),
            "Invalid opacity or rotation"
        );
        self.effects.validate()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub id: Id,
    pub name: String,
    pub media: Media,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Media {
    /// Follows the source chosen in the recording menu and its crop.
    Capture,
    /// Explicit second window or monitor. Runtime binding is never persisted.
    Input,
    Browser,
    Camera {
        device: crate::camera::Id,
    },
    Color {
        rgb: u32,
    },
    Text {
        text: String,
        rgb: u32,
        size: u16,
    },
    Image {
        path: PathBuf,
    },
    Slideshow {
        paths: Vec<PathBuf>,
        seconds: u32,
    },
    Video {
        path: PathBuf,
        repeat: bool,
    },
}
fn name(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty()
            && value.chars().count() <= 80
            && !value.chars().any(char::is_control),
        "Invalid label"
    );
    Ok(())
}
pub(crate) fn local_file(path: &Path) -> Result<String> {
    use std::path::{Component, Prefix};
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    ensure!(
        path.is_absolute()
            && matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
            && path.as_os_str().len() <= 1024
            && path.components().all(|c| match c {
                Component::ParentDir => false,
                Component::Normal(n) => !n.to_string_lossy().contains(':'),
                _ => true,
            }),
        "Select a file on a local drive"
    );
    Ok(ext)
}
pub(crate) fn file_path(path: &Path, video: bool) -> Result<()> {
    let ext = local_file(path)?;
    ensure!(
        if video {
            ext == "mp4"
        } else {
            matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp"
            )
        },
        "Unsupported scene file"
    );
    Ok(())
}
impl Media {
    fn check(&self) -> Result<()> {
        match self {
            Self::Color { rgb } => ensure!(*rgb <= 0xffffff, "Invalid color"),
            Self::Text { text, rgb, size } => ensure!(
                *rgb <= 0xffffff
                    && (10..=320).contains(size)
                    && !text.trim().is_empty()
                    && text.chars().count() <= 500
                    && text.lines().count() <= 10
                    && !text
                        .chars()
                        .any(|c| c.is_control() && !matches!(c, '\n' | '\r')),
                "Invalid title"
            ),
            Self::Image { path } => file_path(path, false)?,
            Self::Video { path, .. } => file_path(path, true)?,
            Self::Slideshow { paths, seconds } => {
                ensure!(
                    (1..=64).contains(&paths.len()) && (1..=3600).contains(seconds),
                    "Invalid slideshow"
                );
                for p in paths {
                    file_path(p, false)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Collection { name: String },
    Open { id: Id },
    DeleteCollection { id: Id },
    Scene { name: String },
    Duplicate { name: String },
    Select { id: Id },
    RemoveScene { id: Id },
    Rename { id: Id, name: String },
    Source { name: String, media: Media },
    Add { name: String, media: Media },
    Replace { id: Id, name: String, media: Media },
    RemoveSource { id: Id },
    Place { item: Item },
    RemoveLayer { id: Id },
    Lock { id: Id },
    Visibility { id: Id },
    Order { id: Id, up: bool },
    Transform { id: Id, pose: Pose },
    Group { ids: Vec<Id> },
    Ungroup { id: Id },
    Nudge { id: Id, dx: i32, dy: i32 },
}
impl Default for Book {
    fn default() -> Self {
        Self {
            version: 1,
            revision: 0,
            next: 3,
            selected: 1,
            collections: vec![Collection {
                id: 1,
                name: "Silune".into(),
                selected: 2,
                scenes: vec![Scene {
                    id: 2,
                    name: "01".into(),
                    layers: vec![],
                }],
                sources: vec![],
            }],
        }
    }
}
fn issue(next: &mut Id) -> Result<Id> {
    let id = *next;
    *next = next.checked_add(1).context("Scene identifiers exhausted")?;
    Ok(id)
}
fn selected(c: &mut Collection) -> Result<&mut Scene> {
    c.scenes
        .iter_mut()
        .find(|s| s.id == c.selected)
        .context("Select a scene")
}
impl Book {
    pub fn active(&self) -> Result<&Collection> {
        self.collections
            .iter()
            .find(|x| x.id == self.selected)
            .context("Select a collection")
    }
    pub fn scene(&self) -> Result<&Scene> {
        let c = self.active()?;
        c.scenes
            .iter()
            .find(|x| x.id == c.selected)
            .context("Select a scene")
    }
    pub fn change(&mut self, edit: Edit) -> Result<()> {
        let mut next = self.clone();
        next.apply(edit)?;
        next.revision = next
            .revision
            .checked_add(1)
            .context("Too many scene edits")?;
        next.validate()?;
        *self = next;
        Ok(())
    }

    fn apply(&mut self, edit: Edit) -> Result<()> {
        let c = self
            .collections
            .iter_mut()
            .find(|c| c.id == self.selected)
            .context("No active collection")?;
        let next = &mut self.next;
        use Edit::*;
        match edit {
            Collection { name } => {
                let id = issue(next)?;
                let sid = issue(next)?;
                self.selected = id;
                self.collections.push(self::Collection {
                    id,
                    name,
                    selected: sid,
                    scenes: vec![self::Scene {
                        id: sid,
                        name: "01".into(),
                        layers: vec![],
                    }],
                    sources: vec![],
                });
            }
            Open { id } => self.selected = id,
            DeleteCollection { id } => {
                ensure!(self.collections.len() > 1, "Keep one collection");
                let index = self
                    .collections
                    .iter()
                    .position(|c| c.id == id)
                    .context("Unknown collection")?;
                self.collections.remove(index);
                if self.selected == id {
                    self.selected = self.collections[0].id;
                }
            }
            Scene { name } => {
                let id = issue(next)?;
                c.scenes.push(self::Scene {
                    id,
                    name,
                    layers: vec![],
                });
                c.selected = id;
            }
            Duplicate { name } => {
                let mut s = selected(c)?.clone();
                s.name = name;
                s.id = issue(next)?;
                let mut groups = BTreeMap::new();
                for l in &mut s.layers {
                    l.id = issue(next)?;
                    if let Some(g) = l.group {
                        if let std::collections::btree_map::Entry::Vacant(e) = groups.entry(g) {
                            e.insert(issue(next)?);
                        }
                        l.group = Some(groups[&g]);
                    }
                }
                c.selected = s.id;
                c.scenes.push(s);
            }
            Select { id } => c.selected = id,
            RemoveScene { id } => {
                ensure!(c.scenes.len() > 1, "Keep one scene");
                let index = c
                    .scenes
                    .iter()
                    .position(|s| s.id == id)
                    .context("Unknown scene")?;
                ensure!(
                    !c.scenes[index].layers.iter().any(|l| l.locked),
                    "Unlock the layers first"
                );
                c.scenes.remove(index);
                if c.selected == id {
                    c.selected = c.scenes[0].id;
                }
            }
            Rename { id, name } => {
                if id == c.id {
                    c.name = name;
                } else if let Some(s) = c.scenes.iter_mut().find(|s| s.id == id) {
                    s.name = name;
                } else {
                    c.sources
                        .iter_mut()
                        .find(|x| x.id == id)
                        .context("Unknown item")?
                        .name = name;
                }
            }
            Source { name, media } => {
                c.sources.push(self::Source {
                    id: issue(next)?,
                    name,
                    media,
                });
            }
            Add { name, media } => {
                let id = *next;
                self.apply(Edit::Source { name, media })?;
                self.apply(Edit::Place {
                    item: Item::Source { id },
                })?;
            }
            Replace { id, name, media } => {
                ensure!(
                    !c.scenes
                        .iter()
                        .flat_map(|s| &s.layers)
                        .any(|l| l.locked && l.item == Item::Source { id }),
                    "A layer is locked"
                );
                *c.sources
                    .iter_mut()
                    .find(|s| s.id == id)
                    .context("Unknown source")? = self::Source { id, name, media };
            }
            RemoveSource { id } => {
                let i = c
                    .sources
                    .iter()
                    .position(|s| s.id == id)
                    .context("Unknown source")?;
                c.sources.remove(i);
            }
            Place { item } => {
                let mut pose = Pose::default();
                if let Item::Source { id } = item {
                    let media = &c
                        .sources
                        .iter()
                        .find(|x| x.id == id)
                        .context("Unknown source")?
                        .media;
                    match media {
                        Media::Color { .. } => pose.fit = Fit::Stretch,
                        Media::Camera { .. } => {
                            pose.x = 7100;
                            pose.y = 6800;
                            pose.width = 2700;
                            pose.height = 3000;
                        }
                        Media::Text { .. } => {
                            pose.y = 6900;
                            pose.height = 2600;
                        }
                        _ => {}
                    }
                }
                selected(c)?.layers.push(Layer {
                    id: issue(next)?,
                    item,
                    pose,
                    group: None,
                    hidden: false,
                    locked: false,
                });
            }
            Group { ids } => {
                let s = selected(c)?;
                let mut count = 0;
                let group = issue(next)?;
                for layer in &mut s.layers {
                    if ids.contains(&layer.id) {
                        ensure!(
                            layer.group.is_none() && !layer.locked,
                            "Layer already grouped or locked"
                        );
                        layer.group = Some(group);
                        count += 1;
                    }
                }
                ensure!(count == ids.len() && count >= 2, "Select distinct layers");
            }
            other => selected(c)?.edit(other)?,
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1 && (1..=16).contains(&self.collections.len()),
            "Unsupported scene collection"
        );
        self.active()?;
        let mut ids = BTreeSet::new();
        let mut unique = |id: Id| -> Result<()> {
            ensure!(
                id > 0 && id < self.next && ids.insert(id),
                "Duplicate scene identifier"
            );
            Ok(())
        };
        for c in &self.collections {
            unique(c.id)?;
            name(&c.name)?;
            ensure!(
                (1..=32).contains(&c.scenes.len()) && c.sources.len() <= 96,
                "Too many scenes or sources"
            );
            ensure!(
                c.scenes.iter().any(|s| s.id == c.selected),
                "Unknown active scene"
            );
            for x in &c.sources {
                unique(x.id)?;
                name(&x.name)?;
                x.media.check()?;
            }
            for s in &c.scenes {
                unique(s.id)?;
                name(&s.name)?;
                ensure!(s.layers.len() <= 64, "Too many layers");
                let mut groups = BTreeMap::new();
                for l in &s.layers {
                    unique(l.id)?;
                    l.pose.check()?;
                    if let Some(g) = l.group {
                        let n = groups.entry(g).or_insert((0, l.locked));
                        ensure!(n.1 == l.locked, "Inconsistent group lock");
                        n.0 += 1;
                    }
                }
                for (id, (n, _)) in groups {
                    unique(id)?;
                    ensure!(n >= 2, "Empty group");
                }
                // Hidden edges are part of the graph and can introduce cycles too.
                c.flatten(s.id, true)?;
            }
        }
        Ok(())
    }
    pub fn program(&self) -> Result<Program> {
        self.program_for(self.active()?.selected)
    }
    pub fn program_for(&self, root: Id) -> Result<Program> {
        self.validate()?;
        let c = self.active()?;
        let plan = c.flatten(root, false)?;
        ensure!(!plan.draws.is_empty(), "No visible layers");
        let p = Program {
            root,
            revision: self.revision,
            sources: c
                .sources
                .iter()
                .filter(|x| plan.draws.iter().any(|d| d.source == x.id))
                .cloned()
                .collect(),
            scenes: c
                .scenes
                .iter()
                .filter(|s| plan.seen.contains(&s.id))
                .cloned()
                .map(|mut s| {
                    s.layers.retain(|l| !l.hidden && l.pose.opacity > 0);
                    s
                })
                .collect(),
            bindings: vec![],
        };
        p.inputs()?;
        Ok(p)
    }
}
impl Scene {
    fn edit(&mut self, change: Edit) -> Result<()> {
        use Edit::*;
        let id = match change {
            RemoveLayer { id }
            | Lock { id }
            | Visibility { id }
            | Order { id, .. }
            | Transform { id, .. }
            | Ungroup { id }
            | Nudge { id, .. } => id,
            _ => bail!("Not a layer action"),
        };
        let idx = self
            .layers
            .iter()
            .position(|l| l.id == id)
            .context("Unknown layer")?;
        let layer = &self.layers[idx];
        let group = layer.group;
        let locked = layer.locked;
        let hidden = layer.hidden;
        let member = |l: &Layer| l.id == id || (group.is_some() && l.group == group);
        ensure!(
            matches!(change, Lock { .. }) || !locked,
            "Unlock the layer first"
        );
        match change {
            RemoveLayer { .. } => self.layers.retain(|l| !member(l)),
            Transform { pose, .. } => self.layers[idx].pose = pose,
            Order { up, .. } => {
                let mut block = vec![];
                let mut others = vec![];
                let mut start = None;
                let mut end = 0;
                for l in self.layers.drain(..) {
                    if member(&l) {
                        start.get_or_insert(others.len());
                        end = others.len();
                        block.push(l);
                    } else {
                        others.push(l);
                    }
                }
                let index = if up {
                    (end + 1).min(others.len())
                } else {
                    start.unwrap_or_default().saturating_sub(1)
                };
                others.splice(index..index, block);
                self.layers = others;
            }
            _ => {
                for l in self.layers.iter_mut().filter(|l| member(l)) {
                    match change {
                        Lock { .. } => l.locked = !locked,
                        Visibility { .. } => l.hidden = !hidden,
                        Ungroup { .. } => l.group = None,
                        Nudge { dx, dy, .. } => {
                            l.pose.x = l.pose.x.saturating_add(dx);
                            l.pose.y = l.pose.y.saturating_add(dy);
                        }
                        _ => bail!("Invalid layer action"),
                    }
                }
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub struct Draw {
    pub source: Id,
    pub chain: Vec<Pose>,
}
#[derive(Default)]
struct Plan {
    draws: Vec<Draw>,
    seen: BTreeSet<Id>,
    visits: usize,
}
impl Collection {
    fn flatten(&self, root: Id, all: bool) -> Result<Plan> {
        let mut plan = Plan::default();
        plan.walk(self, root, all, &mut vec![], &mut vec![])?;
        Ok(plan)
    }
}
impl Plan {
    fn walk(
        &mut self,
        c: &Collection,
        key: Id,
        all: bool,
        parents: &mut Vec<Id>,
        chain: &mut Vec<Pose>,
    ) -> Result<()> {
        ensure!(!parents.contains(&key), "Circular scene link");
        ensure!(parents.len() < DEPTH, "Scene nesting limit reached");
        let scene = c
            .scenes
            .iter()
            .find(|s| s.id == key)
            .context("Unknown nested scene")?;
        self.seen.insert(key);
        parents.push(key);
        for l in &scene.layers {
            self.visits += 1;
            ensure!(self.visits <= 256, "Too many nested layers");
            if !all && (l.hidden || l.pose.opacity == 0) {
                continue;
            }
            l.pose.check()?;
            ensure!(
                !matches!(l.item, Item::Scene { .. })
                    || (l.pose.effects.matte.is_none()
                        && l.pose.effects.lut.is_none()
                        && l.pose.effects.grade.is_none()),
                "Attach picture masks and LUTs directly to a source"
            );
            chain.push(l.pose.clone());
            match l.item {
                Item::Source { id } => {
                    ensure!(c.sources.iter().any(|s| s.id == id), "Unknown media source");
                    ensure!(self.draws.len() < MAX_DRAWS, "Too many visible layers");
                    self.draws.push(Draw {
                        source: id,
                        chain: chain.clone(),
                    });
                }
                Item::Scene { id } => self.walk(c, id, all, parents, chain)?,
            }
            chain.pop();
        }
        parents.pop();
        Ok(())
    }
}

/// Session-only bindings. Persisted collections contain no window identifiers.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub source: Id,
    pub target: crate::capture::Target,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub root: Id,
    /// UI provenance follows the armed program through a successful Take.
    /// Workers consume the resolved layers, never the editable book.
    #[serde(skip)]
    pub revision: u64,
    pub scenes: Vec<Scene>,
    pub sources: Vec<Source>,
    pub bindings: Vec<Input>,
}
impl Program {
    pub fn draws(&self) -> Result<Vec<Draw>> {
        ensure!(
            self.scenes.len() <= 32 && self.sources.len() <= 96,
            "Scene too large"
        );
        let c = Collection {
            id: 0,
            name: String::new(),
            selected: self.root,
            scenes: self.scenes.clone(),
            sources: self.sources.clone(),
        };
        let mut keys = BTreeSet::new();
        for src in &self.sources {
            ensure!(keys.insert(src.id), "Duplicate media source");
            src.media.check()?;
        }
        for scene in &self.scenes {
            ensure!(keys.insert(scene.id), "Duplicate scene");
        }
        let plan = c.flatten(self.root, false)?;
        ensure!(
            !plan.draws.is_empty()
                && self
                    .sources
                    .iter()
                    .all(|s| plan.draws.iter().any(|d| d.source == s.id)),
            "No visible layer for a source"
        );
        Ok(plan.draws)
    }
    pub fn requires_capture(&self) -> bool {
        self.sources
            .iter()
            .any(|x| matches!(x.media, Media::Capture))
    }
    pub fn inputs(&self) -> Result<(usize, usize)> {
        let mut cams = BTreeSet::new();
        let mut capture = 0;
        let mut files = 0;
        let mut videos = 0;
        for entry in &self.sources {
            match &entry.media {
                Media::Input | Media::Browser => capture += 1,
                Media::Camera { device } => {
                    cams.insert(device);
                }
                Media::Capture | Media::Color { .. } => {}
                Media::Video { .. } => videos += 1,
                _ => files += 1,
            }
        }
        capture += usize::from(self.requires_capture());
        ensure!(
            capture <= 4 && cams.len() <= 2 && files <= 24 && videos <= 2,
            "Too many active scene inputs"
        );
        Ok((capture, cams.len()))
    }
}
