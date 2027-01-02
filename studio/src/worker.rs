//! Versioned, length-bounded messages over an inherited pair of anonymous
//! pipes. No network listener, command-line paths or raw video on the wire.
use crate::{
    audio::Strip,
    mf::MediaRuntime,
    mux::Movie,
    recorder::{Recorder, Settings, Stats},
    replay::{Clip, Options, Outputs},
    session::{self, Pipeline},
    video::Video,
};
use anyhow::{bail, ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    io::{BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

pub const ARG: &str = "--studio-worker-v1";
const PROTOCOL: u32 = 1;
// Includes the visible subset of a scene and any local slideshow paths.
const LIMIT: usize = 512 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message<T> {
    pub version: u32,
    pub seq: u64,
    pub body: T,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Snapshot {
        target: crate::capture::Target,
        crop: Option<crate::convert::Crop>,
        #[serde(default, skip_serializing_if = "crate::snapshot::Guard::empty")]
        guard: crate::snapshot::Guard,
        cursor: bool,
        path: PathBuf,
    },
    Start {
        settings: Settings,
        path: PathBuf,
    },
    Buffered {
        settings: Settings,
        path: PathBuf,
        options: Options,
    },
    Clip {
        seconds: u32,
        path: PathBuf,
    },
    Mark,
    CameraOnly {
        settings: Settings,
    },
    CameraOutput {
        enabled: bool,
    },
    Uplink {
        settings: Settings,
        target: crate::live::Destination,
    },
    Broadcast {
        target: Option<crate::live::Destination>,
    },
    Take {
        show: Box<crate::scenes::Program>,
        main: Option<crate::capture::Target>,
        fx: crate::scenes::Transition,
    },
    CheckCodec {
        video: Video,
        gpu: Option<crate::gpu::Card>,
    },
    Reference {
        video: Video,
        #[serde(default)]
        gpu: Option<crate::gpu::Card>,
        path: PathBuf,
        seconds: u32,
    },
    Pause,
    Resume,
    Select {
        target: crate::capture::Target,
        crop: Option<crate::convert::Crop>,
    },
    Stop,
    Strip {
        index: usize,
        settings: Strip,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Image {
        path: PathBuf,
        width: u32,
        height: u32,
    },
    Started {
        encoder: String,
        adapter: Option<u64>,
        tracks: Vec<String>,
    },
    State {
        stats: Stats,
    },
    ClipSaved {
        clip: Clip,
    },
    Ended {
        stats: Stats,
        warning: Option<String>,
    },
    Saved {
        path: PathBuf,
        stats: Stats,
        warning: Option<String>,
    },
    Rejected {
        reason: String,
    },
    Failed {
        reason: String,
    },
}

fn send<T: Serialize>(w: &mut impl Write, seq: u64, body: T) -> Result<()> {
    let data = serde_json::to_vec(&Message {
        version: PROTOCOL,
        seq,
        body,
    })?;
    ensure!(
        !data.is_empty() && data.len() <= LIMIT,
        "Media control message too long"
    );
    w.write_all(&(data.len() as u32).to_le_bytes())?;
    w.write_all(&data)?;
    w.flush()?;
    Ok(())
}

fn read<T: DeserializeOwned>(r: &mut impl Read) -> Result<Message<T>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let size = u32::from_le_bytes(len) as usize;
    ensure!(
        (1..=LIMIT).contains(&size),
        "Invalid media control message size"
    );
    let mut data = vec![0; size];
    r.read_exact(&mut data)?;
    let msg: Message<T> = serde_json::from_slice(&data)?;
    ensure!(msg.version == PROTOCOL, "Incompatible Studio protocol");
    Ok(msg)
}

pub(crate) fn check_path(path: &Path) -> Result<()> {
    use std::path::{Component, Prefix};
    ensure!(
        path.is_absolute()
            && matches!(path.components().next(),Some(Component::Prefix(p))
        if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_))),
        "Select a local drive"
    );
    ensure!(
        path.components().all(|c| match c {
            Component::Normal(s) => !s.to_string_lossy().contains([':', '\0']),
            Component::ParentDir => false,
            _ => true,
        }),
        "Invalid recording path"
    );
    Ok(())
}

