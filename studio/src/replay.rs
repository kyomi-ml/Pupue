//! Continuous capture and instant replay share the same encoded packets.
//! Disk I/O and clip remuxing stay off the capture and UI threads.
mod segment;
use crate::{
    mp4::{Format, Fragment},
    mux::{Movie, Sink},
    video::{Video, SECOND},
};
use anyhow::{bail, ensure, Context, Result};
use segment::{Ring, Segment};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    io::Write,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
    thread::{self, JoinHandle},
};
const TICK: u64 = SECOND as u64;
const MIB: usize = 1024 * 1024;
const MAX_REQUESTS: usize = 32;
const MAX_MARKS: usize = 4096;
const DISK_RESERVE: u64 = 512 * 1024 * 1024;
const MAX_BACKLOG: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Storage {
    // Older profiles, game rules and v1 worker clients may still send "ssd".
    // Normalize at the boundary. No disk-backed replay variant exists.
    #[default]
    #[serde(alias = "ssd")]
    Ram,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    #[serde(default)]
    pub storage: Storage,
    pub seconds: u32,
    pub also_record: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            storage: Storage::Ram,
            seconds: 120,
            also_record: false,
        }
    }
}
fn memory_status() -> Option<windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: status is writable and advertises the size of the Windows type.
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status)
}

fn capacity(physical: u64) -> usize {
    // Leave most physical memory to the game and Windows. This is a ceiling,
    // never a reservation. The ring grows only as compressed packets arrive.
    (physical / 8).clamp((384 * MIB) as u64, 4096 * MIB as u64) as usize
}

fn ram_capacity() -> usize {
    static BYTES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BYTES.get_or_init(|| memory_status().map_or(512 * MIB, |m| capacity(m.ullTotalPhys)))
}

