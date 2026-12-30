//! Offline render clock. Only the two adjacent video decoders needed for a
//! transition can be resident at once. PCM is mixed a single AAC block at a time.
use super::super::store::Catalog;
use super::{
    canvas,
    decode::{self, Input, Pictures, Sound},
    project::*,
    titles::Stamp,
};
use crate::{
    audio::{AudioBlock, Mixer, Strip, BLOCK},
    mf::MediaRuntime,
    mux::{self, Movie},
    session::{Pipeline, Session},
    video::{ticks, Video, RATE},
};
use anyhow::{ensure, Context, Result};
use std::{collections::BTreeMap, path::Path};

pub struct Plan {
    inputs: BTreeMap<i64, Input>,
    pub project: Project,
    layout: Layout,
}
impl Plan {
    pub fn prepare(db: &Catalog, project: &Project) -> Result<Self> {
        Self::open(db, project, None)
    }
    pub fn scrub(db: &Catalog, project: &Project, time: u64) -> Result<Self> {
        Self::open(db, project, Some(time))
    }
    fn open(db: &Catalog, project: &Project, at: Option<u64>) -> Result<Self> {
        let layout = project.layout()?;
        let span = at.map(|t| layout.span(project, t.min(layout.duration - 1) * MS));
        let mut inputs = BTreeMap::new();
        for (i, p) in project.parts.iter().enumerate() {
            if span
                .as_ref()
                .is_some_and(|s| s.index != i && s.previous != Some(i))
            {
                continue;
            }
            let s = &p.source;
            ensure!(
                decode::signature(db, s.id)? == s.signature,
                "Original clip changed. Check the library."
            );
            if let std::collections::btree_map::Entry::Vacant(slot) = inputs.entry(s.id) {
                slot.insert(Input::file(db.read(s.id)?)?);
            }
        }
        Ok(Self {
            project: project.clone(),
            inputs,
            layout,
        })
    }
    fn input(&self, index: usize) -> Result<&Input> {
        self.inputs
            .get(&self.project.parts[index].source.id)
            .context("Editor source unavailable")
    }
    pub fn preview(&self, ms: u64) -> Result<String> {
        let _runtime = MediaRuntime::start()?;
        let v = self.project.output.format(true)?;
        let mut render = Canvas::new(v);
        render.redraw(self, ms.min(self.layout.duration - 1) * MS)?;
        let mut bgr = Vec::with_capacity((v.width * v.height * 3) as usize);
        for p in render.image.chunks_exact(4) {
            bgr.extend_from_slice(&p[..3]);
        }
        crate::preview::jpeg(v.width, v.height, &bgr)
    }
    pub fn export(
        &self,
        path: &Path,
        mut progress: impl FnMut(u64, u64) -> Result<()>,
    ) -> Result<u64> {
        let _runtime = MediaRuntime::start()?;
        let v = self.project.output.format(false)?;
        let count = (self.layout.duration * u64::from(v.fps)).div_ceil(1000);
        progress(0, count)?;
        let destination = path.parent().context("Missing output folder")?;
        ensure!(!path.try_exists()?, "Output already exists");
        let temp = tempfile::Builder::new()
            .prefix(".silune-render-")
            .tempdir_in(destination)?;
        let pending = temp.path().join("render.mp4");
        let pipeline = Pipeline::create(v, None)?;
        let has_audio = self.project.parts.iter().any(Part::audible);
        let mixer = Mixer::new(
            if has_audio {
                vec![Strip::new("Mix")]
            } else {
                Vec::new()
            },
            false,
        )?;
        let mut session = Session::new(pipeline, mixer, Movie::create(&pending)?)?;
        let mut render = Canvas::new(v);
        let mut audio = Audio::default();
        let mut nv12 = vec![0; v.nv12_size()];
        for frame in 0..count {
            let time = ticks(frame, v.fps);
            render.redraw(self, time as u64)?;
            canvas::nv12(&render.image, &mut nv12, render.w, render.h)?;
            while has_audio && ticks(session.position(), RATE) < ticks(frame + 1, v.fps) {
                let samples = audio.mix(self, session.position())?;
                session.audio(&[Some(&samples)])?;
            }
            session.frame(frame, &session.pipeline.upload(&nv12)?)?;
            progress(frame + 1, count)?;
        }
        let movie = session.finish()?;
        ensure!(movie.frames() == count, "Incomplete export");
        progress(count, count)?;
        mux::publish(&pending, path)?;
        Ok(count)
    }
}

