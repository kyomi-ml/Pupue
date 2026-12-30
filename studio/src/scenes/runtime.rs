use super::{
    assets::{self, still, Animation, Loader},
    effects::{Bank, Decoded},
    paint::{read, Image, Painter},
    Media, Pose, Program,
};
use crate::{
    camera::Camera, capture::Target, convert::Crop, gpu::Device, input::Frames,
    library::scene_video::Picture,
};
use anyhow::{ensure, Context, Result};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

#[derive(Clone, PartialEq, Eq)]
enum Key {
    Capture(Target, Option<Crop>),
    Local(Media),
}
impl Key {
    fn prepare(&self, gpu: &Device, cursor: bool, fps: u32, loader: &mut Loader) -> Result<Track> {
        let (feed, image) = match self {
            Key::Capture(target, region) => {
                target.check()?;
                let frames = Frames::start(gpu, *target, cursor, fps)?;
                (Feed::Capture(Box::new(frames), *region, None), None)
            }
            Key::Local(Media::Camera { device }) => {
                (Feed::Camera(Box::new(Camera::scene(*device)?)), None)
            }
            Key::Local(m @ (Media::Slideshow { .. } | Media::Video { .. })) => (
                Feed::Animation(
                    Animation::spawn(m.clone())?,
                    matches!(m, Media::Video { .. }),
                ),
                None,
            ),
            Key::Local(m @ Media::Color { .. }) => {
                (Feed::Still, Some(filled(gpu, &still(m)?, false)?))
            }
            Key::Local(m) => {
                let media = m.clone();
                (Feed::Loading(loader.submit(move || still(&media))?), None)
            }
        };
        Ok(Track {
            feed,
            image,
            updates: 0,
        })
    }
}
enum Feed {
    Capture(Box<Frames>, Option<Crop>, Option<Instant>),
    Camera(Box<Camera>),
    Loading(Receiver<Result<Picture>>),
    Still,
    Animation(Animation, bool),
    Lost,
}
struct Track {
    feed: Feed,
    image: Option<Image>,
    updates: u64,
}
fn filled(gpu: &Device, frame: &Picture, opaque: bool) -> Result<Image> {
    let out = Image::new(gpu, (frame.w as u32, frame.h as u32), None, opaque)?;
    out.upload(gpu, &frame.bgra)?;
    Ok(out)
}
impl Track {
    fn update(&mut self, gpu: &Device, ms: u64) -> Result<()> {
        match &mut self.feed {
            Feed::Capture(input, region, missing) => {
                let Some((size, frame)) = input.poll(gpu)? else {
                    self.image = None;
                    ensure!(
                        missing.get_or_insert_with(Instant::now).elapsed() < Duration::from_secs(3),
                        "The selected source stopped delivering video"
                    );
                    return Ok(());
                };
                *missing = None;
                let tick = input.received();
                if self.image.as_ref().is_none_or(|t| t.size() != size) {
                    self.image = Some(Image::new(gpu, size, *region, true)?);
                } else if self.updates == tick {
                    return Ok(());
                }
                let out = self.image.as_ref().context("No input texture")?;
                // SAFETY: both textures are one-slice, one-level BGRA surfaces of
                // the same device and dimensions. Copy before releasing WGC's frame.
                unsafe {
                    gpu.context.CopyResource(&out.texture, &frame);
                }
                self.updates = tick;
            }
            Feed::Camera(cam) => {
                if cam.update()? {
                    let (w, h) = crate::camera::SCENE_SIZE;
                    if self.image.is_none() {
                        self.image = Some(Image::new(gpu, (w as u32, h as u32), None, true)?);
                    }
                    self.image
                        .as_ref()
                        .context("Missing camera texture")?
                        .upload(gpu, &cam.pixels)?;
                    self.updates += 1;
                }
            }
            Feed::Loading(reader) => {
                if let Some(frame) = assets::poll(reader)? {
                    self.image = Some(filled(gpu, &frame, false)?);
                    self.feed = Feed::Still;
                }
            }
            Feed::Animation(anim, opaque) => {
                let ready = if self.image.is_none() {
                    anim.first()?
                } else {
                    anim.poll(ms)?
                };
                if let Some(frame) = ready {
                    let size = (frame.w as u32, frame.h as u32);
                    match self.image.as_ref().filter(|x| x.size() == size) {
                        Some(out) => out.upload(gpu, &frame.bgra)?,
                        None => self.image = Some(filled(gpu, &frame, *opaque)?),
                    }
                    self.updates += 1;
                }
            }
            Feed::Still | Feed::Lost => {}
        }
        Ok(())
    }
}