fn check_output(path: &Path) -> Result<()> {
    check_path(path)?;
    crate::library::local_directory(path.parent().context("Missing output folder")?)?;
    Ok(())
}
fn begin(settings: Settings, path: PathBuf, options: Option<Options>) -> Result<Recorder<Outputs>> {
    if options.is_some_and(|o| !o.also_record) {
        check_path(&path)?;
    } else {
        check_output(&path)?;
    }
    let tracks = settings.tracks()?.len();
    let sink = Outputs::open(&path, settings.video, tracks, options)?;
    Recorder::start(settings, sink)
}
mod pacing;
fn state(rec: &mut Recorder<Outputs>) -> Stats {
    let mut stats = rec.stats();
    let output = rec.sink();
    stats.written_bytes = output.written_bytes();
    stats.replay_ms = output.available_ms();
    stats.replay_bytes = output.replay_bytes();
    stats.pending_clips = output.pending();
    stats.markers = output.markers();
    stats
}
fn notify(w: &mut impl Write, output: &mut Outputs) -> Result<()> {
    while let Some(done) = output.completed() {
        let event = match done.result {
            Ok(clip) => Event::ClipSaved { clip },
            Err(error) => Event::Rejected {
                reason: format!("{error:#}"),
            },
        };
        send(w, done.seq, event)?;
    }
    Ok(())
}
/// Timed channel waits on Windows can round a 1 ms frame deadline up to
/// a whole scheduler tick. Use the thread's precise sleep for active frame
/// deadlines. A paused recorder has no media deadline, so keep its wait
/// interruptible. The capture loop clamps each active wait to 12.5 ms.
fn wait_command<T>(rx: &Receiver<T>, delay: Duration) -> Result<T, RecvTimeoutError> {
    if delay > Duration::from_micros(12_500) {
        return rx.recv_timeout(delay);
    }
    let receive = || {
        rx.try_recv().map_err(|e| match e {
            TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
            TryRecvError::Empty => RecvTimeoutError::Timeout,
        })
    };
    match receive() {
        Err(RecvTimeoutError::Timeout) if !delay.is_zero() => {
            thread::sleep(delay);
            receive()
        }
        result => result,
    }
}

// Both output loops keep servicing commands and publishing the current shot
// while the next one warms up. Only its first rendered frame can acknowledge
// the original sequence. STOP drops the pending job together with the player.
#[derive(Default)]
struct PendingTake(Option<u64>);
impl PendingTake {
    fn begin(&mut self, seq: u64, queue: impl FnOnce() -> Result<()>) -> Result<()> {
        ensure!(self.0.is_none(), "Scene switch in progress");
        queue()?;
        self.0 = Some(seq);
        Ok(())
    }

    fn notify(
        &mut self,
        w: &mut impl Write,
        result: Option<Result<()>>,
        stats: impl FnOnce() -> Stats,
    ) -> Result<()> {
        let Some(done) = result else { return Ok(()) };
        let seq = self.0.take().context("Missing scene command")?;
        let event = match done {
            Ok(()) => Event::State { stats: stats() },
            Err(error) => Event::Rejected {
                reason: format!("{error:#}"),
            },
        };
        send(w, seq, event)
    }
}