struct Canvas {
    w: usize,
    h: usize,
    image: Vec<u8>,
    next: Vec<u8>,
    captions: Stamp,
    sources: Vec<(usize, Pictures, Stamp)>,
}
impl Canvas {
    fn new(v: Video) -> Self {
        Self {
            w: v.width as usize,
            h: v.height as usize,
            image: vec![0; (v.width * v.height * 4) as usize],
            next: Vec::new(),
            captions: Stamp::default(),
            sources: Vec::with_capacity(2),
        }
    }
    fn paint(&mut self, plan: &Plan, index: usize, time: u64, second: bool) -> Result<()> {
        let p = &plan.project.parts[index];
        let at = plan.layout.source_time(&plan.project, index, time);
        if !self.sources.iter().any(|(i, ..)| *i == index) {
            let limit = if self.w.max(self.h) < 550 {
                960
            } else {
                (self.w.max(self.h) as u32 * 2).min(2560)
            };
            let movie = Pictures::open(plan.input(index)?, at, limit)?;
            self.sources.push((index, movie, Stamp::default()));
        }
        let (_, pictures, stamp) = self
            .sources
            .iter_mut()
            .find(|(i, ..)| *i == index)
            .context("Picture missing")?;
        let out = if second {
            self.next.resize(self.image.len(), 0);
            &mut self.next
        } else {
            &mut self.image
        };
        canvas::paint(out, self.w, self.h, pictures.at(at)?, &p.settings)?;
        stamp.draw(out, self.w, self.h, &p.settings.title, true)
    }
    fn redraw(&mut self, plan: &Plan, time: u64) -> Result<()> {
        let span = plan.layout.span(&plan.project, time);
        self.sources
            .retain(|(n, ..)| *n == span.index || Some(*n) == span.previous);
        if let Some(old) = span.previous {
            self.paint(plan, old, time, false)?;
            self.paint(plan, span.index, time, true)?;
            let join = plan.project.parts[span.index].settings.join;
            canvas::combine(&mut self.image, &self.next, self.w, join, span.progress);
        } else {
            self.paint(plan, span.index, time, false)?;
        }
        if let Some(text) = plan.project.caption(time) {
            self.captions
                .draw(&mut self.image, self.w, self.h, text, false)?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Audio {
    streams: Vec<(usize, Vec<Sound>)>,
}
impl Audio {
    fn add(
        &mut self,
        plan: &Plan,
        index: usize,
        time: u64,
        weight: f32,
        pair: &mut [f32; 2],
    ) -> Result<()> {
        let p = &plan.project.parts[index];
        if !p.audible() || weight == 0. {
            return Ok(());
        }
        let at = plan.layout.source_time(&plan.project, index, time);
        if !self.streams.iter().any(|(i, _)| *i == index) {
            let mut tracks = Vec::new();
            for (i, &gain) in p.settings.gain.iter().enumerate() {
                if gain > 0 {
                    tracks.push(Sound::open(plan.input(index)?, at, i, gain)?);
                }
            }
            self.streams.push((index, tracks));
        }
        let pos = at * u64::from(RATE);
        let sample = (pos / 10_000_000) as i64;
        let part = (pos % 10_000_000) as f32 / 10_000_000.;
        let (_, tracks) = self
            .streams
            .iter_mut()
            .find(|(i, _)| *i == index)
            .context("Missing sound")?;
        for track in tracks {
            track.add(sample, part, weight, pair)?;
        }
        Ok(())
    }
    fn mix(&mut self, plan: &Plan, position: u64) -> Result<AudioBlock> {
        let mut out = [0.; BLOCK];
        for (i, samples) in out.chunks_exact_mut(2).enumerate() {
            let time = ticks(position + i as u64, RATE) as u64;
            if time >= plan.layout.duration * MS {
                break;
            }
            let span = plan.layout.span(&plan.project, time);
            self.streams
                .retain(|(n, _)| *n == span.index || Some(*n) == span.previous);
            let mut pair = [0.; 2];
            let weight = f32::from(span.progress) / 65535.;
            if let Some(old) = span.previous {
                self.add(plan, old, time, 1. - weight, &mut pair)?;
            }
            self.add(plan, span.index, time, weight, &mut pair)?;
            for (target, value) in samples.iter_mut().zip(pair) {
                *target = value.clamp(-1., 1.);
            }
        }
        Ok(out)
    }
}