use super::{transition, Switch, Transition};
#[derive(Default)]
struct Shot {
    layers: Vec<(usize, Vec<Pose>)>,
    filters: Bank,
}
struct Slot {
    key: Key,
    track: Track,
    since: u64,
}
#[derive(Clone, Copy)]
struct Clock {
    cursor: bool,
    video: (u32, u32, u32),
}
impl Shot {
    fn plan(p: &Program, main: Option<Target>, crop: Option<Crop>) -> Result<(Self, Vec<Key>)> {
        let draws = p.draws()?;
        p.inputs()?;
        let mut keys = vec![];
        let mut layers = vec![];
        let mut pixels = 0u64;
        for draw in draws {
            let src = p
                .sources
                .iter()
                .find(|x| x.id == draw.source)
                .context("Scene source missing")?;
            let key = match &src.media {
                Media::Capture => Key::Capture(main.context("Select a capture source")?, crop),
                Media::Input | Media::Browser => {
                    let input = p
                        .bindings
                        .iter()
                        .find(|x| x.source == src.id)
                        .context("Select a window for each scene input")?;
                    ensure!(
                        !matches!(src.media, Media::Browser)
                            || matches!(input.target, Target::Window { .. }),
                        "Choose a browser window"
                    );
                    Key::Capture(input.target, None)
                }
                m => Key::Local(m.clone()),
            };
            let index = match keys.iter().position(|k| *k == key) {
                Some(i) => i,
                None => {
                    if let Key::Capture(t, _) = key {
                        let (w, h) = t.dimensions()?;
                        pixels += u64::from(w) * u64::from(h);
                        ensure!(pixels <= 8192 * 4320, "Too many capture pixels");
                    }
                    keys.push(key);
                    keys.len() - 1
                }
            };
            layers.push((index, draw.chain));
        }
        Ok((
            Self {
                layers,
                filters: Bank::default(),
            },
            keys,
        ))
    }
    fn paint(&self, gpu: &Device, paint: &Painter, slots: &[Slot]) -> Result<()> {
        paint.begin(gpu);
        let res = self.layers.iter().try_for_each(|(i, poses)| {
            let image = slots[*i]
                .track
                .image
                .as_ref()
                .context("Scene frame unavailable")?;
            paint.filtered(gpu, image, poses, &self.filters)
        });
        paint.finish(gpu);
        res
    }
    fn copy(&self, gpu: &Device, paint: &Painter, slots: &[Slot], image: &Image) -> Result<()> {
        self.paint(gpu, paint, slots)?;
        // SAFETY: both single-plane BGRA textures were created for the same
        // canvas on this immediate context, which also owns the composition.
        unsafe {
            gpu.context.CopyResource(&image.texture, &paint.texture);
        }
        Ok(())
    }
}
struct Transfer {
    outgoing: Shot,
    fx: Transition,
    scratch: transition::Frames,
    clip: Option<Track>,
    start: Option<u64>,
}
impl Transfer {
    fn elapsed(&mut self, ms: u64) -> u64 {
        ms.saturating_sub(*self.start.get_or_insert(ms))
    }
}
const FIRST_FRAME: Duration = Duration::from_secs(8);