/// Shared by the settings panel and the writer. Two extra seconds cover
/// the GOP that straddles the cut and the one currently being assembled.
#[derive(Serialize)]
pub(crate) struct Budget {
    bytes_per_second: u64,
    padding_seconds: u64,
    ram_bytes: u64,
}
impl Budget {
    pub(crate) fn new(video: Video, tracks: usize) -> Self {
        Self {
            bytes_per_second: (u64::from(video.kbps) + 160 * tracks.min(6) as u64) * 125,
            padding_seconds: 2,
            // Allow encoded bursts, metadata and exports to overlap the live window.
            ram_bytes: (ram_capacity() / 5 * 4) as u64,
        }
    }
}
impl Options {
    pub fn estimate(&self, video: Video, tracks: usize) -> u64 {
        let budget = Budget::new(video, tracks);
        budget
            .bytes_per_second
            .saturating_mul(u64::from(self.seconds) + budget.padding_seconds)
    }
    pub(crate) fn validate_duration(&self) -> Result<()> {
        ensure!(
            (15..=1200).contains(&self.seconds),
            "Select 15–1200 seconds for replay"
        );
        Ok(())
    }
    pub fn validate(&self, video: Video, tracks: usize) -> Result<()> {
        video.validate()?;
        self.validate_duration()?;
        ensure!(
            self.estimate(video, tracks) <= Budget::new(video, tracks).ram_bytes,
            "Replay exceeds available memory. Shorten the replay or reduce the bitrate"
        );
        Ok(())
    }
}
pub(crate) fn free_bytes(dir: &Path) -> Result<u64> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<_> = dir.as_os_str().encode_wide().chain([0]).collect();
    ensure!(
        !wide[..wide.len() - 1].contains(&0),
        "Invalid replay folder"
    );
    let mut free = 0;
    // SAFETY: NUL-terminated directory and writable u64 are valid for this call.
    unsafe {
        GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None)?;
    }
    Ok(free)
}
pub(crate) fn check_space(dir: &Path, bytes: u64) -> Result<()> {
    ensure!(
        free_bytes(dir)? >= bytes.saturating_add(DISK_RESERVE),
        "Not enough free space for recording and a 512 MiB reserve"
    );
    Ok(())
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Clip {
    pub path: PathBuf,
    pub start_ms: u64,
    pub end_ms: u64,
    pub frames: u64,
    pub markers: usize,
    pub warning: Option<String>,
}
pub struct Completed {
    pub seq: u64,
    pub result: Result<Clip>,
}
struct Request {
    seq: u64,
    path: PathBuf,
    seconds: u32,
    end: u64,
    marks: Vec<u64>,
}
struct Export {
    request: Request,
    parts: Vec<Arc<Segment>>,
    format: Arc<Format>,
}
#[derive(Serialize, Deserialize)]
pub struct Metadata {
    pub schema: u32,
    pub start_ticks: u64,
    pub end_ticks: u64,
    pub markers_ms: Vec<u64>,
}
pub fn sidecar(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".silune.json");
    name.into()
}
fn write_meta(path: &Path, start: u64, end: u64, marks: &[u64]) -> Result<usize> {
    let markers_ms: Vec<_> = marks
        .iter()
        .filter(|&&m| (start..end).contains(&m))
        .map(|&m| (m - start) / 10_000)
        .collect();
    let len = markers_ms.len();
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().context("Missing save folder")?)?;
    serde_json::to_writer(
        &mut tmp,
        &Metadata {
            schema: 1,
            start_ticks: start,
            end_ticks: end,
            markers_ms,
        },
    )?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(sidecar(path))
        .context("Could not save markers")?;
    Ok(len)
}
impl Export {
    fn run(self) -> Result<Clip> {
        let r = &self.request;
        let start = self.parts.first().context("Empty replay")?.start();
        let size = self.parts.iter().map(|p| p.bytes()).sum();
        let folder = r.path.parent().context("Invalid clip folder")?;
        crate::library::local_parent(folder)?;
        std::fs::create_dir_all(folder).context("Clip folder is unavailable")?;
        crate::library::local_directory(folder)?;
        check_space(folder, size)?;
        ensure!(
            !sidecar(&r.path).try_exists()?,
            "Metadata already exists for this clip"
        );
        let mut movie = Movie::create(&r.path)?;
        movie.init(&self.format)?;
        // Release expired fragments as soon as the export has consumed them.
        for part in self.parts {
            movie.append(part.read(r.end)?.as_ref())?;
        }
        movie.finish()?;
        let (markers, warning) = match write_meta(&r.path, start, r.end, &r.marks) {
            Ok(n) => (n, None),
            Err(e) => (0, Some(e.to_string())),
        };
        Ok(Clip {
            path: r.path.clone(),
            start_ms: start / 10_000,
            end_ms: r.end / 10_000,
            frames: movie.frames(),
            markers,
            warning,
        })
    }
}
#[derive(Default)]
struct Progress {
    bytes: AtomicU64,
    replay_bytes: Arc<AtomicUsize>,
    available_ms: AtomicU64,
    queued: AtomicUsize,
    disk_full: AtomicBool,
    finalized: std::sync::OnceLock<(u64, u64, usize)>,
}
enum Task {
    Init(Format),
    Fragment(Fragment),
    Save(Request),
    Paused(bool),
    Finish(Vec<u64>),
}
struct Writer {
    folder: PathBuf,
    movie: Option<Movie>,
    ring: Option<Ring>,
    format: Option<Arc<Format>>,
    waiting: VecDeque<Request>,
    exports: SyncSender<Export>,
    done: SyncSender<Completed>,
    progress: Arc<Progress>,
}
impl Writer {
    fn dispatch(&mut self, settle: bool) -> Result<()> {
        let Some(ring) = &self.ring else {
            return Ok(());
        };
        let (first, end) = ring.range();
        // Publish the actual retained range in a single update. A bitrate
        // spike can evict several segments while the UI reads progress.
        self.progress
            .available_ms
            .store(end.saturating_sub(first) / 10_000, Ordering::Release);
        while self.waiting.front().is_some_and(|r| settle || r.end <= end) {
            let mut request = self.waiting.pop_front().context("Missing clip request")?;
            request.end = request.end.min(end);
            let seq = request.seq;
            let prepared = ring
                .snapshot(request.end, request.seconds)
                .and_then(|parts| {
                    let format = self.format.clone().context("Missing replay header")?;
                    self.exports
                        .try_send(Export {
                            parts,
                            format,
                            request,
                        })
                        .map_err(|_| anyhow::anyhow!("Clip writer unavailable"))
                });
            if let Err(e) = prepared {
                self.done
                    .try_send(Completed {
                        seq,
                        result: Err(e),
                    })
                    .map_err(|_| anyhow::anyhow!("Clip notifications unavailable"))?;
            }
        }
        Ok(())
    }
    fn reject(&mut self, reason: &str) -> Result<()> {
        for request in self.waiting.drain(..) {
            self.done
                .try_send(Completed {
                    seq: request.seq,
                    result: Err(anyhow::anyhow!("{reason}")),
                })
                .map_err(|_| anyhow::anyhow!("Clip notifications unavailable"))?;
        }
        Ok(())
    }
    fn run(self, rx: Receiver<Task>) -> Result<Option<String>> {
        self.run_with_space(rx, check_space)
    }
    fn run_with_space(
        mut self,
        rx: Receiver<Task>,
        mut space: impl FnMut(&Path, u64) -> Result<()>,
    ) -> Result<Option<String>> {
        let mut frames = 0u64;
        let mut end = 0;
        let mut warning = None;
        let mut full = false;
        let mut paused = false;
        while let Ok(task) = rx.recv() {
            match task {
                Task::Init(f) => {
                    if let Some(m) = &mut self.movie {
                        m.init(&f)?;
                    }
                    self.format = Some(Arc::new(f));
                }
                Task::Fragment(part) => {
                    self.progress
                        .queued
                        .fetch_sub(part.bytes(), Ordering::AcqRel);
                    if full {
                        continue;
                    }
                    // Stop accepting fragments before spending the space reserved
                    // for the movie index. Keep draining until Finish arrives.
                    if self.movie.is_some() {
                        if let Err(e) = space(&self.folder, part.bytes() as u64) {
                            full = true;
                            warning = Some(e.to_string());
                            self.progress.disk_full.store(true, Ordering::Release);
                            self.reject("Insufficient space for clip")?;
                            continue;
                        }
                    }
                    end = part.video.end();
                    if let Some(m) = &mut self.movie {
                        m.append(&part)?;
                        frames += part.video.sizes.len() as u64;
                        self.progress
                            .bytes
                            .store(m.written_bytes()?, Ordering::Release);
                    }
                    if let Some(ring) = &mut self.ring {
                        if let Err(e) = ring.push(part, !self.waiting.is_empty()) {
                            // Pinned exports still own the old RAM segments.
                            // The next successful GOP starts a new continuous range.
                            ring.clear();
                            self.progress.available_ms.store(0, Ordering::Release);
                            self.reject(&e.to_string())?;
                            warning = Some(e.to_string());
                        } else {
                            self.dispatch(false)?;
                        }
                    }
                }
                Task::Save(r) => {
                    self.waiting.push_back(r);
                    if full {
                        self.reject("Insufficient space for clip")?;
                    } else {
                        self.dispatch(paused)?;
                    }
                }
                Task::Paused(value) => {
                    // The encoder won't close the current GOP until capture
                    // resumes. Use the latest complete fragment for queued
                    // and new requests, leaving the rolling history intact.
                    paused = value;
                    if paused {
                        self.dispatch(true)?;
                    }
                }
                Task::Finish(mut marks) => {
                    marks.retain(|t| *t < end);
                    self.dispatch(true)?;
                    if let Some(m) = &mut self.movie {
                        m.finish()?;
                        let saved_marks = if marks.is_empty() {
                            0
                        } else {
                            write_meta(&m.path, 0, end, &marks).unwrap_or_else(|e| {
                                warning = Some(e.to_string());
                                0
                            })
                        };
                        // Capture can run ahead of disk I/O. Report only accepted
                        // fragments and published markers when the movie closes.
                        let _ = self
                            .progress
                            .finalized
                            .set((frames, end / 10_000, saved_marks));
                        if let Ok(file) = m.path.metadata() {
                            self.progress.bytes.store(file.len(), Ordering::Release);
                        }
                    }
                    return Ok(warning);
                }
            }
        }
        bail!("Recording interrupted. Complete segments are in the partial file")
    }
}