/// A standalone camera opens no encoder, audio endpoint, file or replay store.
/// The same VideoInput graph used by recordings owns the active composition.
fn camera_output(
    w: &mut impl Write,
    rx: Receiver<Message<Action>>,
    mut last: u64,
    settings: Settings,
) -> Result<()> {
    ensure!(
        settings.sources.is_empty() && settings.headphones.is_none(),
        "Camera output has no audio"
    );
    let mut video = crate::input::VideoInput::camera_only(&settings)?;
    let start = Instant::now();
    let mut stats = Stats::default();
    let mut next = 0;
    let mut feedback = None;
    let mut taking = PendingTake::default();
    let mut seq = 0;
    let mut warning = None;
    send(
        w,
        last,
        Event::Started {
            encoder: "Silune Camera · 720p30".into(),
            adapter: None,
            tracks: vec![],
        },
    )?;
    loop {
        let now = start.elapsed();
        let ms = now.as_millis() as u64;
        if now >= Duration::from_nanos(next * 1_000_000_000 / 30) {
            if let Err(e) = video.send_camera(ms) {
                warning = Some(e.to_string());
                break;
            }
            stats.elapsed_ms = ms;
            stats.received = video.received();
            stats.frames += 1;
            (stats.camera, stats.camera_lost, stats.overlay_lost) = video.overlay_status();
            stats.virtual_camera = video.output_status();
            if stats.virtual_camera == Some(crate::virtual_camera::Status::Lost) {
                warning = Some("Virtual camera unavailable. Check Windows camera access.".into());
                break;
            }
            taking.notify(w, video.take_result(), || stats.clone())?;
            if feedback.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(250)) {
                send(
                    w,
                    0,
                    Event::State {
                        stats: stats.clone(),
                    },
                )?;
                feedback = Some(Instant::now());
            }
            let actual = (now.as_nanos() * 30 / 1_000_000_000) as u64;
            stats.missed += actual.saturating_sub(next);
            next = next.max(actual) + 1;
        }
        let delay = Duration::from_nanos(next * 1_000_000_000 / 30)
            .saturating_sub(start.elapsed())
            .min(Duration::from_millis(12));
        let msg = match wait_command(&rx, delay) {
            Ok(m) => m,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => continue,
        };
        let result = if msg.seq <= last {
            Err(anyhow::anyhow!("Duplicate operation"))
        } else {
            last = msg.seq;
            match msg.body {
                Action::Take { show, main, fx } => match taking.begin(last, || {
                    video.take_scene(None, &show, main, settings.crop, fx)
                }) {
                    Ok(()) => continue,
                    Err(error) => Err(error),
                },
                Action::Stop | Action::CameraOutput { enabled: false } => {
                    seq = last;
                    break;
                }
                _ => Err(anyhow::anyhow!("Stop the camera before changing output")),
            }
        };
        let reply = match result {
            Ok(()) => Event::State {
                stats: stats.clone(),
            },
            Err(e) => Event::Rejected {
                reason: e.to_string(),
            },
        };
        send(w, last, reply)?;
    }
    drop(video);
    stats.virtual_camera = None;
    send(w, seq, Event::Ended { stats, warning })
}
fn work(w: &mut impl Write, rx: Receiver<Message<Action>>) -> Result<()> {
    let msg = rx
        .recv_timeout(Duration::from_secs(8))
        .context("No recording command")?;
    let mut last = msg.seq;
    ensure!(last != 0, "Invalid operation ID");
    let _runtime = MediaRuntime::start()?;
    // SAFETY: this dedicated worker thread uses physical pixel coordinates,
    // including across monitors with different scaling factors.
    unsafe {
        use windows::Win32::UI::HiDpi::*;
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let mut recorder = match msg.body {
        Action::Snapshot {
            target,
            crop,
            guard,
            cursor,
            path,
        } => {
            check_output(&path)?;
            let (width, height) =
                crate::snapshot::save_checked(&path, target, crop, cursor, guard)?;
            return send(
                w,
                last,
                Event::Image {
                    path,
                    width,
                    height,
                },
            );
        }
        Action::CheckCodec { video, gpu } => {
            ensure!(!video.encoder.h264(), "Choose an optional hardware codec");
            let _pipeline = Pipeline::selected(video, None, gpu)?;
            return send(
                w,
                last,
                Event::Ended {
                    stats: Stats::default(),
                    warning: None,
                },
            );
        }
        Action::Reference {
            video,
            gpu,
            path,
            seconds,
        } => {
            ensure!((1..=30).contains(&seconds), "Invalid Lab duration");
            check_output(&path)?;
            let p = Pipeline::selected(video, None, gpu)?;
            send(
                w,
                last,
                Event::Started {
                    encoder: p.description(),
                    adapter: p.hardware().map(|h| h.device.adapter.luid),
                    tracks: vec![
                        "Mix".into(),
                        "Reference 1".into(),
                        "Reference 2".into(),
                        "Reference 3".into(),
                    ],
                },
            )?;
            let result = session::reference(p, seconds, 3, Movie::create(&path)?)?;
            let stats = Stats {
                frames: result.frames(),
                elapsed_ms: u64::from(seconds) * 1000,
                ..Default::default()
            };
            return send(
                w,
                last,
                Event::Saved {
                    path,
                    stats,
                    warning: None,
                },
            );
        }
        Action::CameraOnly { settings } => return camera_output(w, rx, last, settings),
        Action::Uplink {
            mut settings,
            target,
        } => {
            target.validate()?;
            if let Some(rate) = target.kbps {
                settings.video.kbps = rate;
            }
            if !target.sound {
                settings.sources.clear();
                settings.headphones = None;
            }
            settings.mix_only = settings
                .sources
                .iter()
                .all(|s| s.strip.routes.is_none_or(|r| r == 1));
            let mut active = Recorder::start(settings, Outputs::uplink())?;
            active.uplink(target)?;
            active
        }
        Action::Start { settings, path } => begin(settings, path, None)?,
        Action::Buffered {
            settings,
            path,
            options,
        } => begin(settings, path, Some(options))?,
        _ => bail!("Expected a start request"),
    };
    send(
        w,
        last,
        Event::Started {
            encoder: recorder.description(),
            adapter: recorder.adapter(),
            tracks: recorder.tracks().to_vec(),
        },
    )?;
    let mut feedback = Instant::now();
    let mut pacing = pacing::Adaptive::default();
    let mut taking = PendingTake::default();
    let mut pending = 0;
    let mut last_cut = None;
    let mut warning = None;
    let mut stop = 0;
    loop {
        if recorder.sink().disk_full() {
            warning = Some("Recording stopped before reaching the disk reserve".into());
            break;
        }
        let sleep = match recorder.step() {
            Ok(d) => d,
            Err(e) => {
                warning = Some(format!("{e:#}"));
                break;
            }
        };
        let after_step = Instant::now();
        if taking
            .notify(w, recorder.take_result(), || state(&mut recorder))
            .is_err()
            || notify(w, recorder.sink()).is_err()
        {
            break;
        }
        let periodic = feedback.elapsed() >= Duration::from_millis(250);
        if periodic || pending != recorder.sink().pending() {
            let stats = state(&mut recorder);
            pending = stats.pending_clips;
            if periodic {
                pacing.update(&stats);
                feedback = Instant::now();
            }
            if send(w, 0, Event::State { stats }).is_err() {
                break;
            }
        }
        let msg = match wait_command(&rx, sleep.saturating_sub(after_step.elapsed())) {
            Ok(m) => m,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => continue,
        };
        let res = if msg.seq <= last {
            Err(anyhow::anyhow!("Duplicate operation"))
        } else {
            last = msg.seq;
            match msg.body {
                Action::Buffered { .. }
                | Action::CameraOnly { .. }
                | Action::Uplink { .. }
                | Action::Start { .. }
                | Action::CheckCodec { .. }
                | Action::Reference { .. }
                | Action::Snapshot { .. } => Err(anyhow::anyhow!("Recording already started")),
                Action::Mark => {
                    let at = recorder.endpoint();
                    recorder.sink().mark_once(at)
                }
                Action::Clip { seconds, path } => {
                    let at = recorder.endpoint();
                    // Pin the media timestamp immediately. Directory checks and
                    // creation run on the exporter, never on this media thread.
                    match check_path(&path)
                        .and_then(|_| recorder.sink().save(last, path, seconds, at))
                    {
                        Ok(()) => {
                            // Coalesce bursts from keys, tray and game events.
                            if last_cut.is_none_or(|t| {
                                at.saturating_sub(t) >= crate::video::SECOND as u64 / 4
                            }) {
                                recorder.expedite_replay();
                                last_cut = Some(at);
                            }
                            continue; // exactly one reply after atomic publication
                        }
                        Err(e) => Err(e),
                    }
                }
                action @ (Action::Pause | Action::Resume) => {
                    let paused = matches!(action, Action::Pause);
                    let result = if paused {
                        recorder.pause()
                    } else {
                        recorder.resume()
                    };
                    if result.is_ok() {
                        if let Err(error) = recorder.sink().set_paused(paused) {
                            // Never continue with a writer and a capture loop
                            // in different states. Finalize pending clips.
                            warning = Some(format!("{error:#}"));
                            stop = last;
                            break;
                        }
                    }
                    result
                }
                Action::CameraOutput { enabled } => recorder.share_camera(enabled),
                Action::Broadcast { target } => recorder.broadcast(target),
                Action::Select { target, crop } => recorder.select(target, crop),
                Action::Take { show, main, fx } => {
                    match taking.begin(last, || recorder.take_scene(show, main, fx)) {
                        Ok(()) => continue,
                        Err(error) => Err(error),
                    }
                }
                Action::Stop => {
                    stop = last;
                    break;
                }
                Action::Strip { index, settings } => recorder.change_strip(index, settings),
            }
        };
        let event = match res {
            Ok(()) => Event::State {
                stats: state(&mut recorder),
            },
            Err(e) => Event::Rejected {
                reason: format!("{e:#}"),
            },
        };
        if send(w, msg.seq, event).is_err() {
            break;
        }
    }
    drop(pacing);
    let markers = recorder.sink().markers();
    let (mut output, mut stats) = recorder.finish()?;
    stats.markers = markers;
    output.apply_final_stats(&mut stats);
    notify(w, &mut output)?;
    let warning = warning.or_else(|| output.warning.take());
    let event = if let Some(path) = output.full.clone() {
        Event::Saved {
            path,
            stats,
            warning,
        }
    } else {
        Event::Ended { stats, warning }
    };
    send(w, stop, event)
}

pub fn serve() -> Result<()> {
    let (tx, rx) = mpsc::sync_channel(16);
    thread::Builder::new()
        .name("studio-control".into())
        .spawn(move || {
            let mut r = BufReader::new(std::io::stdin());
            while let Ok(msg) = read::<Action>(&mut r) {
                if tx.send(msg).is_err() {
                    break;
                }
            }
        })?;
    let mut out = std::io::stdout();
    if let Err(e) = work(&mut out, rx) {
        let _ = send(
            &mut out,
            0,
            Event::Failed {
                reason: format!("{e:#}"),
            },
        );
        return Err(e);
    }
    Ok(())
}

/// Owned by the Rust host. Closing the panel is independent of closing
/// the pipe. An unexpected host exit still finalizes complete media.
pub struct Client {
    input: Option<ChildStdin>,
    responses: Receiver<Message<Event>>,
    child: Child,
    last: u64,
    finished: bool,
}

impl Client {
    pub fn spawn(exe: &Path, action: Action) -> Result<Self> {
        let mut child = Command::new(exe)
            .arg(ARG)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().context("No media command pipe")?;
        let stream = child.stdout.take().context("No media response pipe")?;
        let (tx, responses) = mpsc::sync_channel(32);
        thread::Builder::new()
            .name("studio-events".into())
            .spawn(move || {
                let mut reader = BufReader::new(stream);
                while let Ok(response) = read::<Event>(&mut reader) {
                    if response.seq == 0 && matches!(response.body, Event::State { .. }) {
                        // Dropping a stale meter update while the host is busy
                        // must not delay audio capture or final publication.
                        if matches!(
                            tx.try_send(response),
                            Err(mpsc::TrySendError::Disconnected(_))
                        ) {
                            break;
                        }
                    } else if tx.send(response).is_err() {
                        break;
                    }
                }
            })?;
        let mut client = Self {
            input: Some(input),
            responses,
            child,
            last: 0,
            finished: false,
        };
        client.command(action)?;
        Ok(client)
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    pub fn command(&mut self, action: Action) -> Result<u64> {
        self.last = self
            .last
            .checked_add(1)
            .context("Operation counter exhausted")?;
        send(
            self.input.as_mut().context("Media process closed")?,
            self.last,
            action,
        )?;
        Ok(self.last)
    }

    pub fn poll(&mut self) -> Result<Option<Message<Event>>> {
        match self.responses.try_recv(){
            Ok(msg)=>{
                if matches!(msg.body,Event::Saved{..}|Event::Ended{..}|Event::Failed{..}|Event::Image{..}){
                    self.finished=true;
                    self.input.take();
                }
                Ok(Some(msg))
            }
            Err(TryRecvError::Disconnected) if !self.finished=>bail!("Recording process stopped unexpectedly. Check the recording folder for a partial file."),
            _=>Ok(None),
        }
    }
    pub(crate) fn check_codec(
        exe: &Path,
        video: Video,
        gpu: Option<crate::gpu::Card>,
    ) -> Result<bool> {
        let mut client = Self::spawn(exe, Action::CheckCodec { video, gpu })?;
        let limit = std::time::Instant::now() + Duration::from_secs(30);
        let mut result = None;
        while std::time::Instant::now() < limit {
            if result.is_none() {
                match client.poll() {
                    Ok(Some(msg)) => result = Some(matches!(msg.body, Event::Ended { .. })),
                    Err(_) => result = Some(false),
                    Ok(None) => (),
                }
            }
            if let Some(ok) = result {
                if client.has_exited()? {
                    return Ok(ok);
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // This is a private synthetic probe only. It never owns a recording.
        let _ = client.child.kill();
        let _ = client.child.wait();
        Ok(false)
    }
    pub fn has_exited(&mut self) -> Result<bool> {
        Ok(self.child.try_wait()?.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_preserves_selection_guard_and_accepts_legacy_requests() -> Result<()> {
        let action = |guard| Action::Snapshot {
            target: crate::capture::Target::Auto { handle: 7 },
            crop: Some(crate::convert::Crop {
                x: 12,
                y: 14,
                width: 120,
                height: 60,
            }),
            guard,
            cursor: false,
            path: PathBuf::from("sample.png"),
        };
        for expected in [
            crate::snapshot::Guard::default(),
            crate::snapshot::Guard {
                display_key: Some([7; 32]),
                crop_size: Some((1920, 1080)),
            },
        ] {
            let wire = serde_json::to_value(action(expected))?;
            assert_eq!(wire.get("guard").is_none(), expected.empty());
            assert!(
                matches!(serde_json::from_value::<Action>(wire)?, Action::Snapshot {guard, ..} if guard==expected)
            );
        }
        Ok(())
    }
    #[test]
    fn scene_take_replies_only_on_completion_and_cannot_hold_stop() -> Result<()> {
        let mut pending = PendingTake::default();
        let mut out = vec![];
        pending.begin(7, || Ok(()))?;
        assert!(pending
            .begin(8, || panic!("duplicate preparation"))
            .is_err());
        let (tx, rx) = mpsc::channel();
        // Simulate six seconds of output at 60 Hz with no first input frame.
        for _ in 0..360 {
            pending.notify(&mut out, None, Stats::default)?;
        }
        assert!(out.is_empty());
        tx.send(Action::Stop)?;
        assert!(matches!(wait_command(&rx, Duration::ZERO)?, Action::Stop));
        // Independent outcomes after a delayed camera or failed decoder.
        pending.notify(&mut out, Some(Ok(())), Stats::default)?;
        pending.begin(9, || Ok(()))?;
        pending.notify(
            &mut out,
            Some(Err(anyhow::anyhow!("timeout"))),
            Stats::default,
        )?;
        let mut wire = &out[..];
        let first = read::<Event>(&mut wire)?;
        let second = read::<Event>(&mut wire)?;
        assert_eq!((first.seq, second.seq), (7, 9));
        assert!(matches!(first.body, Event::State { .. }));
        assert!(matches!(second.body, Event::Rejected { .. }));
        assert!(wire.is_empty());
        Ok(())
    }
    #[test]
    fn frame_wait_handles_ready_and_disconnected_commands() {
        let (tx, rx) = mpsc::channel();
        for delay in [
            Duration::ZERO,
            Duration::from_millis(6),
            Duration::from_millis(100),
        ] {
            tx.send(7).unwrap();
            assert_eq!(wait_command(&rx, delay), Ok(7));
        }
        assert_eq!(
            wait_command(&rx, Duration::ZERO),
            Err(RecvTimeoutError::Timeout)
        );
        assert_eq!(
            wait_command(&rx, Duration::from_micros(500)),
            Err(RecvTimeoutError::Timeout)
        );
        drop(tx);
        assert_eq!(
            wait_command(&rx, Duration::from_millis(12)),
            Err(RecvTimeoutError::Disconnected)
        );
        assert_eq!(
            wait_command(&rx, Duration::from_millis(100)),
            Err(RecvTimeoutError::Disconnected)
        );
    }
    #[test]
    fn path_and_protocol_limits() {
        assert!(check_path(Path::new(r"D:\Clips\Demo.mp4")).is_ok());
        for p in [
            r"\\host\share\file.mp4",
            r"C:\a\..\test.mp4",
            r"C:\clip:other.mp4",
            "relative.mp4",
        ] {
            assert!(check_path(Path::new(p)).is_err());
        }
        let mut data = vec![];
        send(&mut data, 5, Action::Stop).unwrap();
        let m: Message<Action> = read(&mut &data[..]).unwrap();
        assert_eq!(m.seq, 5);
        assert!(matches!(m.body, Action::Stop));
        assert!(read::<Action>(&mut &u32::MAX.to_le_bytes()[..]).is_err());
        data[15] = b'9';
        assert!(read::<Action>(&mut &data[..]).is_err());
    }
}