struct Incoming {
    started: Instant,
    shot: Shot,
    fresh: Vec<Slot>,
    fx: Transition,
    mix: Option<(transition::Frames, Option<Track>)>,
    filters: Option<Receiver<Result<Decoded>>>,
    _loader: Loader,
}
impl Incoming {
    fn ready(&mut self, gpu: &Device, slots: &[Slot]) -> Result<bool> {
        if let Some(reader) = &self.filters {
            if let Some(decoded) = assets::poll(reader)? {
                self.shot.filters = decoded.upload(gpu)?;
                self.filters = None;
            }
        }
        let mut ready = self.filters.is_none();
        for (i, _) in &self.shot.layers {
            if let Some(old) = slots.get(*i) {
                ensure!(
                    !matches!(old.track.feed, Feed::Lost),
                    "Shared scene input lost"
                );
                ready &= old.track.image.is_some();
            }
        }
        // Keep a waiting camera current, but never start either animation clock.
        let clip = self.mix.as_mut().and_then(|(_, clip)| clip.as_mut());
        let tracks = self.fresh.iter_mut().map(|s| &mut s.track).chain(clip);
        ready &= first_frames(tracks, |t| t.update(gpu, 0))?;
        Ok(ready)
    }
}

fn first_frames<'a>(
    tracks: impl Iterator<Item = &'a mut Track>,
    mut update: impl FnMut(&mut Track) -> Result<()>,
) -> Result<bool> {
    let mut ready = true;
    for track in tracks {
        update(track)?;
        ready &= track.image.is_some();
    }
    Ok(ready)
}

// Keep the candidate private until *all* its inputs have produced a frame.
// The same deadline covers the entire graph, even with multiple readers.
fn poll_candidate<T>(
    candidate: &mut Option<T>,
    started: Instant,
    ready: impl FnOnce(&mut T) -> Result<bool>,
) -> Option<Result<T>> {
    let result = if started.elapsed() >= FIRST_FRAME {
        Err(anyhow::anyhow!(
            "Scene inputs not ready within eight seconds"
        ))
    } else {
        ready(candidate.as_mut()?)
    };
    match result {
        Ok(false) => None,
        Ok(true) => candidate.take().map(Ok),
        Err(e) => {
            *candidate = None;
            Some(Err(e))
        }
    }
}

