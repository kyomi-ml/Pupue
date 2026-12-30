//! Recover only a file explicitly started by this profile. Keep the partial
//! untouched, verify complete fragment boundaries and rebuild the seek table.
use super::{
    copy::fragments::{Fragments, Layout},
    files,
};
use crate::mp4::Timing;
use anyhow::{ensure, Context, Result};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

fn restore(path: &Path, cancel: &AtomicBool) -> Result<(PathBuf, u64)> {
    let dir = files::directory(path.parent().context("Missing recording folder")?)?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .context("Recording name")?;
    ensure!(
        name.starts_with("Silune ")
            && name.len() < 80
            && name[7..]
                .bytes()
                .all(|c| c.is_ascii_digit() || c == b' ' || c == b'-')
            && path.extension().is_some_and(|s| s == "mp4")
            && !path.try_exists()?,
        "Unexpected recording"
    );
    let out = dir.join(format!("{name} recovered.mp4"));
    let partial = dir.join(format!("{name}.mp4.partial"));
    let mut source = files::open(&partial, false)?;
    let size = source.metadata()?.len();
    let layout = Layout::interrupted(&mut source)?;
    ensure!(layout.offset <= 512 * 1024, "MP4 header too large");
    let mut h = vec![0; layout.offset as usize];
    source.rewind()?;
    source.read_exact(&mut h)?;
    let atom = |data: &[u8], kind: &[u8; 4], pos: usize| -> Result<u64> {
        let part = files::atom(data, kind).context("Missing timing metadata")?;
        ensure!(part.len() >= pos + 4, "Invalid timing");
        Ok((part.as_ptr() as usize - h.as_ptr() as usize + pos) as u64)
    };
    let moov = files::atom(&h, b"moov").context("Movie header")?;
    let mvex = files::atom(moov, b"mvex").context("Fragment header")?;
    let mut timing = Timing::for_recovery(atom(moov, b"mvhd", 16)?, atom(mvex, b"mehd", 4)?);
    let mut segments = Fragments::new(&layout, size);
    let mut samples = Vec::new();
    let mut valid = layout.offset;
    let mut sequence = 0;
    let mut until = 0;
    while valid < size {
        ensure!(!cancel.load(Ordering::Acquire), "Canceled");
        match segments.read(&mut source, &mut samples) {
            Ok(true) => (),
            Ok(false) => break,
            Err(e) => {
                // Truncated bytes at the end are expected. A storage error in
                // the middle must be retried, never reported as a good copy.
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|x| x.kind() != std::io::ErrorKind::UnexpectedEof)
                {
                    return Err(e);
                }
                break;
            }
        }
        let mut video = samples.iter().filter(|s| s.track == 1);
        let first = video.next().context("No video track")?;
        let last = video.next_back().unwrap_or(first);
        ensure!(
            first.key && first.pts == until,
            "Unexpected fragment timeline"
        );
        until = last.pts + last.duration;
        sequence += 1;
        timing.keyframe(sequence, valid, first.pts, until);
        valid = segments.position();
    }
    ensure!(sequence > 0, "No complete video fragments");
    let mut temp = tempfile::Builder::new()
        .prefix(".silune-recover-")
        .tempfile_in(&dir)?;
    source.rewind()?;
    let mut buffer = vec![0; 256 * 1024];
    while valid > 0 {
        ensure!(!cancel.load(Ordering::Acquire), "Canceled");
        let n = valid.min(buffer.len() as u64) as usize;
        source.read_exact(&mut buffer[..n])?;
        temp.write_all(&buffer[..n])?;
        valid -= n as u64;
    }
    timing.finish(&mut temp)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    ensure!(!cancel.load(Ordering::Acquire), "Canceled");
    temp.persist_noclobber(&out)
        .map_err(|_| anyhow::anyhow!("Cannot save recovered video"))?;
    Ok((out, until.div_ceil(10_000)))
}

pub(crate) struct Recovery {
    pub(crate) path: PathBuf,
    cancel: Arc<AtomicBool>,
    work: Option<std::thread::JoinHandle<Result<(PathBuf, u64)>>>,
}
impl Drop for Recovery {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(work) = self.work.take() {
            let _ = work.join();
        }
    }
}
impl Recovery {
    pub fn start(path: PathBuf) -> Option<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let ticket = path.clone();
        let work = std::thread::Builder::new()
            .name("silune-recovery".into())
            .spawn(move || restore(&path, &flag))
            .ok()?;
        Some(Self {
            path: ticket,
            work: Some(work),
            cancel,
        })
    }
    pub fn poll(&mut self) -> Option<Result<(PathBuf, u64)>> {
        if !self.work.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.work
                .take()?
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Recovery failed"))),
        )
    }
}

// Receipts are scoped to this profile. Upgrade the previous single-path
// receipt in place, keeping independent jobs across concurrent failures.
const RECEIPT: &str = "capture-pending-v1.json";
const MAX_JOBS: usize = 64;

