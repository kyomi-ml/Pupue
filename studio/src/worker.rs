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
const LIMIT: usize = 65536;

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
    Reference {
        video: Video,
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

fn begin(settings: Settings, path: PathBuf, options: Option<Options>) -> Result<Recorder<Outputs>> {
    check_path(&path)?;
    let count = settings.sources.len();
    let tracks = if count == 0 {
        0
    } else if settings.mix_only || count == 1 {
        1
    } else {
        count + 1
    };
    let sink = Outputs::open(&path, settings.video, tracks, options)?;
    Recorder::start(settings, sink)
}
fn state(rec: &mut Recorder<Outputs>) -> Stats {
    let mut stats = rec.stats();
    let output = rec.sink();
    stats.replay_ms = output.available_ms();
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
            cursor,
            path,
        } => {
            check_path(&path)?;
            let (width, height) = crate::snapshot::save(&path, target, crop, cursor)?;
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
        Action::Reference {
            video,
            path,
            seconds,
        } => {
            ensure!((1..=30).contains(&seconds), "Invalid Lab duration");
            check_path(&path)?;
            let p = Pipeline::create(video, None)?;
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
    let mut warning = None;
    let mut stop = 0;
    loop {
        let sleep = match recorder.step() {
            Ok(d) => d,
            Err(e) => {
                warning = Some(format!("{e:#}"));
                break;
            }
        };
        let after_step = Instant::now();
        if notify(w, recorder.sink()).is_err() {
            break;
        }
        if feedback.elapsed() >= Duration::from_millis(250) {
            if send(
                w,
                0,
                Event::State {
                    stats: state(&mut recorder),
                },
            )
            .is_err()
            {
                break;
            }
            feedback = Instant::now();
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
                | Action::Start { .. }
                | Action::Reference { .. }
                | Action::Snapshot { .. } => Err(anyhow::anyhow!("Recording already started")),
                Action::Mark => {
                    let at = recorder.endpoint();
                    recorder.sink().mark(at)
                }
                Action::Clip { seconds, path } => {
                    let at = recorder.endpoint();
                    match check_path(&path)
                        .and_then(|_| recorder.sink().save(last, path, seconds, at))
                    {
                        Ok(()) => continue, // exactly one reply after atomic publication
                        Err(e) => Err(e),
                    }
                }
                Action::Pause => recorder.pause(),
                Action::Resume => recorder.resume(),
                Action::Select { target, crop } => recorder.select(target, crop),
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
    let markers = recorder.sink().markers();
    let (mut output, mut stats) = recorder.finish()?;
    stats.markers = markers;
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
    pub fn has_exited(&mut self) -> Result<bool> {
        Ok(self.child.try_wait()?.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