/// A bounded queue isolates disk stalls. A burst of saves retains references,
/// never a new full set of compressed frames for each requested clip.
pub struct Outputs {
    pub full: Option<PathBuf>,
    pub warning: Option<String>,
    seconds: Option<u32>,
    marks: Vec<u64>,
    tx: Option<SyncSender<Task>>,
    events: Receiver<Completed>,
    active: usize,
    progress: Arc<Progress>,
    writer: Option<JoinHandle<Result<Option<String>>>>,
    exporter: Option<JoinHandle<()>>,
}
impl Outputs {
    /// A live-only session has neither a writer thread nor a rolling buffer.
    pub(crate) fn uplink() -> Self {
        Self {
            full: None,
            warning: None,
            seconds: None,
            marks: vec![],
            tx: None,
            events: mpsc::sync_channel(1).1,
            active: 0,
            progress: Arc::default(),
            writer: None,
            exporter: None,
        }
    }
    fn transient(&self) -> bool {
        self.full.is_none() && self.seconds.is_none()
    }
    pub fn open(
        path: &Path,
        video: Video,
        tracks: usize,
        options: Option<Options>,
    ) -> Result<Self> {
        let folder = path
            .parent()
            .context("Missing destination folder")?
            .to_owned();
        if let Some(opt) = options {
            // Legacy long presets may have been created on a larger machine.
            // Enforce actual memory bounds in the ring and publish its true
            // duration, rather than disabling the user's existing capture rules.
            video.validate()?;
            ensure!(tracks <= 6, "Up to six audio tracks");
            opt.validate_duration()?;
        }
        let full = options
            .is_none_or(|o| o.also_record)
            .then(|| path.to_owned());
        if full.is_some() {
            check_space(&folder, 0)?;
        }
        let movie = full.as_deref().map(Movie::create).transpose()?;
        let ring = options.map(|o| Ring::new(o.seconds));
        let progress = Arc::new(Progress {
            replay_bytes: ring.as_ref().map(Ring::counter).unwrap_or_default(),
            ..Default::default()
        });
        let (tx, rx) = mpsc::sync_channel(MAX_REQUESTS + 8);
        let (exports, jobs) = mpsc::sync_channel::<Export>(MAX_REQUESTS);
        let (done, events) = mpsc::sync_channel(MAX_REQUESTS);
        let notify = done.clone();
        let exporter = if options.is_some() {
            Some(
                thread::Builder::new()
                    .name("studio-clips".into())
                    .spawn(move || {
                        while let Ok(job) = jobs.recv() {
                            let seq = job.request.seq;
                            let result = job.run();
                            if notify.send(Completed { seq, result }).is_err() {
                                break;
                            }
                        }
                    })?,
            )
        } else {
            None
        };
        let worker = Writer {
            folder,
            movie,
            ring,
            format: None,
            waiting: VecDeque::new(),
            exports,
            done,
            progress: progress.clone(),
        };
        let writer = thread::Builder::new()
            .name("studio-recording".into())
            .spawn(move || worker.run(rx))?;
        Ok(Self {
            full,
            warning: None,
            seconds: options.map(|o| o.seconds),
            marks: vec![],
            tx: Some(tx),
            events,
            active: 0,
            progress,
            writer: Some(writer),
            exporter,
        })
    }
    fn submit(&mut self, task: Task) -> Result<()> {
        match self
            .tx
            .as_ref()
            .context("Recording finished")?
            .try_send(task)
        {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.join()?;
                bail!("Recording writer stopped")
            }
            Err(mpsc::TrySendError::Full(_)) => {
                bail!("Storage is too slow. Use a faster drive or reduce bitrate")
            }
        }
    }
    fn join(&mut self) -> Result<()> {
        let result = if let Some(h) = self.writer.take() {
            h.join()
                .map_err(|_| anyhow::anyhow!("Recording writer failed"))?
        } else {
            Ok(None)
        };
        if let Some(h) = self.exporter.take() {
            h.join()
                .map_err(|_| anyhow::anyhow!("Clip writer failed"))?;
        }
        self.warning = result?;
        Ok(())
    }
    pub(crate) fn set_paused(&mut self, paused: bool) -> Result<()> {
        if self.seconds.is_none() {
            return Ok(());
        }
        // The recorder already switched. Preserve ordering with prior saves,
        // even if the bounded writer queue is momentarily full. Only this
        // control transition can wait, never the regular video submission.
        use std::time::{Duration, Instant};
        let tx = self.tx.as_ref().context("Recording finished")?;
        let start = Instant::now();
        loop {
            match tx.try_send(Task::Paused(paused)) {
                Ok(()) => return Ok(()),
                Err(mpsc::TrySendError::Disconnected(_)) => bail!("Recording writer stopped"),
                Err(mpsc::TrySendError::Full(_)) => {
                    ensure!(
                        start.elapsed() < Duration::from_millis(250),
                        "Replay storage stalled during pause or resume"
                    );
                    thread::sleep(Duration::from_millis(2));
                }
            }
        }
    }
    pub fn save(&mut self, seq: u64, path: PathBuf, seconds: u32, end: u64) -> Result<()> {
        let limit = self.seconds.context("Start with instant replay enabled")?;
        ensure!(
            (15..=limit).contains(&seconds),
            "Clip length exceeds replay buffer"
        );
        ensure!(
            end > 0 && self.active < MAX_REQUESTS,
            "Wait for the clip queue"
        );
        self.submit(Task::Save(Request {
            seq,
            path,
            seconds,
            end,
            marks: self.marks.clone(),
        }))?;
        self.active += 1;
        Ok(())
    }
    // Independent inputs (e.g. a hotkey and a game event) can reference the
    // same captured frame. Acknowledge both without adding an invalid cue.
    pub fn mark_once(&mut self, at: u64) -> Result<()> {
        if self.marks.last() == Some(&at.saturating_sub(1)) {
            return Ok(());
        }
        self.mark(at)
    }
    pub fn mark(&mut self, at: u64) -> Result<()> {
        ensure!(!self.transient(), "Markers need a recording or replay");
        ensure!(self.marks.len() < MAX_MARKS, "Session marker limit reached");
        let p = at.saturating_sub(1);
        ensure!(
            self.marks.last().is_none_or(|&m| p > m),
            "Already marked this frame"
        );
        self.marks.push(p);
        Ok(())
    }
    pub fn markers(&self) -> usize {
        self.marks.len()
    }
    pub fn pending(&self) -> usize {
        self.active
    }
    pub(crate) fn apply_final_stats(&self, stats: &mut crate::recorder::Stats) {
        if let Some(&(frames, elapsed, markers)) = self.progress.finalized.get() {
            stats.frames = frames;
            stats.elapsed_ms = elapsed;
            stats.markers = markers;
            stats.written_bytes = self.written_bytes();
        }
    }
    pub(crate) fn disk_full(&self) -> bool {
        self.progress.disk_full.load(Ordering::Acquire)
    }
    pub(crate) fn written_bytes(&self) -> u64 {
        self.progress.bytes.load(Ordering::Acquire)
    }
    pub(crate) fn replay_bytes(&self) -> u64 {
        self.progress.replay_bytes.load(Ordering::Acquire) as u64
    }
    pub fn available_ms(&self) -> u64 {
        self.progress
            .available_ms
            .load(Ordering::Acquire)
            .min(u64::from(self.seconds.unwrap_or(0)) * 1000)
    }
    pub fn completed(&mut self) -> Option<Completed> {
        let result = self.events.try_recv().ok()?;
        self.active = self.active.saturating_sub(1);
        Some(result)
    }
}
impl Sink for Outputs {
    fn key_seconds(&self) -> u32 {
        if self.seconds.is_some() {
            1
        } else {
            2
        }
    }
    fn init(&mut self, f: &Format) -> Result<()> {
        if self.transient() {
            return Ok(());
        }
        self.submit(Task::Init(f.clone()))
    }
    fn fragment(&mut self, p: Fragment) -> Result<()> {
        if self.transient() {
            return Ok(());
        }
        let size = p.bytes();
        ensure!(
            self.progress.queued.fetch_add(size, Ordering::AcqRel) + size <= MAX_BACKLOG,
            "Recording drive is too slow for this bitrate"
        );
        self.submit(Task::Fragment(p))
    }
    fn finish(&mut self) -> Result<()> {
        if self.transient() {
            return Ok(());
        }
        let tx = self.tx.take().context("Recording finished")?;
        let _ = tx.send(Task::Finish(std::mem::take(&mut self.marks)));
        drop(tx);
        self.join()
    }
}
impl Drop for Outputs {
    fn drop(&mut self) {
        self.tx.take();
        let _ = self.join();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::avc::Parameters;
    use std::time::{Duration, Instant};

    fn setup() -> (tempfile::TempDir, Outputs) {
        setup_with(Options {
            seconds: 15,
            storage: Storage::Ram,
            also_record: true,
        })
    }
    fn setup_with(options: Options) -> (tempfile::TempDir, Outputs) {
        let dir = tempfile::tempdir().unwrap();
        let video = Video::default();
        let mut output =
            Outputs::open(&dir.path().join("test.mp4"), video, 0, Some(options)).unwrap();
        output
            .init(&Format {
                video,
                decoder: crate::codec::Config::H264(Parameters {
                    sps: vec![0x67, 0x4d, 0, 0x28],
                    pps: vec![0x68, 1, 2],
                }),
                audio: vec![],
            })
            .unwrap();
        (dir, output)
    }
    fn fragment() -> Fragment {
        let mut f = Fragment::empty(0);
        f.video.add(0, TICK as u32, &[0, 0, 0, 1, 0x65]).unwrap();
        f
    }
    fn wait_for_clip(out: &mut Outputs, seq: u64) -> Result<Clip> {
        let start = Instant::now();
        loop {
            if let Some(done) = out.completed() {
                assert_eq!(done.seq, seq);
                return done.result;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "clip {seq} timed out"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }
    #[test]
    fn legacy_ssd_and_new_profiles_buffer_two_minutes_in_memory() -> Result<()> {
        let legacy: Options =
            serde_json::from_str(r#"{"storage":"ssd","seconds":120,"also_record":false}"#)?;
        assert_eq!(legacy, Options::default());
        assert_eq!(serde_json::to_value(legacy)?["storage"], "ram");
        legacy.validate(Video::default(), 6)?;
        assert!(serde_json::from_str::<Options>(
            r#"{"storage":"unknown","seconds":120,"also_record":false}"#
        )
        .is_err());
        let (dir, mut out) = setup_with(legacy);
        for n in 0..4 {
            let mut f = fragment();
            f.video.base = n * TICK;
            out.fragment(f)?;
        }
        let at = Instant::now();
        while out.available_ms() < 4000 {
            ensure!(at.elapsed() < Duration::from_secs(3), "writer stalled");
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(dir.path().read_dir()?.count(), 0);
        assert_eq!(out.written_bytes(), 0);
        assert!(out.replay_bytes() > 0);
        out.finish()?;
        assert_eq!(out.replay_bytes(), 0);
        assert_eq!(dir.path().read_dir()?.count(), 0);
        Ok(())
    }

    #[test]
    fn replay_only_needs_a_disk_only_when_exporting() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let offline = dir.path().join("offline");
        let path = offline.join("session.mp4");
        std::fs::write(&offline, b"blocked")?;
        let mut out = Outputs::open(&path, Video::default(), 0, Some(Options::default()))?;
        out.init(&Format {
            video: Video::default(),
            decoder: crate::codec::Config::H264(Parameters {
                sps: vec![0x67, 0x4d, 0, 0x28],
                pps: vec![0x68, 1, 2],
            }),
            audio: vec![],
        })?;
        out.fragment(fragment())?;
        out.save(1, offline.join("missing.mp4"), 120, TICK)?;
        assert!(wait_for_clip(&mut out, 1).is_err());
        assert_eq!(out.available_ms(), 1000);
        assert_eq!(std::fs::read(&offline)?, b"blocked");
        assert!(!out.disk_full());
        std::fs::remove_file(&offline)?;
        let mut next = fragment();
        next.video.base = TICK;
        out.fragment(next)?;
        out.save(2, offline.join("back.mp4"), 120, TICK * 2)?;
        let clip = wait_for_clip(&mut out, 2)?;
        assert_eq!((clip.frames, clip.start_ms, clip.end_ms), (2, 0, 2000));
        out.finish()?;
        assert!(clip.path.exists() && !path.exists());
        Ok(())
    }

    #[test]
    fn ram_replay_keeps_rolling_between_saves_over_three_buffer_lengths() -> Result<()> {
        let options = Options::default();
        assert_eq!(
            options,
            Options {
                storage: Storage::Ram,
                seconds: 120,
                also_record: false
            }
        );
        let (dir, mut out) = setup_with(options);
        let queue_limit = 20 * fragment().bytes();
        for n in 1u64..=375 {
            // Feed synthetic one-second GOPs faster than real time without
            // exceeding the bounded writer queue on a slow test drive.
            let start = Instant::now();
            while out.progress.queued.load(Ordering::Acquire) >= queue_limit {
                ensure!(start.elapsed() < Duration::from_secs(5), "writer stalled");
                thread::sleep(Duration::from_millis(1));
            }
            let mut part = fragment();
            part.video.base = (n - 1) * TICK;
            out.fragment(part)?;
            if matches!(n, 10 | 120 | 121 | 245 | 375) {
                let path = dir.path().join(format!("clip-{n}.mp4"));
                out.save(n, path.clone(), options.seconds, n * TICK)?;
                let clip = wait_for_clip(&mut out, n)?;
                assert!(clip.warning.is_none() && path.exists());
                assert_eq!(clip.start_ms, n.saturating_sub(120) * 1000);
                assert_eq!(clip.end_ms, n * 1000);
                assert_eq!(clip.frames, n.min(120));
                assert_eq!(out.available_ms(), n.min(120) * 1000);
                assert_eq!(out.pending(), 0);
            }
        }
        out.finish()?;
        assert!(!dir.path().join("test.mp4").exists());
        assert!(out.completed().is_none());
        Ok(())
    }
    #[test]
    fn pause_waits_for_a_temporarily_full_queue_in_order() -> Result<()> {
        let (_dir, mut out) = setup();
        let (tx, rx) = mpsc::sync_channel(1);
        tx.try_send(Task::Paused(false)).unwrap();
        let original = out.tx.replace(tx);
        let consumer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(10));
            assert!(matches!(
                rx.recv_timeout(Duration::from_secs(2)),
                Ok(Task::Paused(false))
            ));
            assert!(matches!(
                rx.recv_timeout(Duration::from_secs(2)),
                Ok(Task::Paused(true))
            ));
        });
        out.set_paused(true)?;
        consumer.join().unwrap();
        assert!(out.set_paused(false).is_err());
        out.tx = original;
        out.fragment(fragment())?;
        out.finish()?;
        Ok(())
    }
    #[test]
    fn pause_settles_pending_and_new_clips_and_resume_waits_for_fresh_frames() -> Result<()> {
        let (dir, mut out) = setup();
        let path = |n| dir.path().join(format!("clip-{n}.mp4"));
        out.set_paused(true)?;
        out.save(1, path(1), 15, TICK / 2)?;
        assert!(wait_for_clip(&mut out, 1).is_err());
        assert!(!path(1).exists());
        out.set_paused(false)?;
        out.fragment(fragment())?;
        out.save(2, path(2), 15, TICK + TICK / 2)?;
        out.set_paused(true)?;
        out.save(3, path(3), 15, TICK + TICK / 2)?;
        for seq in [2, 3] {
            let clip = wait_for_clip(&mut out, seq)?;
            assert_eq!((clip.frames, clip.end_ms), (1, 1000));
        }
        out.set_paused(false)?;
        out.save(4, path(4), 15, 2 * TICK)?;
        let mut next = fragment();
        next.video.base = TICK;
        out.fragment(next)?;
        let clip = wait_for_clip(&mut out, 4)?;
        assert_eq!((clip.frames, clip.end_ms), (2, 2000));
        out.finish()?;
        assert_eq!(out.pending(), 0);
        assert!(out.completed().is_none());
        Ok(())
    }
    #[test]
    fn reserve_stop_reports_only_published_samples_and_markers() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("limited.mp4");
        let (exports, _) = mpsc::sync_channel(1);
        let (done, _) = mpsc::sync_channel(1);
        let progress = Arc::<Progress>::default();
        let writer = Writer {
            folder: dir.path().to_owned(),
            movie: Some(Movie::create(&path)?),
            ring: None,
            format: None,
            waiting: VecDeque::new(),
            exports,
            done,
            progress: progress.clone(),
        };
        let (tx, rx) = mpsc::sync_channel(4);
        tx.send(Task::Init(Format {
            video: Video::default(),
            decoder: crate::codec::Config::H264(Parameters {
                sps: vec![0x67, 0x4d, 0, 0x28],
                pps: vec![0x68, 1, 2],
            }),
            audio: vec![],
        }))
        .unwrap();
        for i in 0..2 {
            let mut part = fragment();
            part.video.base = i * TICK;
            progress.queued.fetch_add(part.bytes(), Ordering::Release);
            tx.send(Task::Fragment(part)).unwrap();
        }
        tx.send(Task::Finish(vec![0, TICK])).unwrap();
        drop(tx);
        let mut calls = 0;
        let warning = writer.run_with_space(rx, |_, _| {
            calls += 1;
            ensure!(calls == 1, "Reserve reached");
            Ok(())
        })?;
        assert_eq!(warning.as_deref(), Some("Reserve reached"));
        assert!(progress.disk_full.load(Ordering::Acquire));
        assert_eq!(progress.finalized.get(), Some(&(1, 1000, 1)));
        assert_eq!(
            progress.bytes.load(Ordering::Acquire),
            path.metadata()?.len()
        );
        let meta: Metadata = serde_json::from_slice(&std::fs::read(sidecar(&path))?)?;
        assert_eq!(meta.markers_ms, [0]);
        assert_eq!(meta.end_ticks, TICK);
        Ok(())
    }
    #[test]
    fn file_without_replay_requires_an_accessible_folder_and_space() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        assert!(check_space(dir.path(), u64::MAX).is_err());
        let mut out = Outputs::open(&path, Video::default(), 0, None).unwrap();
        out.init(&Format {
            video: Video::default(),
            decoder: crate::codec::Config::H264(Parameters {
                sps: vec![0x67, 0x4d, 0, 0x28],
                pps: vec![0x68, 1, 2],
            }),
            audio: vec![],
        })
        .unwrap();
        out.fragment(fragment()).unwrap();
        out.finish().unwrap();
        assert!(path.exists());
    }
    #[test]
    fn validates_storage_budgets_and_duration() {
        let mut o = Options::default();
        let v = Video::default();
        for seconds in [15, 30, 120] {
            o.seconds = seconds;
            assert!(o.validate(v, 6).is_ok());
        }
        for seconds in [0, 14, 1201, u32::MAX] {
            o.seconds = seconds;
            assert!(o.validate(v, 0).is_err());
        }
        o.seconds = 1200;
        assert!(o.validate(Video { kbps: 128, ..v }, 6).is_ok());
        assert!(o.validate(Video { kbps: 200_000, ..v }, 0).is_err());
        assert_eq!(capacity(8 * 1024 * MIB as u64), 1024 * MIB);
        assert_eq!(capacity(16 * 1024 * MIB as u64), 2048 * MIB);
        assert_eq!(capacity(u64::MAX) as u64, 4096 * MIB as u64);
    }
    #[test]
    fn simultaneous_inputs_share_a_cue_but_do_not_accept_older_frames() {
        let (_dir, mut out) = setup();
        out.mark_once(TICK).unwrap();
        out.mark_once(TICK).unwrap();
        assert_eq!(out.markers(), 1);
        assert!(out.mark_once(TICK - 1).is_err());
        out.mark_once(TICK + 1).unwrap();
        assert_eq!(out.markers(), 2);
    }
    #[test]
    fn collision_does_not_overwrite_or_interrupt_the_recording() {
        let (dir, mut out) = setup();
        let path = dir.path().join("keep.mp4");
        std::fs::write(&path, b"untouched").unwrap();
        out.mark(TICK / 2).unwrap();
        assert!(out.mark(TICK / 2).is_err());
        out.save(1, path.clone(), 15, TICK).unwrap();
        out.save(2, dir.path().join("valid.mp4"), 15, TICK).unwrap();
        out.fragment(fragment()).unwrap();
        out.finish().unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"untouched");
        assert!(out.completed().unwrap().result.is_err());
        let clip = out.completed().unwrap().result.unwrap();
        assert_eq!(clip.markers, 1);
        assert!(out.full.as_ref().unwrap().exists() && clip.path.exists());
        assert_eq!(out.pending(), 0);
    }
    #[test]
    fn bounded_accepted_commands_have_exactly_one_completion_even_on_stop() {
        let (dir, mut out) = setup();
        for i in 0..MAX_REQUESTS {
            out.save(i as u64, dir.path().join(format!("{i}.mp4")), 15, TICK)
                .unwrap();
        }
        assert!(out
            .save(100, dir.path().join("overflow.mp4"), 15, TICK)
            .is_err());
        out.fragment(fragment()).unwrap();
        out.finish().unwrap();
        for i in 0..MAX_REQUESTS {
            let r = out.completed().unwrap();
            assert_eq!(r.seq, i as u64);
            assert_eq!(r.result.unwrap().frames, 1);
        }
        assert!(out.completed().is_none());
    }
}