fn finished(path: &Path) -> bool {
    path.try_exists().unwrap_or(false)
        || path
            .file_stem()
            .and_then(|v| v.to_str())
            .is_some_and(|s| path.with_file_name(format!("{s} recovered.mp4")).is_file())
}
fn receipts(profile: &Path) -> Result<Vec<PathBuf>> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Pending {
        One(PathBuf),
        Many(Vec<PathBuf>),
    }
    let file = profile.join(RECEIPT);
    if !file.try_exists()? {
        return Ok(Vec::new());
    }
    let f = files::open(&file, false)?;
    ensure!(
        f.metadata()?.len() <= 512 * 1024,
        "Too many unfinished recordings"
    );
    let list = match serde_json::from_reader(f)? {
        Pending::One(path) => vec![path],
        Pending::Many(paths) => paths,
    };
    ensure!(list.len() <= MAX_JOBS, "Too many unfinished recordings");
    Ok(list)
}
fn save_pending(profile: &Path, items: &[PathBuf]) -> Result<()> {
    if items.is_empty() {
        let _ = std::fs::remove_file(profile.join(RECEIPT));
        return Ok(());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(profile)?;
    serde_json::to_writer(&mut tmp, items)?;
    tmp.as_file().sync_all()?;
    tmp.persist(profile.join(RECEIPT))?;
    Ok(())
}
pub(crate) fn remember(profile: &Path, path: &Path) -> Result<()> {
    std::fs::create_dir_all(profile)?;
    let mut items = receipts(profile)?;
    items.retain(|p| p.parent() != path.parent() || !finished(p));
    if !items.iter().any(|p| p == path) {
        ensure!(items.len() < MAX_JOBS, "Too many unfinished recordings");
        items.push(path.to_owned());
        save_pending(profile, &items)?;
    }
    Ok(())
}
pub(crate) fn interrupted(profile: &Path, folder: &Path) -> std::collections::VecDeque<PathBuf> {
    let Ok(items) = receipts(profile) else {
        return Default::default();
    };
    items
        .into_iter()
        .filter(|path| path.parent() == Some(folder) && !finished(path))
        .collect()
}
pub(crate) fn forget(profile: &Path, path: &Path) {
    if let Ok(mut items) = receipts(profile) {
        let n = items.len();
        items.retain(|p| p != path);
        if n != items.len() {
            let _ = save_pending(profile, &items);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mf::MediaRuntime,
        mux::Movie,
        session::{reference, Pipeline},
        video::{Acceleration, Video},
    };
    #[test]
    fn finishing_one_recovery_keeps_another_receipt_across_restarts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let a = root.join("Silune 1.mp4");
        let b = root.join("Silune 2.mp4");
        std::fs::write(root.join(RECEIPT), serde_json::to_vec(&a)?)?;
        remember(root, &b)?;
        remember(root, &b)?;
        assert_eq!(interrupted(root, root).len(), 2);
        forget(root, &a);
        assert_eq!(
            interrupted(root, root).into_iter().collect::<Vec<_>>(),
            std::slice::from_ref(&b)
        );
        forget(root, &b);
        assert!(interrupted(root, root).is_empty());
        Ok(())
    }
    #[test]
    #[ignore = "Synthetic software-encoded recording and isolated recovery folder"]
    fn only_complete_fragments_survive_a_torn_write() -> Result<()> {
        let _mf = MediaRuntime::start()?;
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let source = dir.join("original.mp4");
        let v = Video {
            width: 640,
            height: 360,
            kbps: 3000,
            fps: 30,
            encoder: Acceleration::Software,
        };
        reference(Pipeline::create(v, None)?, 6, 2, Movie::create(&source)?)?;
        let path = dir.join("Silune 2026-01-02 12-00-00-000.mp4");
        let incomplete = path.with_extension("mp4.partial");
        remember(dir, &path)?;
        assert_eq!(
            interrupted(dir, dir).front().map(PathBuf::as_path),
            Some(path.as_path())
        );
        assert!(interrupted(dir, &dir.join("elsewhere")).is_empty());
        let mut file = std::fs::File::open(&source)?;
        let layout = Layout::read(&mut file)?;
        let mut it = Fragments::new(&layout, file.metadata()?.len());
        let mut samples = Vec::new();
        assert!(it.read(&mut file, &mut samples)?);
        let boundary = it.position();
        let end = samples.iter().rev().find(|s| s.track == 1).unwrap();
        let expected = (end.pts + end.duration).div_ceil(10_000);
        let mut data = std::fs::read(&source)?;
        data.truncate(boundary as usize + 123);
        // Model the initial zeroed duration fields before Movie::finish.
        for (tag, delta, count) in [(b"mvhd", 20, 4), (b"mehd", 8, 8)] {
            let i = data.windows(4).position(|s| s == tag).unwrap() + delta;
            data[i..i + count].fill(0);
        }
        std::fs::write(&incomplete, &data)?;
        assert!(restore(&path, &AtomicBool::new(true)).is_err());
        let (movie, duration) = restore(&path, &AtomicBool::new(false))?;
        assert_eq!(duration, expected);
        assert!(restore(&path, &AtomicBool::new(false)).is_err());
        assert_eq!(std::fs::read(&incomplete)?, data);
        assert!(!path.exists());
        let mut recovered = std::fs::File::open(&movie)?;
        let loaded = Layout::read(&mut recovered)?;
        assert_eq!(loaded.ms, expected);
        let mut parts = Fragments::new(&loaded, recovered.metadata()?.len());
        assert!(parts.read(&mut recovered, &mut samples)?);
        assert!(!parts.read(&mut recovered, &mut samples)?);
        if let Some(output) = std::env::var_os("SILUNE_RECOVERY_FIXTURE") {
            let mut out = std::fs::File::create_new(output)?;
            std::io::copy(&mut std::fs::File::open(movie)?, &mut out)?;
        }
        forget(dir, &path);
        assert!(!dir.join(RECEIPT).exists());
        Ok(())
    }
}
