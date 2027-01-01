//! Offline render clock. Only the two adjacent video decoders needed for a
//! transition can be resident at once. PCM is mixed a single AAC block at a time.
use super::super::store::Catalog;
use super::{
    canvas,
    decode::{self, Input, Pictures, Sound},
    files,
    project::*,
    titles::Stamp,
};
use crate::{
    audio::{AudioBlock, Mixer, Strip, BLOCK},
    mf::MediaRuntime,
    mp4::{Format, Fragment},
    mux::{Movie, Sink},
    session::{Pipeline, Session},
    video::{ticks, Video, RATE},
};
use anyhow::{ensure, Context, Result};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

// Keep the volume, file ID and creation time. The last two words of the
// library identity are the modification time, which changes during a render.
pub(super) const ID_BYTES: usize = 20;
pub(super) struct Partial {
    pub path: PathBuf,
    pub identity: Vec<u8>,
}
impl Partial {
    pub fn clean(path: &Path, identity: &[u8]) -> Result<()> {
        let parent = path.parent().context("Missing output folder")?;
        ensure!(files::directory(parent)? == parent, "Export folder changed");
        let partial = path.with_extension("mp4.partial");
        let file = match files::open(&partial, true) {
            Ok(file) => file,
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                return Ok(())
            }
            Err(error) => return Err(error),
        };
        let (current, links) = files::info(&file)?;
        ensure!(
            identity.len() == ID_BYTES && links == 1 && current.starts_with(identity),
            "The temporary file changed. Nothing was deleted."
        );
        files::unlink(&file)
    }
}
impl Drop for Partial {
    fn drop(&mut self) {
        let _ = Self::clean(&self.path, &self.identity);
    }
}