pub(crate) struct Player {
    painter: Painter,
    slots: Vec<Slot>,
    live: Shot,
    transfer: Option<Transfer>,
    pending: Option<Incoming>,
    completed: Option<Result<()>>,
    clock: Clock,
    failed: bool,
    lost_camera: bool,
    frames: u64,
}
impl Player {
    pub fn start(
        gpu: &Device,
        p: &Program,
        main: Option<Target>,
        crop: Option<Crop>,
        cursor: bool,
        video: (u32, u32, u32),
    ) -> Result<Self> {
        let painter = Painter::new(gpu, (video.0, video.1))?;
        let mut player = Self {
            painter,
            slots: vec![],
            live: Shot::default(),
            transfer: None,
            pending: None,
            completed: None,
            clock: Clock { cursor, video },
            failed: false,
            lost_camera: false,
            frames: 0,
        };
        player.take(gpu, p, main, crop, Transition::default(), 0)?;
        Ok(player)
    }
    // Only initial setup and isolated preview rendering can wait for input.
    // Live outputs call queue() and drive readiness from compose().
    pub fn take(
        &mut self,
        gpu: &Device,
        p: &Program,
        main: Option<Target>,
        crop: Option<Crop>,
        fx: Transition,
        ms: u64,
    ) -> Result<()> {
        self.queue(gpu, p, main, crop, fx)?;
        loop {
            if let Some(done) = self.advance(gpu, ms) {
                return done;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    pub fn queue(
        &mut self,
        gpu: &Device,
        p: &Program,
        main: Option<Target>,
        crop: Option<Crop>,
        fx: Transition,
    ) -> Result<()> {
        let started = Instant::now();
        fx.check()?;
        ensure!(
            self.pending.is_none() && (self.transfer.is_none() || fx.kind == Switch::Cut),
            "A transition is already playing"
        );
        let (mut incoming, keys) = Shot::plan(p, main, crop)?;
        let mut loader = Loader::default();
        let effects: Vec<_> = incoming
            .layers
            .iter()
            .flat_map(|(_, poses)| poses.iter().map(|p| &p.effects))
            .filter(|fx| fx.matte.is_some() || fx.grade.is_some() || fx.lut.is_some())
            .cloned()
            .collect();
        let filters = (!effects.is_empty())
            .then(|| loader.submit(move || Decoded::load(effects)))
            .transpose()?;
        let (w, h, fps) = self.clock.video;
        let mix = if !self.failed && fx.kind != Switch::Cut {
            let clip = fx
                .path
                .as_ref()
                .map(|path| {
                    Key::Local(Media::Video {
                        path: path.clone(),
                        repeat: false,
                    })
                    .prepare(gpu, false, fps, &mut loader)
                })
                .transpose()?;
            Some((transition::Frames::new(gpu, (w, h), &fx)?, clip))
        } else {
            None
        };
        // Prepare the full incoming graph before touching anything on air.
        // On any failure, all freshly opened sources drop and the old output
        // remains intact. A shared capture or camera is opened only once.
        let mut fresh = Vec::new();
        let mut map = Vec::with_capacity(keys.len());
        for key in keys {
            let index = match self
                .slots
                .iter()
                .position(|s| s.key == key && !matches!(s.track.feed, Feed::Lost))
            {
                Some(index) => index,
                None => {
                    let track = key.prepare(gpu, self.clock.cursor, fps, &mut loader)?;
                    let index = self.slots.len() + fresh.len();
                    fresh.push(Slot {
                        key,
                        track,
                        since: 0,
                    });
                    index
                }
            };
            map.push(index);
        }
        for (i, _) in &mut incoming.layers {
            *i = map[*i];
        }
        self.pending = Some(Incoming {
            started,
            shot: incoming,
            fresh,
            fx,
            mix,
            filters,
            _loader: loader,
        });
        Ok(())
    }
    fn advance(&mut self, gpu: &Device, ms: u64) -> Option<Result<()>> {
        let started = self.pending.as_ref()?.started;
        let result = poll_candidate(&mut self.pending, started, |p| p.ready(gpu, &self.slots))?;
        let mut next = match result {
            Ok(next) => next,
            Err(error) => {
                if self.transfer.is_none() {
                    self.release_unused();
                }
                return Some(Err(error));
            }
        };
        for slot in &mut next.fresh {
            slot.since = ms;
        }
        self.slots.extend(next.fresh);
        let outgoing = std::mem::replace(&mut self.live, next.shot);
        self.transfer = next
            .mix
            .filter(|_| !self.failed)
            .map(|(scratch, clip)| Transfer {
                outgoing,
                fx: next.fx,
                scratch,
                clip,
                start: None,
            });
        self.failed = false;
        if self.transfer.is_none() {
            self.release_unused();
        }
        Some(Ok(()))
    }
    pub fn take_result(&mut self) -> Option<Result<()>> {
        self.completed.take()
    }
    fn release_unused(&mut self) {
        // A Cut can be warming up when a preceding fade finishes. Retain
        // shared feeds and rebase its private indices after removing the rest.
        let mut map = vec![None; self.slots.len()];
        for (i, _) in &self.live.layers {
            map[*i] = Some(0usize);
        }
        if let Some(next) = &self.pending {
            for (i, _) in &next.shot.layers {
                if *i < map.len() {
                    map[*i] = Some(0);
                }
            }
        }
        let (mut i, mut used) = (0, 0);
        self.slots.retain(|_| {
            let keep = map[i].is_some();
            if keep {
                map[i] = Some(used);
                used += 1;
            }
            i += 1;
            keep
        });
        for (slot, _) in &mut self.live.layers {
            *slot = map[*slot].expect("live track is retained");
        }
        if let Some(next) = &mut self.pending {
            for (slot, _) in &mut next.shot.layers {
                *slot = if *slot < map.len() {
                    map[*slot].expect("shared track is retained")
                } else {
                    *slot - map.len() + used
                };
            }
        }
    }
    pub fn received(&self) -> u64 {
        self.frames
    }
    pub fn status(&self) -> (bool, bool, bool) {
        (
            self.slots
                .iter()
                .any(|s| matches!(s.track.feed, Feed::Camera(_)) && s.track.image.is_some()),
            self.lost_camera,
            self.failed,
        )
    }
    pub fn compose(&mut self, gpu: &Device, ms: u64) -> Result<ID3D11Texture2D> {
        if self
            .transfer
            .as_mut()
            .is_some_and(|t| t.elapsed(ms) >= u64::from(t.fx.ms))
        {
            self.transfer = None;
            self.release_unused();
        }
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let t = &mut slot.track;
            if let Err(e) = t.update(gpu, ms.saturating_sub(slot.since)) {
                if self.frames == 0 {
                    return Err(e);
                }
                if self.transfer.is_some() || self.live.layers.iter().any(|(i, _)| *i == index) {
                    self.failed = true;
                    self.lost_camera |= matches!(t.feed, Feed::Camera(_));
                }
                t.image = None;
                t.feed = Feed::Lost;
            }
        }
        if let Some(done) = self.advance(gpu, ms) {
            self.completed = Some(done);
        }
        // A missing graphic can be a privacy mask. Do not silently drop it
        // and expose the layers underneath. Continue the clock with black.
        let missing = |shot: &Shot| {
            shot.layers
                .iter()
                .any(|(i, _)| self.slots[*i].track.image.is_none())
        };
        if self.failed
            || missing(&self.live)
            || self.transfer.as_ref().is_some_and(|t| missing(&t.outgoing))
        {
            self.painter.begin(gpu);
            self.painter.finish(gpu);
        } else if let Some(t) = &mut self.transfer {
            let at = t.elapsed(ms);
            let progress = at as f32 / t.fx.ms as f32;
            t.outgoing
                .copy(gpu, &self.painter, &self.slots, &t.scratch.from)?;
            self.live
                .copy(gpu, &self.painter, &self.slots, &t.scratch.to)?;
            if let Some(clip) = &mut t.clip {
                if clip.update(gpu, at).is_err() {
                    // A broken transition graphic must not reveal stale video.
                    clip.image = None;
                    self.failed = true;
                }
            }
            if self.failed {
                self.painter.begin(gpu);
                self.painter.finish(gpu);
            } else {
                t.scratch.blend(
                    gpu,
                    &self.painter,
                    &t.fx,
                    progress,
                    t.clip.as_ref().and_then(|c| c.image.as_ref()),
                )?;
            }
        } else {
            self.live.paint(gpu, &self.painter, &self.slots)?;
        }
        self.frames += 1;
        Ok(self.painter.texture.clone())
    }
    #[cfg(test)]
    pub(crate) fn track_count(&self) -> usize {
        self.slots.len()
    }
    pub fn preview(&mut self, gpu: &Device, canvas: (u32, u32)) -> Result<String> {
        // All transforms and Cover clipping use the exact output dimensions.
        // Only pixel sampling uses the rounded size of the JPEG surface.
        self.painter.canvas = canvas;
        self.frames = 0;
        let texture = self.compose(gpu, 0)?;
        let ((w, h), bgra) = read(gpu, &texture)?;
        let mut bgr = Vec::with_capacity((w * h * 3) as usize);
        for b in bgra.chunks_exact(4) {
            bgr.extend_from_slice(&b[..3]);
        }
        crate::preview::jpeg(w, h, &bgr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_successful_poll_without_a_camera_texture_does_not_commit_a_switch() {
        let mut candidate = Some(Track {
            feed: Feed::Still,
            image: None,
            updates: 0,
        });
        let started = Instant::now() - Duration::from_secs(6);
        let pending = poll_candidate(&mut candidate, started, |track| {
            first_frames(std::iter::once(track), |_| Ok(()))
        });
        assert!(pending.is_none() && candidate.is_some());
        let failure = poll_candidate(&mut candidate, started, |track| {
            first_frames(std::iter::once(track), |_| {
                anyhow::bail!("camera disconnected")
            })
        });
        assert!(matches!(failure, Some(Err(_))));
        assert!(candidate.is_none());
    }

    #[test]
    fn scene_sources_share_a_single_deadline_and_late_results_are_discarded() {
        let mut candidate = Some("incoming");
        let started = Instant::now() - Duration::from_secs(6);
        assert!(poll_candidate(&mut candidate, started, |_| Ok(false)).is_none());
        let next = poll_candidate(&mut candidate, started, |_| Ok(true))
            .unwrap()
            .unwrap();
        assert_eq!(next, "incoming");
        assert!(candidate.is_none());
        let mut stalled = Some("stalled");
        let expired = Instant::now() - FIRST_FRAME;
        let result = poll_candidate(&mut stalled, expired, |_| panic!("expired reader polled"));
        assert!(matches!(result, Some(Err(_))));
        assert!(stalled.is_none());
    }
}