pub(super) struct OutputFile {
    // Drop the writer before trying to remove a canceled partial.
    movie: Movie,
    pub partial: Partial,
}
impl OutputFile {
    pub fn create(path: &Path) -> Result<Self> {
        let movie = Movie::create(path)?;
        let (mut identity, links) = files::info(movie.file()?)?;
        ensure!(links == 1, "Linked export files are not supported");
        identity.truncate(ID_BYTES);
        Ok(Self {
            movie,
            partial: Partial {
                path: path.to_owned(),
                identity,
            },
        })
    }
}
impl Sink for OutputFile {
    fn init(&mut self, format: &Format) -> Result<()> {
        self.movie.init(format)
    }
    fn init_reordered(&mut self, format: &Format) -> Result<()> {
        self.movie.init_reordered(format)
    }
    fn fragment(&mut self, part: Fragment) -> Result<()> {
        self.movie.fragment(part)
    }
    fn finish(&mut self) -> Result<()> {
        // Defer atomic publication until the frame count and cancel flag
        // have been checked after the encoder drained.
        Ok(())
    }
}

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
        let span = at.map(|t| layout.span(project, t.min(layout.duration_ms() - 1) * MS));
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
        render.redraw(self, ms.min(self.layout.duration_ms() - 1) * MS)?;
        let mut bgr = Vec::with_capacity((v.width * v.height * 3) as usize);
        for p in render.image.chunks_exact(4) {
            bgr.extend_from_slice(&p[..3]);
        }
        crate::preview::jpeg(v.width, v.height, &bgr)
    }
    #[cfg(test)]
    pub fn export(&self, path: &Path, progress: impl FnMut(u64, u64) -> Result<()>) -> Result<u64> {
        self.render(OutputFile::create(path)?, progress)
    }
    pub(super) fn render(
        &self,
        output: OutputFile,
        mut progress: impl FnMut(u64, u64) -> Result<()>,
    ) -> Result<u64> {
        let _runtime = MediaRuntime::start()?;
        let v = self.project.output.format(false)?;
        let count = self.layout.frames(v.fps);
        progress(0, count)?;
        let pipeline = if self.project.output.side >= 720 {
            Pipeline::export(v)?
        } else {
            Pipeline::create(v, None)?
        };
        let has_audio = self.project.parts.iter().any(Part::audible);
        let mixer = Mixer::new(
            if has_audio {
                vec![Strip::new("Mix")]
            } else {
                Vec::new()
            },
            false,
        )?;
        let mut session = Session::new(pipeline, mixer, output)?;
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
        let mut output = session.finish()?;
        ensure!(output.movie.frames() == count, "Incomplete export");
        progress(count, count)?;
        output.movie.finish()?;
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
            if time >= plan.layout.end_ticks {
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

#[cfg(test)]
mod tests {
    use super::super::{queue, Command, Editor};
    use super::*;
    use crate::library::{render_event, store::MAX_FOLDERS};
    use serde_json::json;
    use std::fs;

    fn interrupted(profile: &Path) -> Result<(Catalog, Partial, Project)> {
        let path = profile.join("exports");
        fs::create_dir(&path)?;
        let dir = files::directory(&path)?;
        fs::write(
            profile.join("capture-v1.json"),
            serde_json::to_vec(&json!({"directory":dir}))?,
        )?;
        let db = Catalog::open(profile)?;
        let project = Project::new(Source {
            id: 1,
            title: "Offline source".into(),
            signature: [4; 32],
            duration: 1001,
            tracks: 0,
            labels: vec![],
        });
        let (_, OutputFile { mut movie, partial }) = queue::enqueue(&db, &dir, 1, 7, &project)?;
        let mut fragment = Fragment::empty(0);
        fragment.video.add(0, 100, &[1, 2])?;
        movie.fragment(fragment)?;
        // Keep the cleanup guard out of the way, as after a process exit.
        drop(movie);
        Ok((db, partial, project))
    }

    #[test]
    fn unavailable_source_preserves_snapshot_and_cleans_only_the_queued_partial() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path();
        let (mut db, guard, project) = interrupted(home)?;
        let partial = guard.path.with_extension("mp4.partial");
        let other = guard.path.with_file_name("Silune Edit other.mp4.partial");
        fs::write(&other, b"private")?;
        assert!(partial.is_file());
        let mut editor = Editor::reopen(&mut db, home);
        assert_eq!(editor.status()["pending"], true);
        assert!(!partial.exists());
        assert_eq!(fs::read(&other)?, b"private");
        assert!(editor
            .request(&mut db, home, Command::Export { id: 1, revision: 8 })
            .is_err());
        let token = editor.status()["token"].as_u64().unwrap();
        assert!(editor
            .request(&mut db, home, Command::Cancel { token: token ^ 1 })
            .is_err());
        editor.request(&mut db, home, Command::Retry { token })?;
        drop(db);
        let mut db = Catalog::open(home)?;
        let mut editor = Editor::reopen(&mut db, home);
        let row: (i64, i64, Vec<u8>) = db.db.query_row(
            "SELECT attempts,revision,payload FROM edit_queue_v1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(row, (0, 7, serde_json::to_vec(&project)?));
        let token = editor.status()["token"].as_u64().unwrap();
        editor.request(&mut db, home, Command::Cancel { token })?;
        assert!(!Editor::pending(home));
        Ok(())
    }

    #[test]
    fn links_and_replaced_partial_files_survive_recovery() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path();
        let (mut db, guard, _) = interrupted(home)?;
        let partial = guard.path.with_extension("mp4.partial");
        let link = home.join("linked");
        fs::hard_link(&partial, &link)?;
        assert_eq!(Editor::reopen(&mut db, home).status()["pending"], true);
        assert!(partial.exists());
        fs::rename(&partial, home.join("moved"))?;
        fs::write(&partial, b"another file")?;
        assert_eq!(Editor::reopen(&mut db, home).status()["pending"], true);
        drop(guard);
        assert_eq!(fs::read(partial)?, b"another file");
        Ok(())
    }

    #[test]
    fn recovery_never_treats_an_unrelated_destination_as_its_publication() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (mut db, guard, _) = interrupted(temp.path())?;
        fs::write(&guard.path, b"private")?;
        let editor = Editor::reopen(&mut db, temp.path());
        assert_eq!(editor.status()["state"], "error");
        assert_eq!(editor.status()["pending"], true);
        assert_eq!(fs::read(&guard.path)?, b"private");
        assert!(guard.path.with_extension("mp4.partial").exists());
        Ok(())
    }

    #[test]
    fn completed_export_reports_folder_limit_and_retries_only_the_index() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path();
        let (mut db, guard, _) = interrupted(home)?;
        for i in 0..MAX_FOLDERS {
            db.folder(&home.join(format!("indexed-{i}")))?;
        }
        let partial = guard.path.with_extension("mp4.partial");
        let header = b"\0\0\0\x18ftypisom\0\0\0\x02isommp42";
        fs::write(&partial, header)?;
        crate::mux::publish(&partial, &guard.path)?;
        let mut editor = Editor::reopen(&mut db, home);
        let result = render_event(editor.status());
        assert_eq!(result["render"]["state"], "saved");
        assert_eq!(result["library"]["saved"], false);
        assert_eq!(result["library"]["path"], json!(guard.path));
        assert!(result["library"]["error"]
            .as_str()
            .unwrap()
            .contains("folder limit"));
        assert!(Editor::pending(home));
        db.db.execute("DELETE FROM folders WHERE id=1", [])?;
        let token = editor.status()["token"].as_u64().unwrap();
        editor.request(&mut db, home, Command::Retry { token })?;
        let result = render_event(editor.status());
        assert_eq!(result["library"]["saved"], true);
        assert!(result["render"]["id"].is_number());
        assert!(!Editor::pending(home));
        assert!(!partial.exists());
        assert_eq!(fs::read(&guard.path)?, header);
        Ok(())
    }
}
